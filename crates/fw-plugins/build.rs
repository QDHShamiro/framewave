// Embeds the bundled plugins from <repo>/plugins so the binary works on its
// own. Folders on disk still override them at runtime.
use std::fmt::Write;
use std::path::Path;

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut code = String::from("pub static BUILTIN: &[(&str, &str, &str)] = &[\n");
    let mut dirs: Vec<_> = std::fs::read_dir(&root)
        .map(|r| {
            r.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.join("plugin.toml").exists())
                .collect()
        })
        .unwrap_or_default();
    dirs.sort();
    for d in dirs {
        let toml_path = d.join("plugin.toml");
        let toml = std::fs::read_to_string(&toml_path).unwrap();
        let shader_name = toml
            .lines()
            .find_map(|l| {
                l.trim()
                    .strip_prefix("shader")
                    .and_then(|r| r.split('"').nth(1))
                    .map(String::from)
            })
            .unwrap_or_else(|| "shader.wgsl".into());
        let shader_path = d.join(&shader_name);
        let shader = std::fs::read_to_string(&shader_path).unwrap_or_default();
        println!("cargo:rerun-if-changed={}", toml_path.display());
        println!("cargo:rerun-if-changed={}", shader_path.display());
        let name = d.file_name().unwrap().to_string_lossy().to_string();
        writeln!(code, "    ({name:?}, {toml:?}, {shader:?}),").unwrap();
    }
    code.push_str("];\n");
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("builtin.rs");
    std::fs::write(out, code).unwrap();
}
