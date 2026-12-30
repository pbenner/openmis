//! Offline packaging tests use synthetic metadata, not real source approval.
use super::*;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
struct Fixture {
    root: PathBuf,
    plan: PathBuf,
    input: PathBuf,
    output: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "openmis package ü {}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let document = include_bytes!("../../fixtures/metadata/second-provider.bundle.json");
        let input = root.join("input.json");
        fs::write(&input, document).unwrap();
        let mut manifest: Value =
            serde_json::from_str(include_str!("../../dev/catalog/fixture-manifest.json")).unwrap();
        // Controlled input exercises the production-package boundary. This
        // private unit-test policy is never installed or shipped.
        manifest["fixture_only"] = json!(false);
        manifest["releases"][0]["bundle_path"] = json!("bundles/quality.json");
        fs::write(
            root.join("source-manifest.json"),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        let plan = root.join("plan.json");
        let value = json!({"format":"openmis.catalog-package/1","files":[
            {"source":{"kind":"workspace","path":"source-manifest.json"},"path":"manifest.json","sha256":format!("{:x}",Sha256::digest(fs::read(root.join("source-manifest.json")).unwrap()))},
            {"source":{"kind":"input","name":"bundle"},"path":"bundles/quality.json","sha256":format!("{:x}",Sha256::digest(document))}
        ],"catalogs":[{"directory":"","fixture_only":false}]});
        fs::write(&plan, serde_json::to_vec(&value).unwrap()).unwrap();
        let output = root.join("output ü");
        Self {
            root,
            plan,
            input,
            output,
        }
    }
    fn build(&self) -> Result<(), String> {
        build(
            &self.root,
            &self.plan,
            &[("bundle".into(), self.input.clone())],
            &self.output,
        )
    }
    fn manifest(&self, edit: impl FnOnce(&mut Value)) {
        let path = self.root.join("source-manifest.json");
        let mut value: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        edit(&mut value);
        fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
        let mut plan: Value = serde_json::from_slice(&fs::read(&self.plan).unwrap()).unwrap();
        plan["files"][0]["sha256"] =
            json!(format!("{:x}", Sha256::digest(fs::read(&path).unwrap())));
        fs::write(&self.plan, serde_json::to_vec(&plan).unwrap()).unwrap();
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).unwrap();
    }
}
#[test]
fn assembled_catalog_relocates_without_rewriting_pinned_content() {
    let f = Fixture::new();
    f.build().unwrap();
    let moved = f.root.join("relocated 另一 каталог");
    fs::rename(&f.output, &moved).unwrap();
    let loaded = load_distribution(&moved, CatalogMode::Production).unwrap();
    assert_eq!(
        loaded.releases()[0].document().as_bytes(),
        fs::read(&f.input).unwrap()
    );
    assert!(!loaded.releases()[0].release().native_active());
    assert_eq!(
        loaded.releases()[0]
            .bundle()
            .definitions
            .vocabulary_terms
            .len(),
        2
    );
    fs::write(moved.join("bundles/quality.json"), "{}").unwrap();
    assert!(load_distribution(&moved, CatalogMode::Production).is_err());
}
#[test]
fn packaging_rejects_bad_hash_provenance_authority_and_fixture_promotions() {
    for case in [
        "hash",
        "source",
        "authority",
        "fixture",
        "escape",
        "missing",
    ] {
        let f = Fixture::new();
        match case {
            "hash" => fs::write(&f.input, "{}").unwrap(),
            "source" => f.manifest(|m| m["releases"][0]["source_revision"] = json!("git:other")),
            "authority" => {
                f.manifest(|m| m["releases"][0]["authority_ids"] = json!(["unconfigured"]))
            }
            "fixture" => f.manifest(|m| m["fixture_only"] = json!(true)),
            "escape" => f.manifest(|m| m["releases"][0]["bundle_path"] = json!("../input.json")),
            "missing" => fs::remove_file(&f.input).unwrap(),
            _ => unreachable!(),
        }
        assert!(f.build().is_err(), "{case}");
        assert!(!f.output.exists(), "{case}");
    }
}
#[test]
fn existing_output_and_symlinked_inputs_are_not_followed_or_overwritten() {
    let f = Fixture::new();
    fs::create_dir(&f.output).unwrap();
    fs::write(f.output.join("keep"), "original").unwrap();
    assert!(f.build().is_err());
    assert_eq!(
        fs::read_to_string(f.output.join("keep")).unwrap(),
        "original"
    );
    let f = Fixture::new();
    let target = f.root.join("target.json");
    fs::rename(&f.input, &target).unwrap();
    std::os::unix::fs::symlink(&target, &f.input).unwrap();
    assert!(f.build().is_err());
    assert!(!f.output.exists());
}
#[test]
fn ambiguous_duplicate_and_unconsumed_inputs_fail_before_output() {
    let f = Fixture::new();
    let one = ("bundle".into(), f.input.clone());
    assert!(build(&f.root, &f.plan, &[one.clone(), one.clone()], &f.output).is_err());
    assert!(
        build(
            &f.root,
            &f.plan,
            &[one, ("extra".into(), f.input.clone())],
            &f.output
        )
        .is_err()
    );
    assert!(!f.output.exists());
}
