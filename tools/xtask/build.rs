//! Bind fixture observations to the adapter sources compiled into this tool.
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::Path};

fn files(root: &Path, directory: &Path, output: &mut BTreeMap<String, String>) {
    for entry in fs::read_dir(directory).expect("Adapter sources must be available") {
        let path = entry.expect("Adapter source entry").path();
        if path.is_dir() {
            files(root, &path, output);
        } else {
            println!("cargo:rerun-if-changed={}", path.display());
            output.insert(
                path.strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
                format!(
                    "{:x}",
                    Sha256::digest(fs::read(path).expect("Adapter source"))
                ),
            );
        }
    }
}
fn main() {
    let workspace = Path::new("../..");
    let root = workspace.join("crates/compatibility/src");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut inventory = BTreeMap::new();
    files(&root, &root, &mut inventory);
    for (name, relative) in [
        ("workspace-manifest", "Cargo.toml"),
        ("dependency-lock", "Cargo.lock"),
    ] {
        let path = workspace.join(relative);
        println!("cargo:rerun-if-changed={}", path.display());
        inventory.insert(
            name.into(),
            format!("{:x}", Sha256::digest(fs::read(path).expect("Build input"))),
        );
    }
    let encoded = serde_json::to_vec(&inventory).expect("Adapter inventory encoding");
    println!(
        "cargo:rustc-env=OPENMIS_ADAPTER_REVISION={:x}",
        Sha256::digest(encoded)
    );
}
