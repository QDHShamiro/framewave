use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::anim::Anim;
use crate::motion::Animate;
use crate::shape::ShapeStyle;
use crate::text_motion::TextAnim;

pub const FORMAT_VERSION: u32 = 1;

/// A Framewave project. Saved as plain JSON (`*.fw.json`) so people, scripts
/// and AI agents can read, diff and edit it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Project {
    #[serde(default = "format_version")]
    pub version: u32,
    #[serde(default)]
    pub settings: Settings,
    /// Tracks from bottom to top: later video tracks are drawn over earlier ones.
    #[serde(default)]
    pub tracks: Vec<Track>,
    /// Named points on the timeline (beats, drops, notes for the editor).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<Marker>,
}

fn format_version() -> u32 {
    FORMAT_VERSION
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Settings {
    pub width: u32,
    pub height: u32,
    /// Frames per second, e.g. 30, 60 or 29.97.
    pub fps: f64,
    /// Canvas colour behind everything, `#rrggbb`.
    #[serde(default = "black")]
    pub background: String,
    #[serde(default = "sample_rate")]
    pub sample_rate: u32,
    /// Motion blur from movement, on by default.
    #[serde(default, skip_serializing_if = "MotionBlur::is_default")]
    pub motion_blur: MotionBlur,
    /// Export loudness in LUFS (EBU R128), e.g. -10.5 for social video or
    /// -14 for YouTube. Unset leaves the mix as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loudness: Option<f64>,
    /// True-peak ceiling in dBTP for `loudness` exports.
    #[serde(
        default = "default_true_peak",
        skip_serializing_if = "is_default_true_peak"
    )]
    pub true_peak: f64,
}

fn black() -> String {
    "#000000".into()
}
fn sample_rate() -> u32 {
    48_000
}
/// Default true-peak ceiling: -1.5 dBTP leaves room for lossy encoders.
pub const DEFAULT_TRUE_PEAK: f64 = -1.5;
fn default_true_peak() -> f64 {
    DEFAULT_TRUE_PEAK
}
fn is_default_true_peak(v: &f64) -> bool {
    *v == DEFAULT_TRUE_PEAK
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            width: 1920,
            height: 1080,
            fps: 30.0,
            background: black(),
            sample_rate: 48_000,
            motion_blur: MotionBlur::default(),
            loudness: None,
            true_peak: DEFAULT_TRUE_PEAK,
        }
    }
}

/// Motion blur from movement, like After Effects: a clip that moves, turns
/// or zooms is drawn several times across the shutter and averaged. Clips
/// that stand still cost nothing extra.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MotionBlur {
    #[serde(default = "yes")]
    pub on: bool,
    /// Shutter angle in degrees: 180 = film look, 360 = longest smear.
    #[serde(default = "half_turn")]
    pub angle: f64,
    /// Most samples per frame; 0 = automatic (more for faster moves, max 32).
    #[serde(default, skip_serializing_if = "is_zero_u")]
    pub samples: u32,
}

fn yes() -> bool {
    true
}
fn half_turn() -> f64 {
    180.0
}
fn is_zero_u(v: &u32) -> bool {
    *v == 0
}

impl Default for MotionBlur {
    fn default() -> Self {
        MotionBlur {
            on: true,
            angle: 180.0,
            samples: 0,
        }
    }
}

impl MotionBlur {
    pub fn is_default(&self) -> bool {
        *self == MotionBlur::default()
    }

    /// Shutter length in seconds at `fps` (0 when off).
    pub fn shutter(&self, fps: f64) -> f64 {
        if !self.on || fps <= 0.0 {
            return 0.0;
        }
        self.angle.clamp(0.0, 720.0) / 360.0 / fps
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    Video,
    Audio,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Track {
    pub id: String,
    pub kind: TrackKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub muted: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
    #[serde(default)]
    pub clips: Vec<Clip>,
}

fn is_false(b: &bool) -> bool {
    !*b
}
fn is_one(a: &Anim) -> bool {
    a.is_const(1.0)
}
fn is_zero(a: &Anim) -> bool {
    a.is_const(0.0)
}
fn is_zero_f(v: &f64) -> bool {
    *v == 0.0
}

/// One item on a track. Exactly one of `src`, `text`, `color`, `shape` or
/// `adjust` says what it shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Clip {
    #[serde(default)]
    pub id: String,
    /// Timeline position in seconds.
    pub start: f64,
    /// Length on the timeline in seconds.
    pub duration: f64,
    /// Media file (video, image or audio).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub src: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<TextStyle>,
    /// Solid colour `#rrggbb` or `#rrggbbaa`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Vector shape (box, circle, line, star, pie...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<ShapeStyle>,
    /// Adjustment layer: its effects apply to everything below it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub adjust: bool,
    /// Where the clip starts inside the source file, in seconds.
    #[serde(rename = "in", default, skip_serializing_if = "is_zero_f")]
    pub in_point: f64,
    /// Playback speed (1 = normal). Animate it for speed ramps.
    #[serde(default = "Anim::one", skip_serializing_if = "is_one")]
    pub speed: Anim,
    #[serde(default, skip_serializing_if = "Transform::is_default")]
    pub transform: Transform,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<EffectRef>,
    /// Transition from the previous clip on the same track into this one.
    /// It is centred on this clip's start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition: Option<TransitionRef>,
    /// Gain (1 = 0 dB).
    #[serde(default = "Anim::one", skip_serializing_if = "is_one")]
    pub volume: Anim,
    #[serde(default, skip_serializing_if = "is_zero_f")]
    pub fade_in: f64,
    #[serde(default, skip_serializing_if = "is_zero_f")]
    pub fade_out: f64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub muted: bool,
    #[serde(default, skip_serializing_if = "Blend::is_normal")]
    pub blend: Blend,
    /// Ready-made in / out / loop animation (pop, slide, bounce, pulse...).
    #[serde(default, skip_serializing_if = "Animate::is_empty")]
    pub animate: Animate,
    /// Motion blur for this clip: `false` turns it off, `true` turns it on
    /// even when the project has it off. Unset = like the project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_blur: Option<bool>,
    /// Set by `enhance`: the original media and what was done to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enhance: Option<Enhance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// What `enhance` did to a clip, so it can run again from the original
/// media or be undone exactly with `enhance --off`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Enhance {
    /// The original media file.
    pub source: String,
    /// Where the baked copy starts in the original file, in seconds. The
    /// original `in` is `in + offset`.
    #[serde(default, skip_serializing_if = "is_zero_f")]
    pub offset: f64,
    /// Length of the baked copy in seconds (0 = nothing baked, `src` is
    /// still the original).
    #[serde(default, skip_serializing_if = "is_zero_f")]
    pub length: f64,
    /// Steps applied, like `denoise:light`, `stabilize`, `levels` or `audio:clean`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<String>,
    /// The settings the steps came from, so a re-run can start from them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub settings: BTreeMap<String, serde_json::Value>,
    /// Cache key of the baked copy (empty when nothing was baked).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hash: String,
}

impl Clip {
    pub fn new(start: f64, duration: f64) -> Self {
        Clip {
            id: String::new(),
            start,
            duration,
            src: None,
            text: None,
            color: None,
            shape: None,
            adjust: false,
            in_point: 0.0,
            speed: Anim::one(),
            transform: Transform::default(),
            effects: Vec::new(),
            transition: None,
            volume: Anim::one(),
            fade_in: 0.0,
            fade_out: 0.0,
            muted: false,
            blend: Blend::Normal,
            animate: Animate::default(),
            motion_blur: None,
            enhance: None,
            name: None,
        }
    }

    pub fn media(src: impl Into<String>, start: f64, duration: f64) -> Self {
        Clip {
            src: Some(src.into()),
            ..Clip::new(start, duration)
        }
    }

    pub fn end(&self) -> f64 {
        self.start + self.duration
    }

    pub fn contains(&self, t: f64) -> bool {
        t >= self.start && t < self.end()
    }

    /// Source time (seconds in the media file) shown at timeline time `t`.
    pub fn source_time(&self, t: f64) -> f64 {
        self.in_point + self.speed.integral(t - self.start)
    }

    pub fn kind(&self) -> ClipKind {
        if self.adjust {
            ClipKind::Adjust
        } else if self.text.is_some() {
            ClipKind::Text
        } else if self.color.is_some() {
            ClipKind::Color
        } else if self.shape.is_some() {
            ClipKind::Shape
        } else {
            ClipKind::Media
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipKind {
    Media,
    Text,
    Color,
    Shape,
    Adjust,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Blend {
    #[default]
    Normal,
    Add,
    Screen,
    Multiply,
    Overlay,
    SoftLight,
    HardLight,
    Darken,
    Lighten,
    Difference,
    Exclusion,
    ColorDodge,
    ColorBurn,
}

impl Blend {
    pub const ALL: [Blend; 13] = [
        Blend::Normal,
        Blend::Add,
        Blend::Screen,
        Blend::Multiply,
        Blend::Overlay,
        Blend::SoftLight,
        Blend::HardLight,
        Blend::Darken,
        Blend::Lighten,
        Blend::Difference,
        Blend::Exclusion,
        Blend::ColorDodge,
        Blend::ColorBurn,
    ];

    pub fn is_normal(&self) -> bool {
        *self == Blend::Normal
    }

    /// Mode number for the blend shader, `None` for the four modes the GPU
    /// blend state does on its own (they need no copy of the canvas).
    pub fn shader_mode(&self) -> Option<u32> {
        match self {
            Blend::Normal | Blend::Add | Blend::Screen | Blend::Multiply => None,
            Blend::Overlay => Some(0),
            Blend::SoftLight => Some(1),
            Blend::HardLight => Some(2),
            Blend::Darken => Some(3),
            Blend::Lighten => Some(4),
            Blend::Difference => Some(5),
            Blend::Exclusion => Some(6),
            Blend::ColorDodge => Some(7),
            Blend::ColorBurn => Some(8),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    /// Whole picture visible, bars where the aspect ratio differs.
    #[default]
    Contain,
    /// Fills the canvas, edges cut off (use for 9:16 from 16:9).
    Cover,
    Stretch,
    /// Original pixel size.
    None,
}

/// Position, size and look of a visual clip. `x`/`y` are pixels from the
/// canvas centre (y grows downwards), `scale` 1 = fitted size,
/// `rotation` in degrees, `crop` = [left, top, right, bottom] in 0..1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Transform {
    #[serde(default, skip_serializing_if = "is_zero")]
    pub x: Anim,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub y: Anim,
    #[serde(default = "Anim::one", skip_serializing_if = "is_one")]
    pub scale: Anim,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rotation: Anim,
    /// Point that stays put while the clip scales and turns, 0..1 across
    /// the fitted picture (the same coordinates as `crop`). 0.5 = centre.
    #[serde(default = "half", skip_serializing_if = "is_half")]
    pub anchor_x: Anim,
    /// Like `anchor_x`, 0 = top, 1 = bottom.
    #[serde(default = "half", skip_serializing_if = "is_half")]
    pub anchor_y: Anim,
    #[serde(default = "Anim::one", skip_serializing_if = "is_one")]
    pub opacity: Anim,
    #[serde(default, skip_serializing_if = "is_no_crop")]
    pub crop: [f64; 4],
    #[serde(default, skip_serializing_if = "is_contain")]
    pub fit: Fit,
    /// Camera shake strength as a fraction of the canvas width (0.015 =
    /// clean hit, 0.03 = loud). Key it as a short spike on a hit.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub shake: Anim,
    /// Shake wobbles per second.
    #[serde(default = "shake_speed", skip_serializing_if = "is_shake_speed")]
    pub shake_speed: f64,
    /// Largest shake tilt in degrees at `shake` 0.02.
    #[serde(default = "shake_rotation", skip_serializing_if = "is_shake_rotation")]
    pub shake_rotation: f64,
}

fn is_no_crop(c: &[f64; 4]) -> bool {
    c.iter().all(|v| *v == 0.0)
}
fn is_contain(f: &Fit) -> bool {
    *f == Fit::Contain
}
fn half() -> Anim {
    Anim::Const(0.5)
}
fn is_half(a: &Anim) -> bool {
    a.is_const(0.5)
}
fn shake_speed() -> f64 {
    12.0
}
fn is_shake_speed(v: &f64) -> bool {
    *v == shake_speed()
}
fn shake_rotation() -> f64 {
    1.0
}
fn is_shake_rotation(v: &f64) -> bool {
    *v == shake_rotation()
}

impl Default for Transform {
    fn default() -> Self {
        Transform {
            x: Anim::Const(0.0),
            y: Anim::Const(0.0),
            scale: Anim::one(),
            rotation: Anim::Const(0.0),
            anchor_x: half(),
            anchor_y: half(),
            opacity: Anim::one(),
            crop: [0.0; 4],
            fit: Fit::Contain,
            shake: Anim::Const(0.0),
            shake_speed: shake_speed(),
            shake_rotation: shake_rotation(),
        }
    }
}

impl Transform {
    pub fn is_default(&self) -> bool {
        *self == Transform::default()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EffectRef {
    /// Plugin id, e.g. `shake`, `glow`, `grade`.
    pub plugin: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, Anim>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub disabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TransitionRef {
    /// Plugin id, e.g. `flash`, `whip`, `glitch`, `zoom`, `fade`.
    pub plugin: String,
    /// Seconds, centred on the cut.
    pub duration: f64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TextStyle {
    pub content: String,
    /// Bundled font name (`Anton`, `Archivo Black`) or a path to a .ttf/.otf.
    #[serde(default = "default_font")]
    pub font: String,
    /// Height in pixels.
    #[serde(default = "default_size")]
    pub size: f64,
    #[serde(default = "white")]
    pub color: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<String>,
    /// Outline thickness in pixels.
    #[serde(default, skip_serializing_if = "is_zero_f")]
    pub outline_width: f64,
    /// Box behind the text, `#rrggbbaa`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    /// Wrap after this many pixels (0 = never).
    #[serde(default, skip_serializing_if = "is_zero_f")]
    pub max_width: f64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub uppercase: bool,
    #[serde(default, skip_serializing_if = "Align::is_center")]
    pub align: Align,
    /// Letter-by-letter or word-by-word animation (typewriter, karaoke...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anim: Option<TextAnim>,
    /// Gradient fill instead of `color`: `linear(#a,#b,deg)` or
    /// `radial(#a,#b)` across the text box.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<String>,
    /// Drop shadow under the letters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<TextShadow>,
    /// Soft coloured light around the letters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glow: Option<TextGlow>,
}

/// Drop shadow: a blurred copy of the letters, offset and drawn below.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TextShadow {
    #[serde(default = "shadow_color")]
    pub color: String,
    /// Offset in pixels (y grows downwards).
    #[serde(default)]
    pub x: f64,
    #[serde(default = "shadow_y")]
    pub y: f64,
    /// Blur radius in pixels.
    #[serde(default = "shadow_blur")]
    pub blur: f64,
}

impl Default for TextShadow {
    fn default() -> Self {
        TextShadow {
            color: shadow_color(),
            x: 0.0,
            y: shadow_y(),
            blur: shadow_blur(),
        }
    }
}

fn shadow_color() -> String {
    "#000000b3".into()
}
fn shadow_y() -> f64 {
    6.0
}
fn shadow_blur() -> f64 {
    12.0
}

/// Outer glow: a blurred, coloured copy of the letters drawn below them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TextGlow {
    #[serde(default = "white")]
    pub color: String,
    /// Blur radius in pixels.
    #[serde(default = "glow_radius")]
    pub radius: f64,
    /// 1 = normal, up to 4 for a neon look.
    #[serde(default = "glow_strength")]
    pub strength: f64,
}

impl Default for TextGlow {
    fn default() -> Self {
        TextGlow {
            color: white(),
            radius: glow_radius(),
            strength: glow_strength(),
        }
    }
}

fn glow_radius() -> f64 {
    24.0
}
fn glow_strength() -> f64 {
    1.0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    Left,
    #[default]
    Center,
    Right,
}

impl Align {
    pub fn is_center(&self) -> bool {
        *self == Align::Center
    }
}

fn default_font() -> String {
    "Anton".into()
}
fn default_size() -> f64 {
    96.0
}
fn white() -> String {
    "#ffffff".into()
}

impl TextStyle {
    pub fn new(content: impl Into<String>) -> Self {
        TextStyle {
            content: content.into(),
            font: default_font(),
            size: default_size(),
            color: white(),
            outline: None,
            outline_width: 0.0,
            background: None,
            max_width: 0.0,
            uppercase: false,
            align: Align::Center,
            anim: None,
            fill: None,
            shadow: None,
            glow: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Marker {
    pub t: f64,
    #[serde(default)]
    pub label: String,
    /// Written by a tool (`beats --mark`), which replaces its own markers
    /// when it runs again. Markers you add yourself never have it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub auto: bool,
}

impl Default for Project {
    fn default() -> Self {
        Project {
            version: FORMAT_VERSION,
            settings: Settings::default(),
            tracks: vec![
                Track {
                    id: "v1".into(),
                    kind: TrackKind::Video,
                    name: None,
                    muted: false,
                    hidden: false,
                    clips: vec![],
                },
                Track {
                    id: "a1".into(),
                    kind: TrackKind::Audio,
                    name: None,
                    muted: false,
                    hidden: false,
                    clips: vec![],
                },
            ],
            markers: vec![],
        }
    }
}

impl Project {
    pub fn with_size(width: u32, height: u32, fps: f64) -> Self {
        let mut p = Project::default();
        p.settings.width = width;
        p.settings.height = height;
        p.settings.fps = fps;
        p
    }

    /// Parses a project. Clips without an id get one, so hand-written or
    /// AI-written JSON can leave ids out.
    pub fn from_json(s: &str) -> anyhow::Result<Self> {
        let mut p: Project = serde_json::from_str(s)?;
        p.normalize();
        Ok(p)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("project serializes")
    }

    pub fn load(path: &std::path::Path) -> anyhow::Result<Self> {
        let s = std::fs::read_to_string(path)
            .map_err(|e| anyhow::anyhow!("cannot read {}: {e}", path.display()))?;
        Self::from_json(&s)
            .map_err(|e| anyhow::anyhow!("{} is not a valid project: {e}", path.display()))
    }

    /// The JSON [`Project::save`] writes. Fails when it would not load back:
    /// JSON has no NaN or infinity, so such a number would turn into null
    /// and break the file.
    pub fn to_file_json(&self) -> anyhow::Result<String> {
        let json = self.to_json();
        if let Err(e) = Self::from_json(&json) {
            anyhow::bail!(
                "not saved: the project would not load back ({e}). Usually a number is NaN or infinite, which a project file cannot hold: use finite numbers"
            );
        }
        Ok(json)
    }

    /// Writes atomically (temp file + rename) so a crash never leaves half a
    /// project; refuses a project that would not load back.
    pub fn save(&self, path: &std::path::Path) -> anyhow::Result<()> {
        Self::write_file(path, &self.to_file_json()?)
    }

    /// Writes JSON from [`Project::to_file_json`] atomically.
    pub fn write_file(path: &std::path::Path, json: &str) -> anyhow::Result<()> {
        let tmp = path.with_extension("fw.json.tmp");
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    /// End of the last clip in seconds.
    pub fn duration(&self) -> f64 {
        self.tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .map(|c| c.end())
            .fold(0.0, f64::max)
    }

    pub fn frame_count(&self) -> u64 {
        (self.duration() * self.settings.fps).round() as u64
    }

    pub fn frame_time(&self, frame: u64) -> f64 {
        frame as f64 / self.settings.fps
    }

    pub fn track(&self, id: &str) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id == id)
    }

    pub fn track_mut(&mut self, id: &str) -> Option<&mut Track> {
        self.tracks.iter_mut().find(|t| t.id == id)
    }

    /// (track index, clip index) of a clip id.
    pub fn find_clip(&self, id: &str) -> Option<(usize, usize)> {
        for (ti, t) in self.tracks.iter().enumerate() {
            if let Some(ci) = t.clips.iter().position(|c| c.id == id) {
                return Some((ti, ci));
            }
        }
        None
    }

    pub fn clip(&self, id: &str) -> Option<&Clip> {
        self.find_clip(id).map(|(t, c)| &self.tracks[t].clips[c])
    }

    pub fn clip_mut(&mut self, id: &str) -> Option<&mut Clip> {
        let (t, c) = self.find_clip(id)?;
        Some(&mut self.tracks[t].clips[c])
    }

    /// A fresh id like `c12` that no clip uses yet.
    pub fn next_clip_id(&self) -> String {
        self.next_id(
            "c",
            self.tracks
                .iter()
                .flat_map(|t| t.clips.iter().map(|c| c.id.as_str())),
        )
    }

    pub fn next_track_id(&self, kind: TrackKind) -> String {
        let prefix = if kind == TrackKind::Video { "v" } else { "a" };
        self.next_id(prefix, self.tracks.iter().map(|t| t.id.as_str()))
    }

    fn next_id<'a>(&self, prefix: &str, ids: impl Iterator<Item = &'a str>) -> String {
        let max = ids
            .filter_map(|id| id.strip_prefix(prefix).and_then(|n| n.parse::<u64>().ok()))
            .max()
            .unwrap_or(0);
        format!("{prefix}{}", max + 1)
    }

    /// Gives every clip without an id one, and sorts clips on each track.
    pub fn normalize(&mut self) {
        let mut next = self
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .filter_map(|c| c.id.strip_prefix('c').and_then(|n| n.parse::<u64>().ok()))
            .max()
            .unwrap_or(0);
        for t in &mut self.tracks {
            for c in &mut t.clips {
                if c.id.is_empty() {
                    next += 1;
                    c.id = format!("c{next}");
                }
            }
            t.clips.sort_by(|a, b| a.start.total_cmp(&b.start));
        }
    }
}
