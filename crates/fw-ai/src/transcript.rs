//! Speech to text with word times, and cutting by text.
//!
//! Framewave calls any openai-whisper compatible command (`whisper` on
//! PATH, or `FRAMEWAVE_WHISPER`, e.g. `python C:/tools/whisper_cpp.py`)
//! and reads its JSON. A transcript JSON made elsewhere works the same way.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use fw_core::Project;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Word {
    pub text: String,
    /// Timeline seconds.
    pub start: f64,
    pub end: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Transcript {
    #[serde(default)]
    pub language: String,
    pub words: Vec<Word>,
}

/// Words people say while thinking. Only whole words match.
const FILLERS: &[&str] = &[
    "um", "uh", "uhm", "umm", "erm", "er", "ah", "hmm", "mm", "mhm", "äh", "ähm", "öh", "öhm",
    "hm", "eh", "ehm",
];

fn bare(w: &str) -> String {
    w.trim()
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
}

impl Transcript {
    /// Reads openai-whisper JSON (`segments[].words[]`), whisper.cpp
    /// `-ojf` JSON (`transcription[].tokens[]`) or Framewave's own format.
    pub fn from_json(v: &Value, offset: f64) -> Result<Transcript> {
        if let Ok(mut t) = serde_json::from_value::<Transcript>(v.clone()) {
            t.words.iter_mut().for_each(|w| {
                w.start += offset;
                w.end += offset;
            });
            return Ok(t);
        }
        let language = v["language"]
            .as_str()
            .or(v["result"]["language"].as_str())
            .unwrap_or("")
            .to_string();
        let mut words = Vec::new();
        if let Some(segs) = v["segments"].as_array() {
            for s in segs {
                for w in s["words"].as_array().into_iter().flatten() {
                    let text = w["word"]
                        .as_str()
                        .or(w["text"].as_str())
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    let (Some(a), Some(b)) = (w["start"].as_f64(), w["end"].as_f64()) else {
                        continue;
                    };
                    if !text.is_empty() {
                        words.push(Word {
                            text,
                            start: a + offset,
                            end: b + offset,
                        });
                    }
                }
            }
        } else if let Some(segs) = v["transcription"].as_array() {
            for s in segs {
                for tok in s["tokens"].as_array().into_iter().flatten() {
                    let text = tok["text"].as_str().unwrap_or("");
                    if text.starts_with("[_") || text.starts_with("<|") || text.trim().is_empty() {
                        continue;
                    }
                    let a = tok["offsets"]["from"].as_f64().unwrap_or(0.0) / 1000.0 + offset;
                    let b = tok["offsets"]["to"].as_f64().unwrap_or(0.0) / 1000.0 + offset;
                    if text.starts_with(' ') || words.is_empty() {
                        words.push(Word {
                            text: text.trim().to_string(),
                            start: a,
                            end: b,
                        });
                    } else if let Some(last) = words.last_mut() {
                        last.text.push_str(text);
                        last.end = b;
                    }
                }
            }
        } else {
            bail!(
                "unknown transcript format: expected `words`, `segments[].words` or `transcription`"
            );
        }
        if words.is_empty() {
            bail!("transcript has no word times (run whisper with --word_timestamps True)");
        }
        Ok(Transcript { language, words })
    }

    pub fn load(path: &Path) -> Result<Transcript> {
        let s = std::fs::read_to_string(path)
            .with_context(|| format!("cannot read {}", path.display()))?;
        Transcript::from_json(&serde_json::from_str(&s)?, 0.0)
    }

    pub fn text(&self) -> String {
        self.words
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Readable text with word numbers and times, one line per phrase:
    /// `[12.40] #31 so #32 today #33 we ...`. Agents pick numbers to cut.
    pub fn numbered(&self) -> String {
        let mut out = String::new();
        let mut line_start = true;
        for (i, w) in self.words.iter().enumerate() {
            if line_start {
                out.push_str(&format!("[{:.2}]", w.start));
                line_start = false;
            }
            out.push_str(&format!(" #{i} {}", w.text));
            let ends = w.text.ends_with(['.', '?', '!']);
            let gap = self.words.get(i + 1).is_some_and(|n| n.start - w.end > 0.6);
            if ends || gap || (i + 1) % 14 == 0 {
                out.push('\n');
                line_start = true;
            }
        }
        out
    }

    /// Indices of filler words ("um", "äh") plus repeated words ("I I").
    pub fn fillers(&self, extra: &[String]) -> Vec<usize> {
        let extra: Vec<String> = extra.iter().map(|e| bare(e)).collect();
        let mut out = Vec::new();
        for (i, w) in self.words.iter().enumerate() {
            let b = bare(&w.text);
            if b.is_empty() {
                continue;
            }
            let filler = FILLERS.contains(&b.as_str()) || extra.contains(&b);
            let stutter = self
                .words
                .get(i + 1)
                .is_some_and(|n| bare(&n.text) == b && n.start - w.end < 0.3);
            if filler || stutter {
                out.push(i);
            }
        }
        out
    }

    /// Timeline ranges that remove the given words. The cut keeps the
    /// natural pause before the next kept word.
    pub fn ranges(&self, idx: &[usize]) -> Vec<(f64, f64)> {
        let mut idx: Vec<usize> = idx
            .iter()
            .copied()
            .filter(|&i| i < self.words.len())
            .collect();
        idx.sort_unstable();
        idx.dedup();
        let mut out = Vec::new();
        let mut k = 0;
        while k < idx.len() {
            let mut j = k;
            while j + 1 < idx.len() && idx[j + 1] == idx[j] + 1 {
                j += 1;
            }
            let (a, b) = (idx[k], idx[j]);
            let prev_end = if a == 0 { 0.0 } else { self.words[a - 1].end };
            let next_start = self.words.get(b + 1).map(|w| w.start);
            let from = (self.words[a].start - 0.04).max(prev_end);
            let to = match next_start {
                Some(n) => (self.words[b].end + 0.04).min(n).max(from),
                None => self.words[b].end + 0.04,
            };
            out.push((crate::round(from), crate::round(to)));
            k = j + 1;
        }
        out
    }

    /// Indices of the words matching `phrase` (case and punctuation ignored).
    pub fn find(&self, phrase: &str) -> Vec<Vec<usize>> {
        let want: Vec<String> = phrase
            .split_whitespace()
            .map(bare)
            .filter(|w| !w.is_empty())
            .collect();
        if want.is_empty() {
            return vec![];
        }
        let have: Vec<String> = self.words.iter().map(|w| bare(&w.text)).collect();
        (0..have.len().saturating_sub(want.len() - 1))
            .filter(|&i| have[i..i + want.len()] == want[..])
            .map(|i| (i..i + want.len()).collect())
            .collect()
    }

    /// Follows a ripple delete of [from, to): words inside go away, later
    /// words move earlier. Keeps the transcript in sync with the timeline.
    pub fn apply_cut(&mut self, from: f64, to: f64) {
        let d = to - from;
        if d <= 0.0 {
            return;
        }
        // Whisper word times are loose: they overlap and often swallow the
        // pause after a word. Silence cuts must not eat such words, so a word
        // goes only when nearly all of it is inside the cut.
        self.words.retain(|w| {
            let len = w.end - w.start;
            if len <= 1e-9 {
                return !(w.start >= from && w.start < to);
            }
            let inside = (w.end.min(to) - w.start.max(from)).max(0.0);
            inside / len <= 0.8
        });
        let shift = |t: f64| {
            if t >= to {
                t - d
            } else if t > from {
                from
            } else {
                t
            }
        };
        for w in &mut self.words {
            w.start = shift(w.start);
            w.end = shift(w.end).max(w.start);
        }
    }

    /// Words inside [from, to), shifted so `from` becomes 0.
    pub fn slice(&self, from: f64, to: f64) -> Vec<Word> {
        self.words
            .iter()
            .filter(|w| w.start >= from - 0.01 && w.start < to)
            .map(|w| Word {
                text: w.text.clone(),
                start: w.start - from,
                end: (w.end - from).min(to - from),
            })
            .collect()
    }
}

/// The whisper command line: `FRAMEWAVE_WHISPER` (split at spaces) or `whisper`.
pub fn whisper_command() -> Vec<String> {
    std::env::var("FRAMEWAVE_WHISPER")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.split_whitespace().map(String::from).collect())
        .unwrap_or_else(|| vec!["whisper".into()])
}

pub fn whisper_available() -> bool {
    let cmd = whisper_command();
    Command::new(&cmd[0])
        .args(&cmd[1..])
        .arg("--help")
        .output()
        .is_ok_and(|o| o.status.success())
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct TranscribeOptions {
    /// Whisper model name: tiny, base, small, medium, large-v3, turbo.
    #[serde(default = "model")]
    pub model: String,
    /// Language code like `en` or `de`; empty = detect.
    #[serde(default)]
    pub language: String,
}

fn model() -> String {
    "small".into()
}

impl Default for TranscribeOptions {
    fn default() -> Self {
        TranscribeOptions {
            model: model(),
            language: String::new(),
        }
    }
}

/// Transcribes a WAV/media file with the whisper command.
pub fn transcribe_file(media: &Path, o: &TranscribeOptions) -> Result<Transcript> {
    let dir = tempfile::tempdir()?;
    let cmd = whisper_command();
    let mut c = Command::new(&cmd[0]);
    c.args(&cmd[1..])
        .arg(media)
        .args([
            "--model",
            &o.model,
            "--word_timestamps",
            "True",
            "--output_format",
            "json",
            "--output_dir",
        ])
        .arg(dir.path());
    if !o.language.is_empty() {
        c.args(["--language", &o.language]);
    }
    let out = c.output().with_context(|| {
        format!("cannot run '{}'. Install openai-whisper or set FRAMEWAVE_WHISPER to a compatible command", cmd.join(" "))
    })?;
    if !out.status.success() {
        bail!(
            "whisper failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    let stem = media
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("audio");
    let json: PathBuf = dir.path().join(format!("{stem}.json"));
    Transcript::load(&json).context("whisper wrote no JSON")
}

/// Transcribes the whole timeline (what you hear in the export).
pub fn transcribe(project: &Project, base: &Path, o: &TranscribeOptions) -> Result<Transcript> {
    let audio = crate::timeline_audio(project, base, 16_000)?;
    if audio.iter().all(|s| s.abs() < 1e-4) {
        bail!("the timeline has no audible audio");
    }
    let dir = tempfile::tempdir()?;
    let wav = dir.path().join("timeline.wav");
    crate::write_wav(&wav, &audio, 16_000)?;
    transcribe_file(&wav, o)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t() -> Transcript {
        let w = |text: &str, a: f64, b: f64| Word {
            text: text.into(),
            start: a,
            end: b,
        };
        Transcript {
            language: "en".into(),
            words: vec![
                w("So", 0.0, 0.3),
                w("um,", 0.5, 0.7),
                w("today", 0.9, 1.3),
                w("we", 1.4, 1.5),
                w("we", 1.6, 1.7),
                w("edit", 1.8, 2.1),
                w("videos.", 2.2, 2.8),
            ],
        }
    }

    #[test]
    fn fillers_and_stutters() {
        assert_eq!(t().fillers(&[]), vec![1, 3]);
    }

    #[test]
    fn ranges_keep_neighbours() {
        let r = t().ranges(&[1, 3]);
        assert_eq!(r, vec![(0.46, 0.74), (1.36, 1.54)]);
        let r = t().ranges(&[5, 6]);
        assert_eq!(r, vec![(1.76, 2.84)]);
    }

    #[test]
    fn find_phrase_and_formats() {
        assert_eq!(t().find("Today we"), vec![vec![2, 3]]);
        let openai = serde_json::json!({"language":"en","segments":[{"words":[{"word":" Hi","start":0.1,"end":0.4}]}]});
        let tr = Transcript::from_json(&openai, 2.0).unwrap();
        assert_eq!(
            tr.words[0],
            Word {
                text: "Hi".into(),
                start: 2.1,
                end: 2.4
            }
        );
        let cpp = serde_json::json!({"transcription":[{"tokens":[
            {"text":"[_BEG_]","offsets":{"from":0,"to":0}},
            {"text":" Hel","offsets":{"from":100,"to":200}},
            {"text":"lo","offsets":{"from":200,"to":400}}]}]});
        let tr = Transcript::from_json(&cpp, 0.0).unwrap();
        assert_eq!(tr.words.len(), 1);
        assert_eq!(tr.words[0].text, "Hello");
        assert!(t().numbered().starts_with("[0.00] #0 So #1 um,"));
    }

    #[test]
    fn overlapping_word_times_are_cut_too() {
        let w = |t: &str, s: f64, e: f64| Word {
            text: t.into(),
            start: s,
            end: e,
        };
        let mut tr = Transcript {
            language: "en".into(),
            words: vec![
                w("So,", 0.1, 1.15),
                w("um,", 1.12, 1.7),
                w("today", 1.74, 2.1),
            ],
        };
        let r = tr.ranges(&[1]);
        tr.apply_cut(r[0].0, r[0].1);
        let words: Vec<&str> = tr.words.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(words, ["So,", "today"]);
        assert!(tr.words[1].start >= tr.words[0].end - 1e-9);
    }

    #[test]
    fn a_short_pause_inside_a_long_word_keeps_the_word() {
        let w = |t: &str, s: f64, e: f64| Word {
            text: t.into(),
            start: s,
            end: e,
        };
        let mut tr = Transcript {
            language: "en".into(),
            words: vec![w("So,", 0.1, 1.15), w("today", 1.2, 1.6)],
        };
        tr.apply_cut(0.58, 0.84);
        assert_eq!(tr.words.len(), 2);
        assert!((tr.words[1].start - 0.94).abs() < 1e-9);
    }

    #[test]
    fn a_word_that_swallowed_the_pause_after_it_survives() {
        let w = |t: &str, s: f64, e: f64| Word {
            text: t.into(),
            start: s,
            end: e,
        };
        let mut tr = Transcript {
            language: "en".into(),
            words: vec![w("videos.", 3.5, 4.57), w("Oh,", 4.57, 4.9)],
        };
        tr.apply_cut(3.92, 4.6);
        assert_eq!(tr.words.len(), 2);
    }

    #[test]
    fn cuts_keep_transcript_in_sync() {
        let mut tr = t();
        for (a, b) in t().ranges(&[1, 3]).into_iter().rev() {
            tr.apply_cut(a, b);
        }
        let words: Vec<&str> = tr.words.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(words, ["So", "today", "we", "edit", "videos."]);
        // "today" moved 0.28 s earlier.
        assert!(
            (tr.words[1].start - 0.62).abs() < 1e-9,
            "{}",
            tr.words[1].start
        );
    }
}
