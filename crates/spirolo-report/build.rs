//! Lists the rules with a page under `docs/rules/`, so `explain` links only pages that exist.

use std::{env, error::Error, fs, path::Path};

// A build script runs at compile time, never in a Spirolo run: it lists `docs/rules/` and
// writes the list into `OUT_DIR`, which `clippy.toml` forbids the crate itself.
#[allow(clippy::disallowed_methods)]
fn main() -> Result<(), Box<dyn Error>> {
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/rules");
    println!("cargo:rerun-if-changed={}", docs.display());
    let mut rules: Vec<String> = fs::read_dir(&docs).map_or_default(|entries| {
        entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let rule = name.strip_suffix(".md")?;
                (!rule.starts_with('_')).then(|| rule.to_owned())
            })
            .collect()
    });
    rules.sort();
    let out = Path::new(&env::var("OUT_DIR")?).join("rule_docs.rs");
    fs::write(out, format!("&{rules:?}"))?;
    Ok(())
}
