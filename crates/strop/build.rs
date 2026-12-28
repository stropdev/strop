//! Auto-discover conformance scenarios from `tests/conformance/scenarios/*.strop`
//! (#1142) so adding a scenario never edits hand-maintained macro lists across
//! parallel branches.
use std::env;
use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn Error>> {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?);
    let scenarios_dir = manifest_dir.join("tests/conformance/scenarios");
    println!("cargo:rerun-if-changed={}", scenarios_dir.display());

    let mut names = Vec::new();
    for entry in fs::read_dir(&scenarios_dir)? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "strop") {
            if let Some(stem) = path.file_stem() {
                names.push(stem.to_string_lossy().replace('-', "_"));
            }
        }
    }
    names.sort();

    let mut generated = String::from("scenarios! {\n");
    for name in &names {
        writeln!(generated, "    {name},")?;
    }
    generated.push_str("}\n");

    let out_dir = PathBuf::from(env::var("OUT_DIR")?);
    fs::write(out_dir.join("conformance_scenarios.rs"), generated)?;
    Ok(())
}
