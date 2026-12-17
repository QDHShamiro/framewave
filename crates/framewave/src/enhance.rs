//! `enhance`: makes clips look and sound cleaner in a natural way, or does
//! exactly the steps asked for. Sharpen, deband and levels become clip
//! effects; denoise, stabilise, new frames and audio clean-up are baked
//! once into `.framewave/enhanced/<hash>.mkv`. The clip keeps its original
//! media in `enhance`, so a re-run starts from the source and `--off`
//! restores media, in point and effects exactly.

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use clap::Args;
use fw_ai::enhance::{self as plan, Analysis, Choice, OWNED, Step};
use fw_ai::round;
use fw_core::{Clip, ClipKind, EffectRef, Enhance, Op, Project, TrackKind};
use fw_media::MediaInfo;
use fw_media::bake;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::store::{Doc, media_ref};

mod flags;
use flags::Flags;

/// Makes video clips look and sound cleaner, subtly: measures noise,
/// softness, exposure, colour, banding, shake and audio, then denoises,
/// sharpens, debands, balances colour, stabilises and cleans audio where it
/// helps (auto, the default), or runs exactly the steps given. One undo
/// step; `--off` restores the original.
#[derive(Debug, Args, Deserialize, JsonSchema)]
pub struct EnhanceArgs {
    /// Project file (`*.fw.json`).
    pub project: PathBuf,
    /// Clip id (default: every video clip).
    #[arg(long)]
    pub clip: Option<String>,
    /// Measure and plan every step (the default when no step is given);
    /// step flags then override the plan.
    #[arg(long)]
    #[serde(default)]
    pub auto: bool,
    /// Denoise: off, light, medium or strong (baked).
    #[arg(long)]
    pub denoise: Option<String>,
    /// Sharpen amount 0..1, 0 = off (RCAS clip effect).
    #[arg(long)]
    pub sharpen: Option<f64>,
    /// Remove 8-bit banding (`--deband=off` to switch off).
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true",
          value_parser = clap::builder::BoolishValueParser::new())]
    pub deband: Option<bool>,
    /// Colour: auto (white balance, levels, saturation) or off.
    #[arg(long)]
    pub color: Option<String>,
    /// Stabilise the camera, baked (`--stabilize=off` to switch off).
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true",
          value_parser = clap::builder::BoolishValueParser::new())]
    pub stabilize: Option<bool>,
    /// New frame rate by motion interpolation, e.g. 60 (0 = off; baked).
    #[arg(long)]
    pub fps: Option<f64>,
    /// Audio: clean (high-pass for speech, hum notch, noise reduction) or off.
    #[arg(long)]
    pub audio: Option<String>,
    /// Loudness target in LUFS, e.g. -14 (0 = off; baked, two-pass).
    #[arg(long)]
    pub loudness: Option<f64>,
    /// Restore the original media, in point and effects.
    #[arg(long)]
    #[serde(default)]
    pub off: bool,
    /// Measure and plan only; change nothing.
    #[arg(long)]
    #[serde(default)]
    pub dry_run: bool,
}

pub fn enhance(a: EnhanceArgs) -> Result<Value> {
    let flags = Flags::parse(&a)?;
    if a.off && (flags.any() || a.auto) {
        bail!("--off restores the original and takes no step flags; run `enhance <project> --off`");
    }
    let mut doc = Doc::open(&a.project)?;
    let ids = targets(&doc.project, a.clip.as_deref(), a.off)?;
    let (mut ops, mut out) = (Vec::new(), Vec::new());
    for id in &ids {
        let c = doc
            .project
            .clip(id)
            .cloned()
            .with_context(|| format!("no clip '{id}'"))?;
        let (o, v) = if a.off {
            let o = restore(&c)?;
            let restored = !o.is_empty();
            (o, json!({ "clip": id, "restored": restored }))
        } else {
            one_clip(&doc, &c, &a, &flags)?
        };
        ops.extend(o);
        out.push(v);
    }
    let mut r = if a.dry_run || ops.is_empty() {
        json!({ "ok": true })
    } else {
        let applied = doc.edit(&ops, "enhance")?;
        doc.report(&applied)
    };
    if a.dry_run {
        r["dry_run"] = json!(true);
    }
    r["enhanced"] = json!(out);
    Ok(r)
}

/// The clips to work on: `--clip`, else every video clip that plays a
/// media file (for `--off`: every enhanced clip).
fn targets(p: &Project, clip: Option<&str>, off: bool) -> Result<Vec<String>> {
    if let Some(id) = clip {
        let c = p
            .clip(id)
            .with_context(|| format!("no clip '{id}'; `framewave info` lists the clip ids"))?;
        check_media(c)?;
        return Ok(vec![id.to_string()]);
    }
    let ids: Vec<String> = p
        .tracks
        .iter()
        .filter(|t| off || t.kind == TrackKind::Video)
        .flat_map(|t| &t.clips)
        .filter(|c| {
            if off {
                c.enhance.is_some()
            } else {
                check_media(c).is_ok()
            }
        })
        .map(|c| c.id.clone())
        .collect();
    if ids.is_empty() && !off {
        bail!("no video clips to enhance; add one with `framewave add <project> <file>`");
    }
    Ok(ids)
}

/// Enhance works on clips that play a video or audio file.
fn check_media(c: &Clip) -> Result<()> {
    let src = c
        .enhance
        .as_ref()
        .map(|e| e.source.as_str())
        .or(c.src.as_deref());
    let what = match (c.kind(), src) {
        (ClipKind::Media, Some(s)) => {
            let p = Path::new(s);
            if fw_media::is_image_path(p) {
                format!("a still image ({s})")
            } else if fw_media::html::is_html_path(p) {
                format!("an HTML layer ({s})")
            } else {
                return Ok(());
            }
        }
        (k, _) => format!("a {} clip", format!("{k:?}").to_lowercase()),
    };
    bail!(
        "clip {} is {what}; enhance works on video and audio clips",
        c.id
    )
}

/// Plans, bakes and builds the ops for one clip.
fn one_clip(doc: &Doc, c: &Clip, a: &EnhanceArgs, flags: &Flags) -> Result<(Vec<Op>, Value)> {
    let t0 = Instant::now();
    let orig = Original::of(c);
    let mut src = Source::new(doc, c, &orig);
    let auto = a.auto || !flags.any();
    let d = decide(doc, c, &mut src, auto, flags)?;
    let r = plan::resolve(&d.choice, src.analysis.as_ref());
    let mut v = d.report(&c.id, src.analysis.as_ref(), &r.notes);
    if r.steps.is_empty() {
        return Ok((restore(c)?, v));
    }
    let mut record = Enhance {
        source: orig.src.clone(),
        steps: r.steps.clone(),
        settings: d.choice.to_map(),
        ..Default::default()
    };
    let mut media = (orig.src.clone(), orig.in_point);
    let mut applied = json!({ "effects": r.effects.iter().map(|e| &e.plugin).collect::<Vec<_>>() });
    if !r.bake.is_empty() {
        let range = src.bake_range()?;
        if a.dry_run {
            v["bake"] = json!({ "from": round(range.0), "to": round(range.1) });
        } else {
            let b = bake_clip(doc, &mut src, range, &r.bake)?;
            media = (media_ref(&doc.base, &b.path), orig.in_point - range.0);
            record.offset = bake::exact_offset(orig.in_point, media.1);
            record.length = range.1 - range.0;
            record.hash.clone_from(&b.hash);
            applied["baked"] = json!(media.0);
            applied["reused"] = json!(b.reused);
            if b.seconds > 0.0 {
                applied["bake_seconds"] = json!(round(b.seconds));
                applied["bake_realtime"] = json!(round(record.length / b.seconds));
            }
        }
    }
    let keep = |id: &str| !auto && !flags.touches(id);
    let effects = effects_for(c, &orig, r.effects, keep);
    let ops = changes(c, &media.0, media.1, &effects, Some(&record))?;
    if !a.dry_run {
        let secs = t0.elapsed().as_secs_f64().max(1e-3);
        applied["seconds"] = json!(round(secs));
        applied["realtime"] = json!(round((src.range.1 - src.range.0) / secs));
        v["applied"] = applied;
    }
    Ok((ops, v))
}

/// What a run does to a clip: the auto plan or the last run's settings,
/// then the flags on top.
struct Decision {
    choice: Choice,
    steps: Vec<Step>,
    skipped: Vec<String>,
    notes: Vec<String>,
}

fn decide(doc: &Doc, c: &Clip, src: &mut Source, auto: bool, flags: &Flags) -> Result<Decision> {
    let mut d = if auto {
        let p = plan::plan(src.analysis(false)?);
        Decision {
            choice: p.choice,
            steps: p.steps,
            skipped: p.skipped,
            notes: Vec::new(),
        }
    } else {
        let prev = c
            .enhance
            .as_ref()
            .map(|e| Choice::from_map(&e.settings))
            .unwrap_or_default();
        Decision {
            steps: kept(&prev),
            choice: prev,
            skipped: Vec::new(),
            notes: Vec::new(),
        }
    };
    flags.apply(&mut d.choice, &mut d.steps);
    let denoise = d.choice.denoise != bake::Denoise::Off;
    if d.choice.color || d.choice.audio || denoise {
        src.analysis(denoise)?;
    }
    if d.choice.fps > 0.0 {
        let fps = src.info()?.fps;
        d.check_fps(fps, doc.project.settings.fps);
    }
    Ok(d)
}

impl Decision {
    /// New frames only make sense above the source rate; also tells when
    /// the project plays slower than the new rate.
    fn check_fps(&mut self, source: f64, project: f64) {
        let fps = self.choice.fps;
        if fps <= source + 0.01 {
            self.notes.push(format!(
                "fps: the source already has {} fps; new frames need a higher rate",
                round(source)
            ));
            self.choice.fps = 0.0;
            self.steps.retain(|s| s.step != "fps");
        } else if project + 0.01 < fps {
            self.notes.push(format!(
                "fps: the project plays {} fps; set its fps to {fps} to see the new frames",
                round(project)
            ));
        }
    }

    /// The JSON answer for the clip, before anything is applied.
    fn report(&self, clip: &str, analysis: Option<&Analysis>, notes: &[String]) -> Value {
        let mut v = json!({ "clip": clip });
        if let Some(a) = analysis {
            v["analysis"] = json!(a);
        }
        v["plan"] = json!(self.steps);
        if !self.skipped.is_empty() {
            v["skipped"] = json!(self.skipped);
        }
        let notes: Vec<&String> = self.notes.iter().chain(notes).collect();
        if !notes.is_empty() {
            v["notes"] = json!(notes);
        }
        v
    }
}

/// Bakes `range` of the source into `.framewave/enhanced`.
fn bake_clip(
    doc: &Doc,
    src: &mut Source,
    range: (f64, f64),
    steps: &bake::BakeSteps,
) -> Result<bake::Baked> {
    let info = src.info()?.clone();
    let dir = doc.base.join(".framewave").join("enhanced");
    bake::bake(&src.path, &info, range, steps, &dir)
}

/// The clip as it was before `enhance`: media, in point and own effects.
struct Original {
    src: String,
    in_point: f64,
    effects: Vec<EffectRef>,
}

impl Original {
    fn of(c: &Clip) -> Original {
        let Some(e) = &c.enhance else {
            return Original {
                src: c.src.clone().unwrap_or_default(),
                in_point: c.in_point,
                effects: c.effects.clone(),
            };
        };
        let mut effects = c.effects.clone();
        for id in OWNED.iter().filter(|id| e.steps.iter().any(|s| s == *id)) {
            if let Some(i) = effects.iter().position(|f| f.plugin == *id) {
                effects.remove(i);
            }
        }
        let in_point = if e.length > 0.0 {
            c.in_point + e.offset
        } else {
            c.in_point
        };
        Original {
            src: e.source.clone(),
            in_point,
            effects,
        }
    }
}

/// The original media, probed and measured only when a step needs it.
struct Source {
    path: PathBuf,
    /// Source seconds the clip plays.
    range: (f64, f64),
    info: Option<MediaInfo>,
    analysis: Option<Analysis>,
}

impl Source {
    fn new(doc: &Doc, c: &Clip, orig: &Original) -> Source {
        let mut c = c.clone();
        c.in_point = orig.in_point;
        let (a, b) = (c.source_time(c.start), c.source_time(c.end()));
        Source {
            path: fw_media::resolve(&doc.base, &orig.src),
            range: (a.min(b).max(0.0), a.max(b)),
            info: None,
            analysis: None,
        }
    }

    fn info(&mut self) -> Result<&MediaInfo> {
        let info = match self.info.take() {
            Some(i) => i,
            None => fw_media::probe(&self.path)
                .with_context(|| format!("cannot read {}", self.path.display()))?,
        };
        Ok(self.info.insert(info))
    }

    /// The source part to bake: the used range plus handles.
    fn bake_range(&mut self) -> Result<(f64, f64)> {
        let (a, b) = self.range;
        let info = self.info()?;
        Ok(bake::range(a, b, info.duration, info.fps))
    }

    /// The measurements; `full` adds the noise at the source size that a
    /// denoise needs.
    fn analysis(&mut self, full: bool) -> Result<&Analysis> {
        let info = self.info()?.clone();
        let (from, to) = self.range;
        let mut an = match self.analysis.take() {
            Some(an) => an,
            None => plan::analyze(&self.path, &info, from, to)?,
        };
        if full {
            plan::add_full_noise(&mut an, &self.path, &info, from, to)?;
        }
        Ok(self.analysis.insert(an))
    }
}

/// Plan entries for the steps a manual run keeps from the last run.
fn kept(c: &Choice) -> Vec<Step> {
    c.to_map()
        .into_iter()
        .map(|(step, value)| Step {
            step,
            value,
            reason: "kept from the last run".into(),
        })
        .collect()
}

/// The clip's effects after enhance: the enhance effects first, then its
/// own. An enhance effect the run leaves alone (`keep`) stays as it is,
/// so params tuned by hand survive.
fn effects_for(
    c: &Clip,
    orig: &Original,
    fresh: Vec<EffectRef>,
    keep: impl Fn(&str) -> bool,
) -> Vec<EffectRef> {
    let owned = |id: &str| {
        c.enhance
            .as_ref()
            .is_some_and(|e| e.steps.iter().any(|s| s == id))
    };
    let mut out: Vec<EffectRef> = fresh
        .into_iter()
        .map(|f| {
            let old = (keep(&f.plugin) && owned(&f.plugin))
                .then(|| c.effects.iter().find(|e| e.plugin == f.plugin))
                .flatten();
            old.cloned().unwrap_or(f)
        })
        .collect();
    out.extend(orig.effects.iter().cloned());
    out
}

/// Ops that bring an enhanced clip back to its original state.
fn restore(c: &Clip) -> Result<Vec<Op>> {
    if c.enhance.is_none() {
        return Ok(Vec::new());
    }
    let o = Original::of(c);
    changes(c, &o.src, o.in_point, &o.effects, None)
}

/// Set ops for the fields of `c` that differ from the wanted state.
fn changes(
    c: &Clip,
    src: &str,
    in_point: f64,
    effects: &[EffectRef],
    record: Option<&Enhance>,
) -> Result<Vec<Op>> {
    let set = |path: &str, value: Value| Op::Set {
        clip: c.id.clone(),
        path: path.into(),
        value,
    };
    let mut ops = Vec::new();
    if c.src.as_deref() != Some(src) {
        ops.push(set("src", json!(src)));
    }
    if c.in_point != in_point {
        ops.push(set("in", json!(in_point)));
    }
    if c.effects != effects {
        ops.push(set("effects", serde_json::to_value(effects)?));
    }
    if c.enhance.as_ref() != record {
        ops.push(set("enhance", serde_json::to_value(record)?));
    }
    Ok(ops)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip() -> Clip {
        let mut c = Clip::media(".framewave/enhanced/x.mkv", 2.0, 3.0);
        c.id = "c1".into();
        c.in_point = 1.0 + 1.0 / 3.0;
        c.effects = vec![
            EffectRef {
                plugin: "levels".into(),
                params: Default::default(),
                disabled: false,
            },
            EffectRef {
                plugin: "levels".into(),
                params: [("gamma".to_string(), fw_core::Anim::Const(1.2))].into(),
                disabled: false,
            },
        ];
        c.enhance = Some(Enhance {
            source: "a.mp4".into(),
            offset: bake::exact_offset(118.3, 1.0 + 1.0 / 3.0),
            length: 5.0,
            steps: vec!["denoise:light".into(), "levels".into()],
            ..Default::default()
        });
        c
    }

    #[test]
    fn off_restores_exactly() {
        let c = clip();
        let o = Original::of(&c);
        assert_eq!(o.src, "a.mp4");
        assert_eq!(o.in_point, 118.3, "the original in point to the last bit");
        assert_eq!(o.effects.len(), 1, "only the enhance levels effect goes");
        assert_eq!(o.effects[0].params.len(), 1);
        let ops = restore(&c).unwrap();
        assert_eq!(ops.len(), 4, "src, in, effects and enhance");
        assert!(restore(&Clip::media("a.mp4", 0.0, 1.0)).unwrap().is_empty());
    }
}
