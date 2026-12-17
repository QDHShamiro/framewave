//! The models Framewave can download, and a store that checks every file
//! against its pinned size and SHA-256 before anything loads it.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use anyhow::{Context, Result, bail};
use serde::Serialize;
use sha2::{Digest, Sha256};

/// One downloadable model: where it comes from, its checksum and licence.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct ModelSpec {
    /// Short name, as in `framewave setup <id>`.
    pub id: &'static str,
    /// File name inside the models folder.
    pub file: &'static str,
    /// Download address (https).
    pub url: &'static str,
    /// SHA-256 of the file, lower-case hex.
    pub sha256: &'static str,
    /// Exact file size.
    pub bytes: u64,
    /// SPDX licence of the weights.
    pub licence: &'static str,
    /// Who made the model.
    pub source: &'static str,
    /// What a user should know about its training data.
    pub notice: &'static str,
}

/// Every model Framewave knows. Only permissive licences belong here (a test
/// checks it).
pub const MODELS: &[ModelSpec] = &[ModelSpec {
    id: "face",
    file: "face_detection_yunet_2026may.onnx",
    url: "https://media.githubusercontent.com/media/opencv/opencv_zoo/main/models/face_detection_yunet/face_detection_yunet_2026may.onnx",
    sha256: "ebafce4e3c118d6554634be5c27ab333b4c047a9a8c3faf1d7cf93101c22f0f0",
    bytes: 229_738,
    licence: "MIT",
    source: "OpenCV Zoo, YuNet (c) 2020 Shiqi Yu",
    notice: "trained on WIDER FACE (dataset licence CC BY-NC-ND 4.0); the weights are published under MIT",
}];

/// The spec for `id`.
pub fn spec(id: &str) -> Result<&'static ModelSpec> {
    MODELS.iter().find(|m| m.id == id).with_context(|| {
        let ids: Vec<_> = MODELS.iter().map(|m| m.id).collect();
        format!("unknown model {id:?}: valid ids are {}", ids.join(", "))
    })
}

/// The models folder: `<FRAMEWAVE_HOME or ~/.framewave>/models`.
pub fn dir() -> Result<PathBuf> {
    fw_media::fetch::home()
        .map(|h| h.join("models"))
        .context("no home folder for models: set FRAMEWAVE_HOME to a folder Framewave may write to")
}

/// Path of a verified, installed model (see [`load`]).
pub fn path(id: &str) -> Result<PathBuf> {
    load(id)?;
    Ok(dir()?.join(spec(id)?.file))
}

/// True when the model file is present (it is verified on first [`load`]).
pub fn is_present(id: &str) -> bool {
    spec(id).is_ok_and(|s| dir().is_ok_and(|d| d.join(s.file).is_file()))
}

/// The bytes of an installed model. The file is read and checked once per
/// process; later calls get those same verified bytes, so a file swapped on
/// disk afterwards is never loaded.
pub fn load(id: &str) -> Result<Arc<[u8]>> {
    static VERIFIED: OnceLock<Mutex<HashMap<PathBuf, Arc<[u8]>>>> = OnceLock::new();
    let spec = spec(id)?;
    let file = dir()?.join(spec.file);
    let mut cache = VERIFIED
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(bytes) = cache.get(&file) {
        return Ok(bytes.clone());
    }
    let bytes: Arc<[u8]> = read_checked(spec, &file)?.into();
    cache.insert(file, bytes.clone());
    Ok(bytes)
}

/// What [`install`] did.
#[derive(Debug, Serialize)]
pub struct Installed {
    pub file: PathBuf,
    pub bytes: u64,
    pub sha256: &'static str,
    pub licence: &'static str,
    pub notice: &'static str,
    /// False when a valid copy was already there.
    pub downloaded: bool,
}

/// Downloads a model unless a valid copy is there (`force` downloads again),
/// checks its size and SHA-256 (a bad file is deleted) and writes a licence
/// note next to it.
pub fn install(id: &str, force: bool) -> Result<Installed> {
    let spec = spec(id)?;
    let file = dir()?.join(spec.file);
    let valid = std::fs::read(&file).is_ok_and(|b| check(spec, &b).is_ok());
    let downloaded = force || !valid;
    if downloaded {
        fw_media::fetch::download(spec.url, &file, spec.bytes + (1 << 20))?;
        let bytes = std::fs::read(&file)
            .with_context(|| format!("cannot read the download {}", file.display()))?;
        if let Err(e) = check(spec, &bytes) {
            let _ = std::fs::remove_file(&file);
            bail!("download of {} rejected and deleted: {e:#}", spec.url);
        }
    }
    let mut note = file.as_os_str().to_owned();
    note.push(".LICENSE.txt");
    std::fs::write(&note, licence_note(spec))
        .with_context(|| format!("cannot write {}", Path::new(&note).display()))?;
    Ok(Installed {
        file,
        bytes: spec.bytes,
        sha256: spec.sha256,
        licence: spec.licence,
        notice: spec.notice,
        downloaded,
    })
}

/// Lower-case hex SHA-256 of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hex = String::with_capacity(64);
    for b in Sha256::digest(bytes) {
        let _ = write!(hex, "{b:02x}");
    }
    hex
}

/// Reads `file` and checks it against `spec`.
fn read_checked(spec: &ModelSpec, file: &Path) -> Result<Vec<u8>> {
    let bytes = match std::fs::read(file) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => bail!(
            "{} model not installed: run `framewave setup {}` (downloads {} KB, {})",
            spec.id,
            spec.id,
            (spec.bytes + 500) / 1000,
            spec.licence
        ),
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", file.display())),
    };
    check(spec, &bytes).with_context(|| {
        format!(
            "{} model at {} is damaged or replaced: run `framewave setup {} --force`",
            spec.id,
            file.display(),
            spec.id
        )
    })?;
    Ok(bytes)
}

/// Size first (cheap), then SHA-256.
fn check(spec: &ModelSpec, bytes: &[u8]) -> Result<()> {
    if bytes.len() as u64 != spec.bytes {
        bail!("size: expected {} bytes, got {}", spec.bytes, bytes.len());
    }
    let got = sha256_hex(bytes);
    if got != spec.sha256 {
        bail!("SHA-256: expected {}, got {got}", spec.sha256);
    }
    Ok(())
}

fn licence_note(spec: &ModelSpec) -> String {
    format!(
        "{file}\n\nLicence: {licence}\nSource: {source}\nURL: {url}\nSHA-256: {sha}\nNotice: {notice}\n",
        file = spec.file,
        licence = spec.licence,
        source = spec.source,
        url = spec.url,
        sha = spec.sha256,
        notice = spec.notice,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_only_holds_permissive_models() {
        const LICENCES: &[&str] = &["MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC"];
        const DENIED: &[&str] = &[
            "ultraface",
            "insightface",
            "scrfd",
            "retinaface",
            "arcface",
            "u2net",
            "rembg",
            "modnet",
        ];
        assert!(!MODELS.is_empty());
        for m in MODELS {
            assert!(
                LICENCES.contains(&m.licence),
                "{}: licence {}",
                m.id,
                m.licence
            );
            assert!(
                m.sha256.len() == 64
                    && m.sha256
                        .bytes()
                        .all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')),
                "{}: sha256 must be 64 lower-case hex digits",
                m.id
            );
            assert!(m.url.starts_with("https://"), "{}: url must be https", m.id);
            assert!(m.bytes > 0, "{}: bytes", m.id);
            for field in [m.id, m.file, m.url] {
                let field = field.to_ascii_lowercase();
                for word in DENIED {
                    assert!(!field.contains(word), "{}: {field} names {word}", m.id);
                }
            }
            assert_eq!(
                MODELS.iter().filter(|o| o.id == m.id).count(),
                1,
                "{}",
                m.id
            );
        }
    }

    #[test]
    fn checksum_and_errors_name_the_fix() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let face = spec("face").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(face.file);
        let missing = read_checked(face, &file).unwrap_err().to_string();
        assert!(
            missing.contains("run `framewave setup face` (downloads 230 KB, MIT)"),
            "{missing}"
        );

        std::fs::write(&file, b"not a model").unwrap();
        let bad = format!("{:#}", read_checked(face, &file).unwrap_err());
        assert!(
            bad.contains("setup face --force") && bad.contains("expected 229738"),
            "{bad}"
        );

        let wrong = vec![0u8; face.bytes as usize];
        let e = check(face, &wrong).unwrap_err().to_string();
        assert!(e.contains(face.sha256) && e.contains("got "), "{e}");
        assert!(
            spec("nope")
                .unwrap_err()
                .to_string()
                .contains("valid ids are face")
        );
    }
}
