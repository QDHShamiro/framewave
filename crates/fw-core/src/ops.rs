use std::collections::BTreeMap;

use anyhow::{Context, Result, anyhow, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::anim::{Anim, Ease};
use crate::model::{Clip, EffectRef, Marker, Project, Track, TrackKind, TransitionRef};
use crate::shape::ShapeStyle;

/// One edit. The same list of ops is used by the CLI (`framewave edit`),
/// the MCP server and the app, so people and AI agents edit the same way.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case")]
// Ops are short-lived and mostly built from JSON; boxing the big clip
// variants would only make them harder to write.
#[allow(clippy::large_enum_variant)]
pub enum Op {
    /// Add a track. `index` 0 = bottom.
    AddTrack {
        kind: TrackKind,
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        index: Option<usize>,
    },
    /// Put a clip on a track. Missing fields use defaults; `id` is generated.
    AddClip {
        track: String,
        clip: Clip,
    },
    /// Cut a clip in two at timeline time `at`.
    Split {
        clip: String,
        at: f64,
    },
    /// Cut every clip that crosses timeline time `at` (all tracks).
    SplitAll {
        at: f64,
    },
    /// Change where a clip starts and/or ends on the timeline; the source
    /// in-point follows so the picture stays in place.
    Trim {
        clip: String,
        #[serde(default)]
        start: Option<f64>,
        #[serde(default)]
        end: Option<f64>,
    },
    /// Move a clip to a new start (and optionally another track).
    Move {
        clip: String,
        start: f64,
        #[serde(default)]
        track: Option<String>,
    },
    /// Remove a clip. `ripple` closes the gap.
    Delete {
        clip: String,
        #[serde(default)]
        ripple: bool,
    },
    /// Remove a time range [from, to). On all tracks unless `tracks` is set.
    /// `ripple` (default true) shifts everything after it to close the gap.
    DeleteRange {
        from: f64,
        to: f64,
        #[serde(default)]
        tracks: Option<Vec<String>>,
        #[serde(default = "yes")]
        ripple: bool,
    },
    /// Set any clip field by dotted path, e.g. `transform.scale`, `speed`,
    /// `volume`, `text.content`, `shape.width`, `muted`. The value is plain
    /// JSON.
    Set {
        clip: String,
        path: String,
        value: serde_json::Value,
    },
    /// Add or replace one keyframe on an animatable field (`transform.x`,
    /// `transform.scale`, `speed`, `volume`, `effects.0.amount`,
    /// `shape.trim_end`, ...). `t` is seconds from the clip start.
    Keyframe {
        clip: String,
        path: String,
        t: f64,
        v: f64,
        #[serde(default)]
        ease: Ease,
    },
    /// Remove the keyframe at `t` (seconds from the clip start, within half a
    /// frame). The last key turns the field back into a plain value.
    RemoveKeyframe {
        clip: String,
        path: String,
        t: f64,
    },
    AddEffect {
        clip: String,
        plugin: String,
        #[serde(default)]
        params: BTreeMap<String, Anim>,
    },
    /// Remove effect number `index` (or every effect with that plugin id).
    RemoveEffect {
        clip: String,
        #[serde(default)]
        index: Option<usize>,
        #[serde(default)]
        plugin: Option<String>,
    },
    /// Transition from the previous clip into this one (centred on its start).
    SetTransition {
        clip: String,
        plugin: String,
        duration: f64,
        #[serde(default)]
        params: BTreeMap<String, f64>,
    },
    RemoveTransition {
        clip: String,
    },
    /// Canvas size, frame rate, background colour, motion blur or export
    /// loudness.
    SetSettings {
        #[serde(default)]
        width: Option<u32>,
        #[serde(default)]
        height: Option<u32>,
        #[serde(default)]
        fps: Option<f64>,
        #[serde(default)]
        background: Option<String>,
        /// Motion blur from movement on or off.
        #[serde(default)]
        motion_blur: Option<bool>,
        /// Shutter angle in degrees (180 film look, 360 longest).
        #[serde(default)]
        shutter_angle: Option<f64>,
        /// Most motion blur samples per frame (0 = automatic).
        #[serde(default)]
        blur_samples: Option<u32>,
        /// Export loudness in LUFS, -40 to -5 (-10.5 social, -14 YouTube);
        /// 0 turns loudness mastering off.
        #[serde(default)]
        loudness: Option<f64>,
        /// True-peak ceiling in dBTP for loudness exports, -9 to 0.
        #[serde(default)]
        true_peak: Option<f64>,
    },
    AddMarker {
        t: f64,
        #[serde(default)]
        label: String,
    },
    /// Add many markers at once, e.g. a beat grid. Tools set `auto` on the
    /// markers they write.
    AddMarkers {
        markers: Vec<Marker>,
    },
    /// Remove the marker nearest to `t` (seconds), if one is within a frame.
    RemoveMarker {
        t: f64,
    },
    /// Remove markers by label: an exact label, a prefix ending in `*`
    /// (`section:*`), or `all`. With `auto`, only markers a tool wrote.
    ClearMarkers {
        label: String,
        #[serde(default)]
        auto: bool,
    },
}

fn yes() -> bool {
    true
}

/// What an op changed, for logs and for AI agents to read back.
#[derive(Debug, Clone, Default, Serialize, JsonSchema)]
pub struct Applied {
    pub created: Vec<String>,
    pub removed: Vec<String>,
    pub changed: Vec<String>,
}

impl Applied {
    fn merge(&mut self, o: Applied) {
        self.created.extend(o.created);
        self.removed.extend(o.removed);
        self.changed.extend(o.changed);
    }
}

const EPS: f64 = 1e-6;

pub fn apply_all(p: &mut Project, ops: &[Op]) -> Result<Applied> {
    let mut out = Applied::default();
    for (i, op) in ops.iter().enumerate() {
        let a = apply(p, op).with_context(|| format!("op {i} ({})", op_name(op)))?;
        out.merge(a);
    }
    Ok(out)
}

pub fn op_name(op: &Op) -> &'static str {
    match op {
        Op::AddTrack { .. } => "add_track",
        Op::AddClip { .. } => "add_clip",
        Op::Split { .. } => "split",
        Op::SplitAll { .. } => "split_all",
        Op::Trim { .. } => "trim",
        Op::Move { .. } => "move",
        Op::Delete { .. } => "delete",
        Op::DeleteRange { .. } => "delete_range",
        Op::Set { .. } => "set",
        Op::Keyframe { .. } => "keyframe",
        Op::AddEffect { .. } => "add_effect",
        Op::RemoveKeyframe { .. } => "remove_keyframe",
        Op::RemoveEffect { .. } => "remove_effect",
        Op::SetTransition { .. } => "set_transition",
        Op::RemoveTransition { .. } => "remove_transition",
        Op::SetSettings { .. } => "set_settings",
        Op::AddMarker { .. } => "add_marker",
        Op::AddMarkers { .. } => "add_markers",
        Op::RemoveMarker { .. } => "remove_marker",
        Op::ClearMarkers { .. } => "clear_markers",
    }
}

/// True when a marker `label` matches `pattern`: `all` matches every
/// marker, `prefix*` every label starting with `prefix`, anything else only
/// that exact label.
pub fn label_matches(label: &str, pattern: &str) -> bool {
    if pattern == "all" {
        return true;
    }
    match pattern.strip_suffix('*') {
        Some(prefix) => label.starts_with(prefix),
        None => label == pattern,
    }
}

pub fn apply(p: &mut Project, op: &Op) -> Result<Applied> {
    let mut a = Applied::default();
    match op {
        Op::AddTrack { kind, id, index } => {
            let id = id.clone().unwrap_or_else(|| p.next_track_id(*kind));
            if p.track(&id).is_some() {
                bail!("track {id} already exists");
            }
            let t = Track {
                id: id.clone(),
                kind: *kind,
                name: None,
                muted: false,
                hidden: false,
                clips: vec![],
            };
            let at = index.unwrap_or(p.tracks.len()).min(p.tracks.len());
            p.tracks.insert(at, t);
            a.created.push(id);
        }
        Op::AddClip { track, clip } => {
            let mut c = clip.clone();
            if c.duration <= 0.0 {
                bail!("clip duration must be > 0");
            }
            if c.id.is_empty() || p.find_clip(&c.id).is_some() {
                c.id = p.next_clip_id();
            }
            let t = p
                .track_mut(track)
                .ok_or_else(|| anyhow!("no track {track}"))?;
            let id = c.id.clone();
            insert_sorted(t, c);
            a.created.push(id);
        }
        Op::Split { clip, at } => {
            if let Some(new_id) = split(p, clip, *at)? {
                a.created.push(new_id);
                a.changed.push(clip.clone());
            }
        }
        Op::SplitAll { at } => {
            let ids: Vec<String> = p
                .tracks
                .iter()
                .flat_map(|t| t.clips.iter())
                .filter(|c| *at > c.start + EPS && *at < c.end() - EPS)
                .map(|c| c.id.clone())
                .collect();
            for id in ids {
                if let Some(n) = split(p, &id, *at)? {
                    a.created.push(n);
                    a.changed.push(id);
                }
            }
        }
        Op::Trim { clip, start, end } => {
            let c = p.clip_mut(clip).ok_or_else(|| no_clip(clip))?;
            let old_end = c.end();
            if let Some(s) = start {
                let s = s.max(0.0);
                if s >= old_end - EPS {
                    bail!("new start {s} is not before the clip end {old_end}");
                }
                let delta = s - c.start;
                if delta >= 0.0 {
                    c.in_point = c.source_time(s);
                    shift_keys(c, -delta);
                } else {
                    c.in_point = (c.in_point + delta * c.speed.at(0.0)).max(0.0);
                    shift_keys(c, -delta);
                }
                c.start = s;
                c.duration = old_end - s;
            }
            if let Some(e) = end {
                if *e <= c.start + EPS {
                    bail!("new end {e} is not after the clip start {}", c.start);
                }
                c.duration = e - c.start;
            }
            a.changed.push(clip.clone());
            resort(p, clip);
        }
        Op::Move { clip, start, track } => {
            let (ti, ci) = p.find_clip(clip).ok_or_else(|| no_clip(clip))?;
            let mut c = p.tracks[ti].clips.remove(ci);
            c.start = start.max(0.0);
            let target = match track {
                Some(tid) => p
                    .tracks
                    .iter()
                    .position(|t| &t.id == tid)
                    .ok_or_else(|| anyhow!("no track {tid}"))?,
                None => ti,
            };
            insert_sorted(&mut p.tracks[target], c);
            a.changed.push(clip.clone());
        }
        Op::Delete { clip, ripple } => {
            let (ti, ci) = p.find_clip(clip).ok_or_else(|| no_clip(clip))?;
            let c = p.tracks[ti].clips.remove(ci);
            if *ripple {
                for o in p.tracks[ti].clips.iter_mut().filter(|o| o.start >= c.start) {
                    o.start = (o.start - c.duration).max(0.0);
                }
            }
            a.removed.push(c.id);
        }
        Op::DeleteRange {
            from,
            to,
            tracks,
            ripple,
        } => {
            a.merge(delete_range(p, *from, *to, tracks.as_deref(), *ripple)?);
        }
        Op::Set { clip, path, value } => {
            let c = p.clip_mut(clip).ok_or_else(|| no_clip(clip))?;
            if path.starts_with("shape.") && c.shape.is_none() {
                bail!("{path}: {}", not_shape(&c.id));
            }
            let mut v = serde_json::to_value(&*c)?;
            set_path(&mut v, path, value.clone())?;
            let mut new: Clip = serde_json::from_value(v)
                .with_context(|| format!("value for {path} has the wrong type"))?;
            new.id = c.id.clone();
            *c = new;
            a.changed.push(clip.clone());
            resort(p, clip);
        }
        Op::Keyframe {
            clip,
            path,
            t,
            v,
            ease,
        } => {
            let c = p.clip_mut(clip).ok_or_else(|| no_clip(clip))?;
            let anim = anim_at_path(c, path)?;
            anim.set_key(*t, *v, *ease);
            a.changed.push(clip.clone());
        }
        Op::RemoveKeyframe { clip, path, t } => {
            let tol = 0.5 / p.settings.fps.max(1.0);
            let c = p.clip_mut(clip).ok_or_else(|| no_clip(clip))?;
            let anim = anim_at_path(c, path)?;
            if !anim.remove_key(*t, tol) {
                bail!("{clip}: no keyframe on {path} at {t:.3}s");
            }
            a.changed.push(clip.clone());
        }
        Op::AddEffect {
            clip,
            plugin,
            params,
        } => {
            let c = p.clip_mut(clip).ok_or_else(|| no_clip(clip))?;
            c.effects.push(EffectRef {
                plugin: plugin.clone(),
                params: params.clone(),
                disabled: false,
            });
            a.changed.push(clip.clone());
        }
        Op::RemoveEffect {
            clip,
            index,
            plugin,
        } => {
            let c = p.clip_mut(clip).ok_or_else(|| no_clip(clip))?;
            match (index, plugin) {
                (Some(i), _) if *i < c.effects.len() => {
                    c.effects.remove(*i);
                }
                (_, Some(pl)) => c.effects.retain(|e| &e.plugin != pl),
                _ => bail!("give a valid effect index or plugin id"),
            }
            a.changed.push(clip.clone());
        }
        Op::SetTransition {
            clip,
            plugin,
            duration,
            params,
        } => {
            if *duration <= 0.0 {
                bail!("transition duration must be > 0");
            }
            let c = p.clip_mut(clip).ok_or_else(|| no_clip(clip))?;
            c.transition = Some(TransitionRef {
                plugin: plugin.clone(),
                duration: *duration,
                params: params.clone(),
            });
            a.changed.push(clip.clone());
        }
        Op::RemoveTransition { clip } => {
            let c = p.clip_mut(clip).ok_or_else(|| no_clip(clip))?;
            c.transition = None;
            a.changed.push(clip.clone());
        }
        Op::SetSettings {
            width,
            height,
            fps,
            background,
            motion_blur,
            shutter_angle,
            blur_samples,
            loudness,
            true_peak,
        } => {
            let s = &mut p.settings;
            if let Some(l) = *loudness {
                crate::validate::check_loudness(l)?;
                s.loudness = (l != 0.0).then_some(l);
            }
            if let Some(tp) = *true_peak {
                crate::validate::check_true_peak(tp)?;
                s.true_peak = tp;
            }
            if let Some(on) = motion_blur {
                s.motion_blur.on = *on;
            }
            if let Some(a) = shutter_angle {
                if !(0.0..=720.0).contains(a) {
                    bail!("shutter_angle must be between 0 and 720 degrees");
                }
                s.motion_blur.angle = *a;
            }
            if let Some(n) = blur_samples {
                s.motion_blur.samples = (*n).min(64);
            }
            if let Some(w) = width {
                s.width = even(*w);
            }
            if let Some(h) = height {
                s.height = even(*h);
            }
            if let Some(f) = fps {
                if *f <= 0.0 || *f > 240.0 {
                    bail!("fps must be between 0 and 240");
                }
                s.fps = *f;
            }
            if let Some(b) = background {
                s.background = b.clone();
            }
            a.changed.push("settings".into());
        }
        Op::AddMarker { t, label } => {
            let m = Marker {
                t: *t,
                label: label.clone(),
                auto: false,
            };
            add_markers(p, &[m])?;
            a.changed.push("markers".into());
        }
        Op::AddMarkers { markers } => {
            add_markers(p, markers)?;
            if !markers.is_empty() {
                a.changed.push("markers".into());
            }
        }
        Op::RemoveMarker { t } => {
            remove_marker(p, *t)?;
            a.changed.push("markers".into());
        }
        Op::ClearMarkers { label, auto } => {
            let before = p.markers.len();
            p.markers
                .retain(|m| (*auto && !m.auto) || !label_matches(&m.label, label));
            if p.markers.len() != before {
                a.changed.push("markers".into());
            }
        }
    }
    Ok(a)
}

fn even(v: u32) -> u32 {
    (v.max(2) / 2) * 2
}

/// Adds `markers`, keeping all markers in time order.
fn add_markers(p: &mut Project, markers: &[Marker]) -> Result<()> {
    if let Some(m) = markers.iter().find(|m| !m.t.is_finite() || m.t < 0.0) {
        let which = match m.label.as_str() {
            "" => String::new(),
            l => format!(" for '{l}'"),
        };
        bail!("marker time must be 0 or more seconds, got {}{which}", m.t);
    }
    p.markers.extend_from_slice(markers);
    p.markers.sort_by(|a, b| a.t.total_cmp(&b.t));
    Ok(())
}

/// Removes the marker nearest to `t` if it is within one frame.
fn remove_marker(p: &mut Project, t: f64) -> Result<()> {
    if !t.is_finite() {
        bail!("marker time must be a number of seconds, got {t}");
    }
    let tol = 1.0 / p.settings.fps.max(1.0);
    let Some((i, m)) = p
        .markers
        .iter()
        .enumerate()
        .min_by(|x, y| (x.1.t - t).abs().total_cmp(&(y.1.t - t).abs()))
    else {
        bail!("the project has no markers to remove");
    };
    if (m.t - t).abs() > tol + EPS {
        bail!(
            "no marker within one frame ({tol:.3}s) of {t:.3}s; the nearest is '{}' at {:.3}s",
            m.label,
            m.t
        );
    }
    p.markers.remove(i);
    Ok(())
}

fn no_clip(id: &str) -> anyhow::Error {
    anyhow!("no clip {id}")
}

fn insert_sorted(t: &mut Track, c: Clip) {
    let at = t.clips.partition_point(|o| o.start <= c.start);
    t.clips.insert(at, c);
}

fn resort(p: &mut Project, clip: &str) {
    if let Some((ti, _)) = p.find_clip(clip) {
        p.tracks[ti]
            .clips
            .sort_by(|a, b| a.start.total_cmp(&b.start));
    }
}

fn shift_keys(c: &mut Clip, dt: f64) {
    let shift = |a: &mut Anim| *a = a.shifted(dt);
    shift(&mut c.speed);
    shift(&mut c.volume);
    shift(&mut c.transform.x);
    shift(&mut c.transform.y);
    shift(&mut c.transform.scale);
    shift(&mut c.transform.rotation);
    shift(&mut c.transform.anchor_x);
    shift(&mut c.transform.anchor_y);
    shift(&mut c.transform.opacity);
    shift(&mut c.transform.shake);
    for e in &mut c.effects {
        for v in e.params.values_mut() {
            shift(v);
        }
    }
    if let Some(s) = &mut c.shape {
        s.anims_mut().into_iter().for_each(shift);
    }
}

/// Splits clip `id` at timeline time `at`. Returns the id of the right half.
pub fn split(p: &mut Project, id: &str, at: f64) -> Result<Option<String>> {
    let (ti, ci) = p.find_clip(id).ok_or_else(|| no_clip(id))?;
    let c = &p.tracks[ti].clips[ci];
    if at <= c.start + EPS || at >= c.end() - EPS {
        return Ok(None);
    }
    let local = at - c.start;
    let mut right = c.clone();
    right.id = p.next_clip_id();
    right.start = at;
    right.duration = c.end() - at;
    right.in_point = c.source_time(at);
    right.transition = None;
    right.fade_in = 0.0;
    shift_keys(&mut right, -local);
    let left = &mut p.tracks[ti].clips[ci];
    left.duration = local;
    left.fade_out = 0.0;
    let new_id = right.id.clone();
    p.tracks[ti].clips.insert(ci + 1, right);
    Ok(Some(new_id))
}

/// Removes [from, to) from the chosen tracks, splitting clips at the edges.
pub fn delete_range(
    p: &mut Project,
    from: f64,
    to: f64,
    tracks: Option<&[String]>,
    ripple: bool,
) -> Result<Applied> {
    if to <= from + EPS {
        bail!("range end must be after its start");
    }
    let mut a = Applied::default();
    let chosen: Vec<usize> = p
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| tracks.is_none_or(|ids| ids.contains(&t.id)))
        .map(|(i, _)| i)
        .collect();
    for &ti in &chosen {
        let ids: Vec<String> = p.tracks[ti].clips.iter().map(|c| c.id.clone()).collect();
        for id in ids {
            let (start, end) = {
                let c = p.clip(&id).unwrap();
                (c.start, c.end())
            };
            if end <= from + EPS || start >= to - EPS {
                continue;
            }
            let mut middle = id.clone();
            if start < from - EPS
                && let Some(r) = split(p, &id, from)?
            {
                a.created.push(r.clone());
                middle = r;
            }
            let mid_end = p.clip(&middle).unwrap().end();
            if mid_end > to + EPS
                && let Some(r) = split(p, &middle, to)?
            {
                a.created.push(r);
            }
            let (t2, c2) = p.find_clip(&middle).unwrap();
            let removed = p.tracks[t2].clips.remove(c2);
            a.created.retain(|x| *x != removed.id);
            a.removed.push(removed.id);
        }
        if ripple {
            let gap = to - from;
            for c in p.tracks[ti]
                .clips
                .iter_mut()
                .filter(|c| c.start >= to - EPS)
            {
                c.start -= gap;
                a.changed.push(c.id.clone());
            }
        }
    }
    if ripple && tracks.is_none() {
        let gap = to - from;
        p.markers.retain(|m| m.t < from || m.t >= to);
        for m in p.markers.iter_mut().filter(|m| m.t >= to) {
            m.t -= gap;
        }
    }
    Ok(a)
}

/// Removes many ranges at once (silence cut, text cut). Ranges may be unsorted
/// or overlap; they are merged and applied from the end so times stay valid.
pub fn delete_ranges(
    p: &mut Project,
    ranges: &[(f64, f64)],
    tracks: Option<&[String]>,
) -> Result<Applied> {
    let mut rs: Vec<(f64, f64)> = ranges.iter().copied().filter(|(a, b)| b > a).collect();
    rs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<(f64, f64)> = Vec::new();
    for r in rs {
        match merged.last_mut() {
            Some(last) if r.0 <= last.1 + EPS => last.1 = last.1.max(r.1),
            _ => merged.push(r),
        }
    }
    let mut out = Applied::default();
    for (from, to) in merged.into_iter().rev() {
        out.merge(delete_range(p, from, to, tracks, true)?);
    }
    Ok(out)
}

fn set_path(root: &mut serde_json::Value, path: &str, value: serde_json::Value) -> Result<()> {
    let mut cur = root;
    let parts: Vec<&str> = path.split('.').collect();
    for (i, part) in parts.iter().enumerate() {
        let last = i == parts.len() - 1;
        if let Ok(idx) = part.parse::<usize>() {
            let arr = cur
                .as_array_mut()
                .ok_or_else(|| anyhow!("{path}: {part} is not a list index here"))?;
            let len = arr.len();
            let slot = arr
                .get_mut(idx)
                .ok_or_else(|| anyhow!("{path}: index {idx} out of range (len {len})"))?;
            if last {
                *slot = value;
                return Ok(());
            }
            cur = slot;
        } else {
            if cur.is_null() {
                *cur = serde_json::Value::Object(Default::default());
            }
            let obj = cur
                .as_object_mut()
                .ok_or_else(|| anyhow!("{path}: {part} has no fields"))?;
            if last {
                obj.insert(part.to_string(), value);
                return Ok(());
            }
            cur = obj
                .entry(part.to_string())
                .or_insert(serde_json::Value::Null);
        }
    }
    Ok(())
}

fn anim_at_path<'a>(c: &'a mut Clip, path: &str) -> Result<&'a mut Anim> {
    let parts: Vec<&str> = path.split('.').collect();
    Ok(match parts.as_slice() {
        ["speed"] => &mut c.speed,
        ["volume"] => &mut c.volume,
        ["transform", "x"] | ["x"] => &mut c.transform.x,
        ["transform", "y"] | ["y"] => &mut c.transform.y,
        ["transform", "scale"] | ["scale"] => &mut c.transform.scale,
        ["transform", "rotation"] | ["rotation"] => &mut c.transform.rotation,
        ["transform", "opacity"] | ["opacity"] => &mut c.transform.opacity,
        ["transform", "anchor_x"] | ["anchor_x"] => &mut c.transform.anchor_x,
        ["transform", "anchor_y"] | ["anchor_y"] => &mut c.transform.anchor_y,
        ["transform", "shake"] | ["shake"] => &mut c.transform.shake,
        ["effects", idx, param] | ["effects", idx, "params", param] => {
            let i: usize = idx
                .parse()
                .map_err(|_| anyhow!("{path}: {idx} is not an effect index"))?;
            let e = c
                .effects
                .get_mut(i)
                .ok_or_else(|| anyhow!("{path}: no effect {i}"))?;
            e.params
                .entry(param.to_string())
                .or_insert(Anim::Const(0.0))
        }
        ["shape", field] => {
            let Some(s) = c.shape.as_mut() else {
                bail!("{path}: {}", not_shape(&c.id));
            };
            s.anim_mut(field).ok_or_else(|| {
                anyhow!(
                    "{path} cannot be animated (shapes animate {})",
                    ShapeStyle::ANIMATED
                        .map(|f| format!("shape.{f}"))
                        .join(", ")
                )
            })?
        }
        _ => bail!(
            "{path} cannot be animated (use speed, volume, transform.x/y/scale/rotation/opacity/anchor_x/anchor_y/shake, effects.N.param or shape.width/height/radius/stroke_width/trim_start/trim_end/trim_offset)"
        ),
    })
}

fn not_shape(id: &str) -> String {
    format!("clip {id} is not a shape clip (add one with the shape tool)")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Project;

    fn proj() -> Project {
        let mut p = Project::default();
        apply(
            &mut p,
            &Op::AddClip {
                track: "v1".into(),
                clip: Clip::media("a.mp4", 0.0, 4.0),
            },
        )
        .unwrap();
        apply(
            &mut p,
            &Op::AddClip {
                track: "v1".into(),
                clip: Clip::media("b.mp4", 4.0, 2.0),
            },
        )
        .unwrap();
        p
    }

    #[test]
    fn split_keeps_source_time() {
        let mut p = proj();
        let r = split(&mut p, "c1", 1.5).unwrap().unwrap();
        let left = p.clip("c1").unwrap();
        let right = p.clip(&r).unwrap();
        assert!((left.duration - 1.5).abs() < 1e-9);
        assert!((right.start - 1.5).abs() < 1e-9);
        assert!((right.in_point - 1.5).abs() < 1e-9);
        assert!((right.duration - 2.5).abs() < 1e-9);
    }

    #[test]
    fn split_with_speed() {
        let mut p = proj();
        apply(
            &mut p,
            &Op::Set {
                clip: "c1".into(),
                path: "speed".into(),
                value: serde_json::json!(2.0),
            },
        )
        .unwrap();
        let r = split(&mut p, "c1", 1.0).unwrap().unwrap();
        assert!((p.clip(&r).unwrap().in_point - 2.0).abs() < 1e-9);
    }

    #[test]
    fn ripple_delete_range_closes_gap() {
        let mut p = proj();
        delete_range(&mut p, 1.0, 2.0, None, true).unwrap();
        let v1 = &p.track("v1").unwrap().clips;
        assert_eq!(v1.len(), 3);
        assert!((v1[0].duration - 1.0).abs() < 1e-9);
        assert!((v1[1].start - 1.0).abs() < 1e-9);
        assert!((v1[1].in_point - 2.0).abs() < 1e-9);
        assert!((v1[2].start - 3.0).abs() < 1e-9);
        assert!((p.duration() - 5.0).abs() < 1e-9);
    }

    #[test]
    fn delete_many_ranges() {
        let mut p = proj();
        delete_ranges(&mut p, &[(5.0, 5.5), (0.5, 1.0), (0.9, 1.2)], None).unwrap();
        assert!((p.duration() - (6.0 - 0.7 - 0.5)).abs() < 1e-9);
    }

    #[test]
    fn trim_start_moves_in_point() {
        let mut p = proj();
        apply(
            &mut p,
            &Op::Trim {
                clip: "c1".into(),
                start: Some(1.0),
                end: None,
            },
        )
        .unwrap();
        let c = p.clip("c1").unwrap();
        assert!((c.in_point - 1.0).abs() < 1e-9);
        assert!((c.duration - 3.0).abs() < 1e-9);
    }

    #[test]
    fn set_and_keyframe() {
        let mut p = proj();
        apply(
            &mut p,
            &Op::Set {
                clip: "c1".into(),
                path: "transform.fit".into(),
                value: serde_json::json!("cover"),
            },
        )
        .unwrap();
        apply(
            &mut p,
            &Op::Keyframe {
                clip: "c1".into(),
                path: "transform.scale".into(),
                t: 0.5,
                v: 1.2,
                ease: Ease::Out,
            },
        )
        .unwrap();
        let c = p.clip("c1").unwrap();
        assert_eq!(c.transform.fit, crate::model::Fit::Cover);
        assert!((c.transform.scale.at(0.5) - 1.2).abs() < 1e-9);
        assert!((c.transform.scale.at(0.0) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn anchor_and_shake_take_keys_and_survive_a_split() {
        let mut p = proj();
        let key = |path: &str, t: f64, v: f64| Op::Keyframe {
            clip: "c1".into(),
            path: path.into(),
            t,
            v,
            ease: Ease::Out,
        };
        let ops = [
            key("transform.anchor_x", 2.0, 0.9),
            key("anchor_y", 2.0, 0.2),
            key("transform.shake", 2.0, 0.015),
            key("transform.shake", 2.5, 0.0),
            Op::Set {
                clip: "c1".into(),
                path: "transform.shake_speed".into(),
                value: serde_json::json!(8),
            },
        ];
        apply_all(&mut p, &ops).unwrap();
        let tr = &p.clip("c1").unwrap().transform;
        assert_eq!(tr.anchor_x.at(0.0), 0.5, "starts from the default");
        assert_eq!((tr.anchor_x.at(2.0), tr.anchor_y.at(2.0)), (0.9, 0.2));
        assert_eq!(tr.shake.at(2.0), 0.015);
        assert_eq!(tr.shake_speed, 8.0);
        let right = split(&mut p, "c1", 1.0).unwrap().unwrap();
        let tr = &p.clip(&right).unwrap().transform;
        assert_eq!(tr.shake.at(1.0), 0.015, "keys move with the split");
        assert_eq!(tr.anchor_x.at(1.0), 0.9);
        let e = apply(&mut p, &key("transform.anchor_z", 0.0, 1.0)).unwrap_err();
        assert!(e.to_string().contains("anchor_x"), "{e}");
    }

    #[test]
    fn a_split_inside_a_punch_keeps_its_anchor_and_decay() {
        use crate::anim::Key;
        let mut p = proj();
        let keys = |k: &[(f64, f64, Ease)]| {
            let k: Vec<_> = k.iter().map(|&(t, v, ease)| Key { t, v, ease }).collect();
            Anim::Keys(k)
        };
        let c = p.clip_mut("c1").unwrap();
        let hold = Ease::Hold;
        c.transform.anchor_x = keys(&[(0.0, 0.5, hold), (0.98, 0.8, hold), (1.3, 0.5, hold)]);
        c.transform.scale = keys(&[
            (0.0, 1.0, Ease::Linear),
            (0.98, 1.0, Ease::Linear),
            (1.0, 1.1, Ease::Out),
            (1.3, 1.0, Ease::Linear),
        ]);
        let before = c.transform.clone();
        let right = split(&mut p, "c1", 1.1).unwrap().unwrap();
        let after = &p.clip(&right).unwrap().transform;
        // Off the key times, where the anchor jumps.
        for i in 0..30 {
            let t = f64::from(i) / 100.0 + 0.005;
            let pair = |a: &Anim, b: &Anim| (a.at(t), b.at(t + 1.1));
            let (got, want) = pair(&after.anchor_x, &before.anchor_x);
            assert!((got - want).abs() < 1e-9, "anchor at {t}: {got} vs {want}");
            let (got, want) = pair(&after.scale, &before.scale);
            assert!((got - want).abs() < 1e-9, "scale at {t}: {got} vs {want}");
        }
    }

    #[test]
    fn default_anchor_and_shake_stay_out_of_the_file() {
        let p = proj();
        let json = p.to_json();
        for field in ["anchor", "shake"] {
            assert!(!json.contains(field), "{field} in {json}");
        }
        let again = Project::from_json(&json).unwrap();
        assert_eq!(again.to_json(), json, "saves byte for byte the same");
    }

    #[test]
    fn ops_from_json() {
        let ops: Vec<Op> = serde_json::from_str(
            r#"[{"op":"split","clip":"c1","at":2},{"op":"add_effect","clip":"c1","plugin":"shake","params":{"amount":0.03}},
                {"op":"set_transition","clip":"c2","plugin":"flash","duration":0.2}]"#,
        )
        .unwrap();
        let mut p = proj();
        let a = apply_all(&mut p, &ops).unwrap();
        assert_eq!(a.created.len(), 1);
        assert_eq!(p.clip("c1").unwrap().effects.len(), 1);
    }

    #[test]
    fn bad_op_names_clip() {
        let mut p = proj();
        let e = apply_all(
            &mut p,
            &[Op::Split {
                clip: "zz".into(),
                at: 1.0,
            }],
        )
        .unwrap_err();
        assert!(format!("{e:#}").contains("no clip zz"));
    }

    #[test]
    fn remove_keyframe_within_half_a_frame() {
        let mut p = proj();
        let ops: Vec<Op> = serde_json::from_str(
            r#"[{"op":"keyframe","clip":"c1","path":"transform.scale","t":0,"v":1},
                {"op":"keyframe","clip":"c1","path":"transform.scale","t":1,"v":2,"ease":"bounce"}]"#,
        )
        .unwrap();
        apply_all(&mut p, &ops).unwrap();
        let rm = |t| Op::RemoveKeyframe {
            clip: "c1".into(),
            path: "transform.scale".into(),
            t,
        };
        assert!(apply(&mut p, &rm(1.5)).is_err());
        apply(&mut p, &rm(1.01)).unwrap();
        assert!(!p.clip("c1").unwrap().transform.scale.is_animated());
    }

    #[test]
    fn markers_remove_within_a_frame_and_clear_by_label() {
        let mut p = proj();
        let ops: Vec<Op> = serde_json::from_str(
            r#"[{"op":"add_marker","t":1,"label":"beat"},
                {"op":"add_marker","t":2,"label":"downbeat"},
                {"op":"add_marker","t":2,"label":"section:drop"},
                {"op":"add_marker","t":3,"label":"section:calm"},
                {"op":"add_marker","t":4,"label":"intro"}]"#,
        )
        .unwrap();
        apply_all(&mut p, &ops).unwrap();
        let labels =
            |p: &Project| -> Vec<String> { p.markers.iter().map(|m| m.label.clone()).collect() };
        // Within one frame (1/30 s) only.
        let e = apply(&mut p, &Op::RemoveMarker { t: 1.05 }).unwrap_err();
        assert!(e.to_string().contains("nearest is 'beat' at 1.000s"), "{e}");
        // NaN is no time: it must not remove the first marker.
        let e = apply(&mut p, &Op::RemoveMarker { t: f64::NAN }).unwrap_err();
        assert!(e.to_string().contains("got NaN"), "{e}");
        assert_eq!(p.markers.len(), 5);
        let a = apply(&mut p, &Op::RemoveMarker { t: 1.02 }).unwrap();
        assert_eq!(a.changed, ["markers"]);
        assert_eq!(
            labels(&p),
            ["downbeat", "section:drop", "section:calm", "intro"]
        );
        let clear = |label: &str| Op::ClearMarkers {
            label: label.into(),
            auto: false,
        };
        let back: Op =
            serde_json::from_str(r#"{"op":"clear_markers","label":"section:*"}"#).unwrap();
        assert_eq!(back, clear("section:*"));
        assert_eq!(op_name(&back), "clear_markers");
        apply(&mut p, &back).unwrap();
        assert_eq!(labels(&p), ["downbeat", "intro"]);
        // An exact label does not match longer ones, and clearing nothing is fine.
        let a = apply(&mut p, &clear("down")).unwrap();
        assert!(a.changed.is_empty());
        apply(&mut p, &clear("all")).unwrap();
        assert!(p.markers.is_empty());
        assert!(apply(&mut p, &Op::RemoveMarker { t: 1.0 }).is_err());
        assert!(
            apply(
                &mut p,
                &Op::AddMarker {
                    t: -1.0,
                    label: String::new()
                }
            )
            .is_err()
        );
    }

    #[test]
    fn marker_edits_undo() {
        let mut ed = crate::Editor::new(proj());
        ed.edit(&[Op::AddMarker {
            t: 1.0,
            label: "beat".into(),
        }])
        .unwrap();
        ed.edit(&[Op::ClearMarkers {
            label: "all".into(),
            auto: false,
        }])
        .unwrap();
        assert!(ed.project().markers.is_empty());
        assert!(ed.undo());
        assert_eq!(ed.project().markers.len(), 1);
    }

    #[test]
    fn auto_markers_clear_apart_from_your_own() {
        let mut p = proj();
        let ops: Vec<Op> = serde_json::from_str(
            r#"[{"op":"add_marker","t":5,"label":"drop"},
                {"op":"add_markers","markers":[
                    {"t":2,"label":"drop","auto":true},
                    {"t":1,"label":"beat","auto":true},
                    {"t":5,"label":"beat","auto":true}]}]"#,
        )
        .unwrap();
        let a = apply_all(&mut p, &ops).unwrap();
        assert_eq!(a.changed, ["markers", "markers"]);
        assert_eq!(op_name(&ops[1]), "add_markers");
        let marks = |p: &Project| -> Vec<(f64, String, bool)> {
            p.markers
                .iter()
                .map(|m| (m.t, m.label.clone(), m.auto))
                .collect()
        };
        let m = |t: f64, l: &str, auto: bool| (t, l.to_string(), auto);
        // One sort for the whole batch; your own marker keeps its place.
        assert_eq!(
            marks(&p),
            [
                m(1.0, "beat", true),
                m(2.0, "drop", true),
                m(5.0, "drop", false),
                m(5.0, "beat", true)
            ]
        );
        // `auto` leaves your own `drop` alone; without it, both go.
        let clear = |label: &str, auto: bool| Op::ClearMarkers {
            label: label.into(),
            auto,
        };
        apply(&mut p, &clear("drop", true)).unwrap();
        assert_eq!(
            marks(&p),
            [
                m(1.0, "beat", true),
                m(5.0, "drop", false),
                m(5.0, "beat", true)
            ]
        );
        apply(&mut p, &clear("all", false)).unwrap();
        assert!(p.markers.is_empty());
        // Your own markers never save `auto`; a bad time names the marker.
        apply(&mut p, &ops[0]).unwrap();
        let json = serde_json::to_string(&p.markers).unwrap();
        assert_eq!(json, r#"[{"t":5.0,"label":"drop"}]"#);
        let bad = Op::AddMarkers {
            markers: vec![Marker {
                t: f64::NAN,
                label: "beat".into(),
                auto: true,
            }],
        };
        let e = apply(&mut p, &bad).unwrap_err();
        assert!(e.to_string().contains("got NaN for 'beat'"), "{e}");
    }

    /// proj() plus a shape clip `c3` from 6 to 10 s.
    fn with_shape() -> Project {
        let mut p = proj();
        let mut c = Clip::new(6.0, 4.0);
        c.shape = Some(ShapeStyle::default());
        apply(
            &mut p,
            &Op::AddClip {
                track: "v1".into(),
                clip: c,
            },
        )
        .unwrap();
        p
    }

    #[test]
    fn shape_fields_take_keys_and_values() {
        let mut p = with_shape();
        let ops: Vec<Op> = serde_json::from_str(
            r#"[{"op":"keyframe","clip":"c3","path":"shape.trim_end","t":0,"v":0},
                {"op":"keyframe","clip":"c3","path":"shape.trim_end","t":2,"v":1,"ease":"easy_ease"},
                {"op":"keyframe","clip":"c3","path":"shape.radius","t":1,"v":20},
                {"op":"set","clip":"c3","path":"shape.width","value":300},
                {"op":"set","clip":"c3","path":"shape.stroke_width","value":[{"t":0,"v":2},{"t":4,"v":10}]}]"#,
        )
        .unwrap();
        apply_all(&mut p, &ops).unwrap();
        let s = p.clip("c3").unwrap().shape.as_ref().unwrap();
        assert!((s.trim_end.at(1.0) - 0.5).abs() < 1e-9);
        assert!(s.width.is_const(300.0));
        assert!((s.stroke_width.at(2.0) - 6.0).abs() < 1e-9);
        // Splitting moves the right half's keys with it.
        let right = split(&mut p, "c3", 7.0).unwrap().unwrap();
        let r = p.clip(&right).unwrap().shape.as_ref().unwrap();
        assert!((r.trim_end.at(0.0) - 0.5).abs() < 1e-9);
        assert!((r.trim_end.at(1.0) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn shape_paths_explain_mistakes() {
        let mut p = with_shape();
        let key = |clip: &str, path: &str| Op::Keyframe {
            clip: clip.into(),
            path: path.into(),
            t: 0.0,
            v: 1.0,
            ease: Ease::Linear,
        };
        let e = apply(&mut p, &key("c1", "shape.width")).unwrap_err();
        assert!(e.to_string().contains("not a shape clip"), "{e}");
        let e = apply(&mut p, &key("c3", "shape.points")).unwrap_err();
        assert!(e.to_string().contains("shape.trim_offset"), "{e}");
        let set = Op::Set {
            clip: "c1".into(),
            path: "shape.width".into(),
            value: serde_json::json!(10),
        };
        assert!(apply(&mut p, &set).is_err());
        assert!(p.clip("c1").unwrap().shape.is_none());
    }
}
