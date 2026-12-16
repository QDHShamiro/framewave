//! `cargo run --release --example export -- project.fw.json out.mp4`
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let path = std::path::Path::new(&a[1]);
    let p = fw_core::Project::load(path)?;
    let base = path.parent().unwrap_or(std::path::Path::new("."));
    let rep = fw_render::export(
        &p,
        base,
        std::path::Path::new(&a[2]),
        &Default::default(),
        &mut |_, _| true,
    )?;
    println!("{}", serde_json::to_string_pretty(&rep)?);
    Ok(())
}
