//! Playback clock and sound. The clock is the number of samples the sound
//! card has really played, so picture and sound never drift apart. Without a
//! sound device it falls back to the wall clock.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};
use fw_core::Project;
use fw_media::audio::Mixer;

/// Mixed audio kept ready ahead of the sound card, in seconds.
const AHEAD: f64 = 0.25;
const BLOCK: usize = 1024;

struct Clock {
    playing: bool,
    /// Timeline time when playback started.
    t0: f64,
    started: Instant,
    /// `played` when playback started.
    played0: u64,
}

struct Shared {
    /// Interleaved stereo at the device rate.
    buf: Mutex<VecDeque<f32>>,
    /// Stereo frames handed to the device since the app started.
    played: AtomicU64,
    /// Bumped on every play/pause so an old mixer thread stops.
    generation: AtomicU64,
    clock: Mutex<Clock>,
}

pub struct Player {
    shared: Arc<Shared>,
    /// Device rate; `None` when there is no usable sound output.
    rate: Option<u32>,
}

impl Player {
    pub fn start() -> Player {
        let shared = Arc::new(Shared {
            buf: Mutex::new(VecDeque::new()),
            played: AtomicU64::new(0),
            generation: AtomicU64::new(0),
            clock: Mutex::new(Clock {
                playing: false,
                t0: 0.0,
                started: Instant::now(),
                played0: 0,
            }),
        });
        // cpal streams are not `Send` everywhere, so one thread keeps it alive.
        let (tx, rx) = mpsc::channel();
        let s = shared.clone();
        let _ =
            std::thread::Builder::new()
                .name("fw-audio".into())
                .spawn(move || match open_output(s) {
                    Ok((stream, rate)) => {
                        let _ = tx.send(Some(rate));
                        let _keep = stream;
                        loop {
                            std::thread::park();
                        }
                    }
                    Err(e) => {
                        eprintln!("no sound output, preview plays silent: {e:#}");
                        let _ = tx.send(None);
                    }
                });
        let rate = rx.recv_timeout(Duration::from_secs(5)).ok().flatten();
        Player { shared, rate }
    }

    /// Current timeline time and whether it is playing.
    pub fn position(&self) -> (f64, bool) {
        let c = self.shared.clock.lock().unwrap_or_else(|e| e.into_inner());
        if !c.playing {
            return (c.t0, false);
        }
        let t = match self.rate {
            Some(rate) => {
                let played = self.shared.played.load(Ordering::Relaxed);
                c.t0 + played.saturating_sub(c.played0) as f64 / rate as f64
            }
            None => c.t0 + c.started.elapsed().as_secs_f64(),
        };
        (t, true)
    }

    /// Starts playing `project` (its media relative to `base`) from `t`.
    pub fn play(&self, project: Project, base: PathBuf, t: f64) {
        let generation = self.stop_at(t);
        {
            let mut c = self.shared.clock.lock().unwrap_or_else(|e| e.into_inner());
            c.playing = true;
            c.started = Instant::now();
            c.played0 = self.shared.played.load(Ordering::Relaxed);
        }
        let Some(rate) = self.rate else { return };
        let shared = self.shared.clone();
        let _ = std::thread::Builder::new()
            .name("fw-mixer".into())
            .spawn(move || feed(shared, generation, project, base, rate, t));
    }

    /// Stops and returns where it stopped.
    pub fn pause(&self) -> f64 {
        let (t, _) = self.position();
        self.stop_at(t);
        t
    }

    pub fn seek(&self, t: f64) {
        self.stop_at(t);
    }

    fn stop_at(&self, t: f64) -> u64 {
        let generation = self.shared.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.shared
            .buf
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        let mut c = self.shared.clock.lock().unwrap_or_else(|e| e.into_inner());
        c.playing = false;
        c.t0 = t.max(0.0);
        generation
    }
}

/// Mixes ahead of the sound card until a newer play/pause comes in.
fn feed(
    shared: Arc<Shared>,
    generation: u64,
    mut project: Project,
    base: PathBuf,
    rate: u32,
    t: f64,
) {
    project.settings.sample_rate = rate;
    let mut mixer = match Mixer::new(&project, &base) {
        Ok(m) => Some(m),
        Err(e) => {
            eprintln!("preview audio off: {e:#}");
            None
        }
    };
    if let Some(m) = &mut mixer {
        m.seek(t);
    }
    let mut block = vec![0.0f32; BLOCK * 2];
    let ahead = (rate as f64 * AHEAD) as usize * 2;
    while shared.generation.load(Ordering::SeqCst) == generation {
        if shared.buf.lock().unwrap_or_else(|e| e.into_inner()).len() >= ahead {
            std::thread::sleep(Duration::from_millis(4));
            continue;
        }
        block.fill(0.0);
        if let Some(m) = &mut mixer
            && let Err(e) = m.render(&mut block)
        {
            eprintln!("preview audio stopped: {e:#}");
            mixer = None;
        }
        let mut buf = shared.buf.lock().unwrap_or_else(|e| e.into_inner());
        if shared.generation.load(Ordering::SeqCst) == generation {
            buf.extend(block.iter().copied());
        }
    }
}

fn open_output(shared: Arc<Shared>) -> anyhow::Result<(cpal::Stream, u32)> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or_else(|| anyhow::anyhow!("no default output device"))?;
    let config = device.default_output_config()?;
    let format = config.sample_format();
    let config: StreamConfig = config.into();
    let rate = config.sample_rate;
    let stream = match format {
        SampleFormat::F32 => build::<f32>(&device, config, shared)?,
        SampleFormat::I16 => build::<i16>(&device, config, shared)?,
        SampleFormat::U16 => build::<u16>(&device, config, shared)?,
        SampleFormat::I32 => build::<i32>(&device, config, shared)?,
        SampleFormat::F64 => build::<f64>(&device, config, shared)?,
        other => anyhow::bail!("unsupported sample format {other}"),
    };
    stream.play()?;
    Ok((stream, rate))
}

fn build<T>(
    device: &cpal::Device,
    config: StreamConfig,
    shared: Arc<Shared>,
) -> anyhow::Result<cpal::Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = config.channels as usize;
    let stream = device.build_output_stream(
        config,
        move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
            let mut buf = shared.buf.lock().unwrap_or_else(|e| e.into_inner());
            let mut played = 0u64;
            for frame in out.chunks_mut(channels) {
                let (l, r) = if buf.len() >= 2 {
                    played += 1;
                    (
                        buf.pop_front().unwrap_or(0.0),
                        buf.pop_front().unwrap_or(0.0),
                    )
                } else {
                    (0.0, 0.0)
                };
                for (i, s) in frame.iter_mut().enumerate() {
                    let v = match (channels, i) {
                        (1, _) => (l + r) * 0.5,
                        (_, 0) => l,
                        (_, 1) => r,
                        _ => 0.0,
                    };
                    *s = T::from_sample(v);
                }
            }
            shared.played.fetch_add(played, Ordering::Relaxed);
        },
        |e| eprintln!("sound output: {e}"),
        None,
    )?;
    Ok(stream)
}
