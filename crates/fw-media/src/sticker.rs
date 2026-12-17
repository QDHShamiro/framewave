//! Sticker library: every Lucide icon and 381 popular Noto Emoji are built
//! in, plus the names of all Unicode emoji. Other emoji are downloaded once
//! from the same pinned Noto Emoji commit. Icons take a colour and a stroke
//! width; emoji keep their own colours. Sources, versions and licences:
//! `crates/fw-media/assets/stickers/SOURCES.md`.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::OnceLock;

use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;

const LUCIDE: &str = include_str!("../assets/stickers/lucide.json");
const LUCIDE_ALIASES: &str = include_str!("../assets/stickers/lucide-aliases.json");
const NOTO: &str = include_str!("../assets/stickers/noto.json");
const EMOJI_NAMES: &str = include_str!("../assets/stickers/emoji-names.json");

/// Licence files of the built-in stickers: (file name, text).
pub const LICENSES: [(&str, &str); 3] = [
    (
        "LICENSE-lucide.txt",
        include_str!("../assets/stickers/LICENSE-lucide.txt"),
    ),
    (
        "LICENSE-noto.txt",
        include_str!("../assets/stickers/LICENSE-noto.txt"),
    ),
    (
        "LICENSE-unicode.txt",
        include_str!("../assets/stickers/LICENSE-unicode.txt"),
    ),
];

/// Lucide release of the built-in icons.
pub const LUCIDE_VERSION: &str = "1.94.0";

/// noto-emoji commit of the built-in and the downloaded emoji.
pub const NOTO_COMMIT: &str = "3f09871afd5de7289104b2feb6192f5c196af32a";

/// Icon colour when none is given.
pub const ICON_COLOR: &str = "#ffffff";

/// Biggest emoji download.
const MAX_DOWNLOAD: u64 = 1024 * 1024;

const USE: &str = "use a Lucide icon name (heart), an emoji (🔥), an emoji name (fire, red heart) or an .svg file; `framewave stickers --search WORD` lists names";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Lucide line icon: takes a colour and a stroke width.
    Icon,
    /// Noto Emoji: keeps its own colours.
    Emoji,
    /// An SVG file.
    File,
}

/// A sticker found by [`find`].
#[derive(Debug, Clone)]
pub struct Sticker {
    /// Icon name, emoji name or file name without `.svg`.
    pub name: String,
    pub kind: Kind,
    /// The emoji itself, for emoji.
    pub emoji: Option<String>,
    /// SVG text.
    pub svg: String,
}

/// One [`search`] result.
#[derive(Debug, Clone, Serialize)]
pub struct Hit {
    pub name: String,
    pub kind: Kind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    /// False for emoji that are downloaded on first use.
    pub built_in: bool,
}

struct Library {
    icons: BTreeMap<String, String>,
    /// Old Lucide names of renamed icons.
    aliases: BTreeMap<String, String>,
    /// Noto file code (`1f525`) to SVG.
    noto: BTreeMap<String, String>,
    /// (name, emoji) of every fully-qualified emoji, in Unicode order.
    emoji: Vec<(String, String)>,
    by_code: HashMap<String, usize>,
    by_name: HashMap<String, usize>,
}

fn lib() -> &'static Library {
    static LIB: OnceLock<Library> = OnceLock::new();
    LIB.get_or_init(|| {
        let emoji: Vec<(String, String)> =
            serde_json::from_str(EMOJI_NAMES).expect("emoji-names.json is valid");
        let by_code = emoji.iter().enumerate();
        let by_name = emoji.iter().enumerate();
        Library {
            icons: serde_json::from_str(LUCIDE).expect("lucide.json is valid"),
            aliases: serde_json::from_str(LUCIDE_ALIASES).expect("lucide-aliases.json is valid"),
            noto: serde_json::from_str(NOTO).expect("noto.json is valid"),
            by_code: by_code.map(|(i, (_, e))| (noto_code(e), i)).collect(),
            by_name: by_name.map(|(i, (n, _))| (words(n), i)).collect(),
            emoji,
        }
    })
}

/// Noto file code of an emoji: its code points without U+FE0F, joined by
/// `_` (`❤️` gives `2764`, `👨‍💻` gives `1f468_200d_1f4bb`).
pub fn noto_code(emoji: &str) -> String {
    let codes: Vec<String> = emoji
        .chars()
        .filter(|c| *c != '\u{fe0f}')
        .map(|c| format!("{:04x}", c as u32))
        .collect();
    codes.join("_")
}

/// Name in comparable form: lower case, `'` for `’`, and `-`, `_`, `:`,
/// `,` and runs of blanks as single spaces.
fn words(name: &str) -> String {
    let s = name.to_lowercase().replace('’', "'");
    let s = s.replace(['-', '_', ':', ','], " ");
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Finds a sticker: a Lucide icon name (`heart`), an emoji (`🔥`, with or
/// without U+FE0F), an emoji name (`fire`, `red heart`, `:fire:`) or an
/// `.svg` file. Icons win over emoji of the same name; `icon:` and `emoji:`
/// pick one. Emoji that are not built in are downloaded once into
/// `~/.framewave/stickers/noto/` (or `$FRAMEWAVE_HOME/stickers/noto/`).
pub fn find(what: &str) -> Result<Sticker> {
    lookup(what, true)
}

fn lookup(what: &str, download: bool) -> Result<Sticker> {
    let what = what.trim();
    if what.is_empty() {
        bail!("empty sticker name; {USE}");
    }
    if what.to_lowercase().ends_with(".svg") {
        return svg_file(Path::new(what));
    }
    if let Some(name) = strip_prefix(what, "icon:") {
        return icon(name).ok_or_else(|| unknown(name, Some(Kind::Icon)));
    }
    if let Some(name) = strip_prefix(what, "emoji:") {
        let i = by_char(name)
            .or_else(|| by_name(name))
            .ok_or_else(|| unknown(name, Some(Kind::Emoji)))?;
        return emoji(i, download);
    }
    if let Some(i) = by_char(what) {
        return emoji(i, download);
    }
    if let Some(s) = icon(what) {
        return Ok(s);
    }
    match by_name(what) {
        Some(i) => emoji(i, download),
        None => Err(unknown(what, None)),
    }
}

/// `s` without `prefix` (any case), trimmed.
fn strip_prefix<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| s[prefix.len()..].trim())
}

fn unknown(what: &str, kind: Option<Kind>) -> anyhow::Error {
    let close: Vec<String> = search(what, kind, 6).into_iter().map(|h| h.name).collect();
    let close = if close.is_empty() {
        String::new()
    } else {
        format!(" (close: {})", close.join(", "))
    };
    anyhow!("no sticker called '{what}'{close}; {USE}")
}

fn icon(name: &str) -> Option<Sticker> {
    let l = lib();
    let key = words(name).replace(' ', "-");
    let name = l.aliases.get(&key).unwrap_or(&key);
    l.icons.get(name).map(|svg| Sticker {
        name: name.clone(),
        kind: Kind::Icon,
        emoji: None,
        svg: svg.clone(),
    })
}

fn by_char(s: &str) -> Option<usize> {
    if s.is_ascii() {
        return None;
    }
    lib().by_code.get(&noto_code(s)).copied()
}

fn by_name(name: &str) -> Option<usize> {
    lib().by_name.get(&words(name)).copied()
}

fn emoji(i: usize, download: bool) -> Result<Sticker> {
    let (name, e) = &lib().emoji[i];
    let label = format!("{e} {name}");
    let code = noto_code(e);
    let svg = match lib().noto.get(&code) {
        Some(svg) => svg.clone(),
        None if is_flag(e) => {
            bail!("{label}: flags are not available as stickers (Noto Emoji has no SVG flags)")
        }
        None if download => download_noto(&code, &label)?,
        None => bail!("{label} is not built in and downloads are off"),
    };
    Ok(Sticker {
        name: name.clone(),
        kind: Kind::Emoji,
        emoji: Some(e.clone()),
        svg,
    })
}

/// Country and region flags (regional indicators and tag sequences).
fn is_flag(e: &str) -> bool {
    e.chars().any(|c| {
        ('\u{1f1e6}'..='\u{1f1ff}').contains(&c) || ('\u{e0020}'..='\u{e007f}').contains(&c)
    })
}

/// SVG of an emoji that is not built in, downloaded once from the pinned
/// Noto Emoji commit. A download that does not parse is deleted again.
fn download_noto(code: &str, label: &str) -> Result<String> {
    let home = crate::fetch::home()
        .context("no home folder to keep downloaded emoji in; set FRAMEWAVE_HOME")?;
    let file = home
        .join("stickers")
        .join("noto")
        .join(format!("emoji_u{code}.svg"));
    if !file.is_file() {
        let url = format!(
            "https://raw.githubusercontent.com/googlefonts/noto-emoji/{NOTO_COMMIT}/2D/svg/emoji_u{code}.svg"
        );
        crate::fetch::download(&url, &file, MAX_DOWNLOAD).with_context(|| {
            format!("{label} is not built in and its download failed; check the internet connection or pick a built-in emoji (`framewave stickers --kind emoji`)")
        })?;
    }
    let data = std::fs::read(&file).with_context(|| format!("cannot read {}", file.display()))?;
    if let Err(e) = crate::svg::parse(&data, &file.display().to_string()) {
        let _ = std::fs::remove_file(&file);
        return Err(e.context(format!(
            "the download of {label} was broken and is deleted; try again"
        )));
    }
    String::from_utf8(data).with_context(|| format!("{} is not UTF-8", file.display()))
}

fn svg_file(path: &Path) -> Result<Sticker> {
    crate::svg::load(path)?;
    let svg = std::fs::read_to_string(path)
        .with_context(|| format!("{} is not UTF-8 text; save it as UTF-8", path.display()))?;
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("sticker");
    Ok(Sticker {
        name: name.to_string(),
        kind: Kind::File,
        emoji: None,
        svg,
    })
}

impl Sticker {
    /// `🔥 fire` for emoji, else the name.
    pub fn label(&self) -> String {
        match &self.emoji {
            Some(e) => format!("{e} {}", self.name),
            None => self.name.clone(),
        }
    }

    /// The SVG with `color` and `stroke` applied, plus notes on what they
    /// did not change. Icons are white unless `color` is given; `stroke` is
    /// in icon units (Lucide draws with 2). Emoji keep their own colours.
    /// SVG files take the colour where they use `currentColor`.
    pub fn styled(
        &self,
        color: Option<&str>,
        stroke: Option<f64>,
    ) -> Result<(String, Vec<String>)> {
        let hex = color.map(hex_color).transpose()?;
        if let Some(w) = stroke.filter(|w| !(0.25..=8.0).contains(w)) {
            bail!("stroke {w} is not allowed; use 0.25 to 8 (icon units, Lucide draws with 2)");
        }
        let label = self.label();
        let mut notes = Vec::new();
        let svg = match self.kind {
            Kind::Icon => {
                let svg = self
                    .svg
                    .replace("currentColor", hex.as_deref().unwrap_or(ICON_COLOR));
                match stroke {
                    Some(w) => with_stroke(&svg, w),
                    None => svg,
                }
            }
            Kind::Emoji => {
                if color.is_some() {
                    notes.push(format!(
                        "{label} keeps its own colours; --color tints icons"
                    ));
                }
                if stroke.is_some() {
                    notes.push(format!("{label} has no outline; --stroke is for icons"));
                }
                self.svg.clone()
            }
            Kind::File => {
                if stroke.is_some() {
                    notes.push(format!(
                        "--stroke is for icons; {label}.svg is drawn as it is"
                    ));
                }
                match hex {
                    Some(h) if self.svg.contains("currentColor") => {
                        self.svg.replace("currentColor", &h)
                    }
                    Some(_) => {
                        notes.push(format!(
                            "{label}.svg does not use currentColor, so --color changed nothing"
                        ));
                        self.svg.clone()
                    }
                    None => self.svg.clone(),
                }
            }
        };
        Ok((svg, notes))
    }
}

/// `#rrggbb` from `#rgb`, `#rrggbb` or an opaque `#rrggbbaa`.
fn hex_color(c: &str) -> Result<String> {
    let byte = |v: f32| (v * 255.0).round() as u8;
    match fw_core::parse_color(c.trim()) {
        Some([r, g, b, a]) if a >= 0.999 => {
            Ok(format!("#{:02x}{:02x}{:02x}", byte(r), byte(g), byte(b)))
        }
        Some(_) => bail!(
            "color {c} is see-through; stickers take #RRGGBB (fade them with the clip's opacity)"
        ),
        None => bail!("color '{c}' is not allowed; use #RRGGBB like #ffd400 (or #RGB)"),
    }
}

/// Lucide icon with stroke width `w`. Strokes wider than Lucide's 2 get room
/// around the 24-unit grid, so they are not cut off at the edge.
fn with_stroke(svg: &str, w: f64) -> String {
    let svg = svg.replacen(r#"stroke-width="2""#, &format!(r#"stroke-width="{w}""#), 1);
    let pad = (w - 2.0) / 2.0;
    if pad <= 0.0 {
        return svg;
    }
    let side = 24.0 + 2.0 * pad;
    svg.replacen(
        r#"width="24" height="24" viewBox="0 0 24 24""#,
        &format!(r#"width="{side}" height="{side}" viewBox="-{pad} -{pad} {side} {side}""#),
        1,
    )
}

/// Icon and emoji names that contain `word`, best first: the exact name,
/// names starting with it, names with a word starting with it, then any
/// part. Old Lucide names find the icon's new name. `kind` keeps only icons
/// or only emoji. An empty `word` lists everything in order. Flags are left
/// out, since they cannot be stickers.
pub fn search(word: &str, kind: Option<Kind>, limit: usize) -> Vec<Hit> {
    let l = lib();
    let q = words(word);
    let mut found: Vec<(u8, Hit)> = Vec::new();
    if kind != Some(Kind::Emoji) {
        let mut best: BTreeMap<&String, u8> = BTreeMap::new();
        let names = l.icons.keys().map(|n| (n, n)).chain(l.aliases.iter());
        for (name, icon) in names {
            if let Some(r) = rank(&words(name), &q) {
                let b = best.entry(icon).or_insert(r);
                *b = (*b).min(r);
            }
        }
        found.extend(best.into_iter().map(|(name, r)| {
            let hit = Hit {
                name: name.clone(),
                kind: Kind::Icon,
                emoji: None,
                built_in: true,
            };
            (r, hit)
        }));
    }
    if kind != Some(Kind::Icon) {
        for (name, e) in l.emoji.iter().filter(|(_, e)| !is_flag(e)) {
            if let Some(r) = rank(&words(name), &q) {
                let hit = Hit {
                    name: name.clone(),
                    kind: Kind::Emoji,
                    emoji: Some(e.clone()),
                    built_in: l.noto.contains_key(&noto_code(e)),
                };
                found.push((r, hit));
            }
        }
    }
    found.sort_by_key(|(r, h)| (*r, if q.is_empty() { 0 } else { h.name.len() }));
    found.into_iter().take(limit).map(|(_, h)| h).collect()
}

/// 0 for the same name, 1 when it starts with `q`, 2 when a word in it
/// does, 3 when it just contains `q`.
fn rank(name: &str, q: &str) -> Option<u8> {
    if name == q || q.is_empty() {
        Some(0)
    } else if name.starts_with(q) {
        Some(1)
    } else if name.contains(&format!(" {q}")) {
        Some(2)
    } else if name.contains(q) {
        Some(3)
    } else {
        None
    }
}

/// Number of icons, of emoji that can be stickers (all but flags) and of
/// built-in emoji.
pub fn counts() -> (usize, usize, usize) {
    let l = lib();
    let emoji = l.emoji.iter().filter(|(_, e)| !is_flag(e)).count();
    (l.icons.len(), emoji, l.noto.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get(what: &str) -> Sticker {
        lookup(what, false).unwrap_or_else(|e| panic!("{what}: {e:#}"))
    }

    fn err(what: &str) -> String {
        format!("{:#}", lookup(what, false).unwrap_err())
    }

    #[test]
    fn bundle_parses_and_fits_the_budget() {
        let l = lib();
        assert!(l.icons.len() > 2000 && l.emoji.len() > 3900 && l.noto.len() > 300);
        for (name, svg) in &l.icons {
            assert!(
                svg.contains(r#"width="24" height="24" viewBox="0 0 24 24""#),
                "{name}"
            );
            assert!(
                svg.contains(r#"stroke="currentColor" stroke-width="2""#),
                "{name}"
            );
            crate::svg::parse(svg.as_bytes(), name).unwrap();
        }
        for (old, name) in &l.aliases {
            assert!(l.icons.contains_key(name), "alias {old} -> {name}");
        }
        for (code, svg) in &l.noto {
            assert!(l.by_code.contains_key(code), "{code} has no emoji name");
            crate::svg::parse(svg.as_bytes(), code).unwrap();
        }
        assert_eq!(l.by_name.len(), l.emoji.len(), "emoji names clash");
        for (file, text) in LICENSES {
            assert!(text.len() > 500, "{file}");
        }
        assert!(LICENSES[0].1.contains("ISC") && LICENSES[0].1.contains("MIT"));
        assert!(LICENSES[1].1.contains("Apache License"));
        assert!(LICENSES[2].1.contains("UNICODE LICENSE V3"));
        let data = [LUCIDE, LUCIDE_ALIASES, NOTO, EMOJI_NAMES];
        let size: usize = data
            .iter()
            .chain(LICENSES.iter().map(|(_, t)| t))
            .map(|t| t.len())
            .sum();
        assert!(size <= 4 * 1024 * 1024, "{size} bytes");
    }

    #[test]
    fn finds_icons_emoji_and_names() {
        let s = get("heart");
        assert_eq!((s.kind, s.name.as_str()), (Kind::Icon, "heart"));
        assert_eq!(get(" Arrow Right ").name, "arrow-right");
        assert_eq!(get("alert-circle").name, "circle-exclamation-point");
        let fire = get("fire");
        assert_eq!(
            (fire.kind, fire.emoji.as_deref()),
            (Kind::Emoji, Some("🔥"))
        );
        assert_eq!(get(":fire:").name, "fire");
        assert_eq!(get("🔥").name, "fire");
        for heart in [
            "❤",
            "❤\u{fe0f}",
            "red heart",
            "Red_Heart",
            "emoji:red heart",
        ] {
            let s = get(heart);
            let found = (s.name.as_str(), s.emoji.as_deref());
            assert_eq!(found, ("red heart", Some("❤\u{fe0f}")), "{heart}");
        }
        assert_eq!(get("👨‍💻").name, "man technologist");
        assert_eq!(get("t rex").emoji.as_deref(), Some("🦖"));
        assert_eq!(get("sparkles").kind, Kind::Icon);
        let sparkles = get("EMOJI: sparkles");
        assert_eq!(
            (sparkles.kind, sparkles.emoji.as_deref()),
            (Kind::Emoji, Some("✨"))
        );
        assert_eq!(get("icon:Heart").name, "heart");
    }

    #[test]
    fn unknown_names_and_missing_emoji_say_what_to_do() {
        let e = err("hearty-nonsense");
        assert!(e.contains("no sticker called 'hearty-nonsense'"), "{e}");
        assert!(e.contains("framewave stickers --search"), "{e}");
        let e = err("hearts");
        assert!(e.contains("(close: two hearts"), "{e}");
        let e = err("icon:fire");
        assert!(e.contains("no sticker called 'fire'"), "{e}");
        // Tests never download: these two are not built in.
        let e = err("🦩");
        assert!(e.contains("🦩 flamingo is not built in"), "{e}");
        let e = err("emoji:star");
        assert!(e.contains("⭐ star is not built in"), "{e}");
        let e = err("🇩🇪");
        assert!(e.contains("flag: Germany: flags are not available"), "{e}");
        let e = err(" ");
        assert!(e.contains("empty sticker name"), "{e}");
    }

    #[test]
    fn icons_take_colour_and_stroke_but_emoji_keep_theirs() {
        let heart = get("heart");
        let (svg, notes) = heart.styled(None, None).unwrap();
        assert!(svg.contains(r##"stroke="#ffffff""##) && notes.is_empty());
        let (svg, _) = heart.styled(Some("#F00"), Some(3.0)).unwrap();
        assert!(
            svg.contains(r##"stroke="#ff0000" stroke-width="3""##),
            "{svg}"
        );
        assert!(svg.contains(r#"viewBox="-0.5 -0.5 25 25""#), "{svg}");
        let tree = crate::svg::parse(svg.as_bytes(), "heart").unwrap();
        let px = crate::svg::rasterize(&tree, 50, 50).unwrap();
        let red = px
            .chunks(4)
            .filter(|p| p[0] > 200 && p[1] < 40 && p[3] > 200);
        assert!(red.count() > 50, "a thick red outline is drawn");
        let thin = heart.styled(None, Some(1.0)).unwrap().0;
        assert!(thin.contains(r#"stroke-width="1" "#) && thin.contains(r#"viewBox="0 0 24 24""#));

        let fire = get("fire");
        let (svg, notes) = fire.styled(Some("#00ff00"), Some(3.0)).unwrap();
        assert_eq!(svg, fire.svg);
        assert!(
            notes[0].contains("🔥 fire keeps its own colours"),
            "{notes:?}"
        );
        assert!(notes[1].contains("--stroke is for icons"), "{notes:?}");

        let e = heart.styled(Some("red"), None).unwrap_err().to_string();
        assert!(
            e.contains("'red' is not allowed") && e.contains("#RRGGBB"),
            "{e}"
        );
        let e = heart
            .styled(Some("#ff000080"), None)
            .unwrap_err()
            .to_string();
        assert!(e.contains("see-through"), "{e}");
        let e = heart.styled(None, Some(0.0)).unwrap_err().to_string();
        assert!(e.contains("stroke 0 is not allowed; use 0.25 to 8"), "{e}");
    }

    #[test]
    fn svg_files_take_colour_where_they_use_current_color() {
        let dir = tempfile::tempdir().unwrap();
        let tinted = dir.path().join("Logo.svg");
        let rect = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 4 4"><rect width="4" height="4" fill="currentColor"/></svg>"#;
        std::fs::write(&tinted, rect).unwrap();
        let s = get(&tinted.display().to_string());
        assert_eq!((s.kind, s.name.as_str()), (Kind::File, "Logo"));
        let (svg, notes) = s.styled(Some("#123456"), None).unwrap();
        assert!(svg.contains(r##"fill="#123456""##) && notes.is_empty());
        let plain = dir.path().join("plain.SVG");
        std::fs::write(&plain, rect.replace(r#" fill="currentColor""#, "")).unwrap();
        let s = get(&plain.display().to_string());
        let (_, notes) = s.styled(Some("#123456"), Some(2.0)).unwrap();
        assert_eq!(notes.len(), 2, "{notes:?}");
        let e = err(&dir.path().join("missing.svg").display().to_string());
        assert!(e.contains("media file not found"), "{e}");
    }

    #[test]
    fn search_puts_exact_names_first_and_marks_kinds() {
        let hits = search("heart", None, 12);
        assert_eq!((hits[0].name.as_str(), hits[0].kind), ("heart", Kind::Icon));
        assert!(hits.iter().any(|h| h.kind == Kind::Emoji));
        let fire = search("Fire", Some(Kind::Emoji), 5);
        assert_eq!((fire[0].name.as_str(), fire[0].built_in), ("fire", true));
        assert!(fire.iter().all(|h| h.kind == Kind::Emoji));
        let icons = search("arrow", Some(Kind::Icon), 40);
        assert_eq!(icons.len(), 40);
        assert!(icons.iter().all(|h| h.kind == Kind::Icon && h.built_in));
        assert!(!search("flamingo", None, 1)[0].built_in);
        let renamed = search("alert-circle", Some(Kind::Icon), 1);
        assert_eq!(renamed[0].name, "circle-exclamation-point");
        let all = search("", None, 3000);
        assert_eq!((all[0].kind, all[2999].kind), (Kind::Icon, Kind::Emoji));
        assert!(search("zzzzqqq", None, 5).is_empty());
        assert_eq!(counts().0 + counts().1, search("", None, usize::MAX).len());
    }

    #[test]
    fn search_lists_only_emoji_that_can_be_stickers() {
        assert!(search("germany", None, 5).is_empty());
        let emoji = search("", Some(Kind::Emoji), usize::MAX);
        assert_eq!(emoji.len(), counts().1);
        assert!(emoji.len() > 3600, "{}", emoji.len());
        for h in &emoji {
            let e = h.emoji.as_deref().unwrap();
            assert!(!is_flag(e), "{e} {}", h.name);
        }
        // Flag-shaped emoji that are not country flags stay.
        let flags: Vec<String> = search("flag", Some(Kind::Emoji), 20)
            .into_iter()
            .map(|h| h.name)
            .collect();
        assert!(flags.contains(&"chequered flag".to_string()), "{flags:?}");
        assert!(flags.contains(&"rainbow flag".to_string()), "{flags:?}");
    }
}
