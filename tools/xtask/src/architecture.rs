//! Structural boundary checks plus an explicit review ledger for deployment constants.

use quote::ToTokens;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};
use syn::visit::{self, Visit};

fn allowed(owner: &str, dependency: &str) -> bool {
    let internal = match owner {
        "openmis-domain" | "openmis-contracts" => &[][..],
        "openmis-compatibility" => &["openmis-domain"][..],
        "openmis-coordination" => &["openmis-domain", "openmis-compatibility"][..],
        "openmis-server" => &[
            "openmis-domain",
            "openmis-contracts",
            "openmis-compatibility",
            "openmis-coordination",
        ][..],
        "openmis-client" | "openmis-ui" => &["openmis-contracts"][..],
        "openmis-desktop" => &["openmis-ui", "openmis-client", "openmis-contracts"][..],
        "xtask" => return true,
        _ => return false,
    };
    if dependency.starts_with("openmis-") {
        return internal.contains(&dependency);
    }
    match owner {
        "openmis-domain" => ["serde", "serde_json", "thiserror"].contains(&dependency),
        "openmis-contracts" => ["serde", "serde_json", "jsonschema"].contains(&dependency),
        "openmis-client" | "openmis-ui" | "openmis-desktop" => {
            !["sqlx", "postgres", "tokio-postgres", "diesel"].contains(&dependency)
        }
        "openmis-compatibility" | "openmis-coordination" => {
            !["leptos", "tauri", "axum", "reqwest"].contains(&dependency)
        }
        "openmis-server" => !["leptos", "tauri"].contains(&dependency),
        _ => false,
    }
}

fn dependency_tables<'a>(
    value: &'a toml::Value,
    found: &mut Vec<&'a toml::map::Map<String, toml::Value>>,
) {
    if let Some(table) = value.as_table() {
        for (key, child) in table {
            if ["dependencies", "dev-dependencies", "build-dependencies"].contains(&key.as_str()) {
                if let Some(dependencies) = child.as_table() {
                    found.push(dependencies);
                }
            } else {
                dependency_tables(child, found);
            }
        }
    }
}

struct BoundaryVisitor<'a> {
    owner: &'a str,
    failures: Vec<String>,
}
impl BoundaryVisitor<'_> {
    fn check(&mut self, tokens: String) {
        if !["openmis-domain", "openmis-contracts"].contains(&self.owner) {
            return;
        }
        let compact: String = tokens.chars().filter(|c| !c.is_whitespace()).collect();
        let forbidden = [
            "std::env",
            "std::fs",
            "std::net",
            "std::process",
            "tokio::fs",
            "tokio::net",
        ];
        let grouped = compact.starts_with("usestd::{")
            && ["env", "fs", "net", "process"].iter().any(|name| {
                compact
                    .split(['{', ',', ':', '}'])
                    .any(|s| s == *name || s.starts_with(&format!("{name}as")))
            });
        if forbidden.iter().any(|s| compact.contains(s)) || grouped {
            self.failures.push(format!(
                "{} has forbidden environment/filesystem/transport access",
                self.owner
            ));
        }
    }
}
impl<'ast> Visit<'ast> for BoundaryVisitor<'_> {
    fn visit_path(&mut self, node: &'ast syn::Path) {
        self.check(node.to_token_stream().to_string());
        visit::visit_path(self, node);
    }
    fn visit_item_use(&mut self, node: &'ast syn::ItemUse) {
        self.check(node.to_token_stream().to_string());
        visit::visit_item_use(self, node);
    }
    fn visit_macro(&mut self, node: &'ast syn::Macro) {
        if self.owner == "openmis-domain"
            && [
                "env",
                "option_env",
                "include",
                "include_str",
                "include_bytes",
            ]
            .iter()
            .any(|n| node.path.is_ident(n))
        {
            self.failures
                .push("openmis-domain contains hidden build/environment input".into());
        }
        visit::visit_macro(self, node);
    }
}

fn files(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut result = Vec::new();
    if !root.exists() {
        return Ok(result);
    }
    for entry in fs::read_dir(root).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if entry.file_type().map_err(|e| e.to_string())?.is_symlink() {
            continue;
        }
        if path.is_dir() {
            // Tauri writes dependency-owned schemas here during its build. The
            // authored config and capabilities remain part of the source scan.
            if path.ends_with("crates/desktop/gen") {
                continue;
            }
            if !["local", "__pycache__", ".venv", "target"]
                .contains(&entry.file_name().to_string_lossy().as_ref())
            {
                result.extend(files(&path)?);
            }
        } else {
            result.push(path);
        }
    }
    result.sort();
    Ok(result)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConstantReview {
    path: String,
    literal: String,
    rationale: String,
}

fn scan_constants(root: &Path) -> Result<(), String> {
    let policy = root.join("docs/constant-reviews.json");
    let reviews: Vec<ConstantReview> = if policy.exists() {
        serde_json::from_slice(&fs::read(policy).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?
    } else {
        Vec::new()
    };
    let mut allowed = BTreeMap::new();
    for review in reviews {
        if review.rationale.trim().is_empty()
            || review.literal.is_empty()
            || review.path.contains('*')
        {
            return Err("Constant reviews require an exact file/literal and rationale".into());
        }
        allowed.insert((review.path, review.literal), review.rationale);
    }
    let mut findings = Vec::new();
    let mut seen = BTreeSet::new();
    for directory in ["crates", "python", "tools", "dev"] {
        for path in files(&root.join(directory))? {
            if !path.extension().is_some_and(|e| {
                ["rs", "py", "sh", "toml", "yml", "json"]
                    .iter()
                    .any(|v| e == *v)
            }) {
                continue;
            }
            let relative = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            let source = fs::read_to_string(&path).map_err(|e| e.to_string())?;
            for line in source.lines() {
                // Review literal deployment roots/endpoints; test fixtures live outside these roots.
                // Quoted tokens include Python/Rust/TOML strings; this is a review aid, not a proof.
                for literal in line.split(['\'', '"']) {
                    if [
                        "/home/", "/Users/", "/opt/", "/srv/", "/var/", "/tmp/", "http://",
                        "https://",
                    ]
                    .iter()
                    .any(|p| literal.starts_with(p))
                    {
                        let key = (relative.clone(), literal.to_owned());
                        if allowed.contains_key(&key) {
                            seen.insert(key);
                        } else {
                            findings.push(format!(
                                "{relative}: unreviewed deployment/protocol literal {literal}"
                            ));
                        }
                    }
                }
            }
        }
    }
    if !findings.is_empty() {
        return Err(findings.join("\n"));
    }
    for key in allowed.keys() {
        if !seen.contains(key) {
            return Err(format!("Stale constant review: {} {}", key.0, key.1));
        }
    }
    Ok(())
}

pub fn check(root: &Path) -> Result<(), String> {
    let workspace: toml::Value =
        toml::from_str(&fs::read_to_string(root.join("Cargo.toml")).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    let mut packages = 0;
    for directory in ["crates", "tools"] {
        for manifest in files(&root.join(directory))?
            .into_iter()
            .filter(|p| p.file_name().is_some_and(|n| n == "Cargo.toml"))
        {
            let data: toml::Value =
                toml::from_str(&fs::read_to_string(&manifest).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
            let owner = data
                .get("package")
                .and_then(|v| v.get("name"))
                .and_then(toml::Value::as_str)
                .ok_or("Package name missing")?;
            packages += 1;
            let mut tables = Vec::new();
            dependency_tables(&data, &mut tables);
            for table in tables {
                for (alias, definition) in table {
                    let resolved = if definition.get("workspace").and_then(toml::Value::as_bool)
                        == Some(true)
                    {
                        workspace
                            .get("workspace")
                            .and_then(|v| v.get("dependencies"))
                            .and_then(|v| v.get(alias))
                            .unwrap_or(definition)
                    } else {
                        definition
                    };
                    let dependency = resolved
                        .get("package")
                        .and_then(toml::Value::as_str)
                        .unwrap_or(alias);
                    if !allowed(owner, dependency) {
                        return Err(format!("{owner}: forbidden dependency {dependency}"));
                    }
                }
            }
            for source in files(&manifest.parent().unwrap().join("src"))?
                .into_iter()
                .filter(|p| p.extension().is_some_and(|e| e == "rs"))
            {
                let syntax =
                    syn::parse_file(&fs::read_to_string(&source).map_err(|e| e.to_string())?)
                        .map_err(|e| format!("{}: {e}", source.display()))?;
                let mut visitor = BoundaryVisitor {
                    owner,
                    failures: Vec::new(),
                };
                visitor.visit_file(&syntax);
                if !visitor.failures.is_empty() {
                    return Err(format!(
                        "{}: {}",
                        source.display(),
                        visitor.failures.join("; ")
                    ));
                }
            }
        }
    }
    if packages == 0 {
        return Err("No Rust packages found".into());
    }
    scan_constants(root)?;
    println!(
        "Architecture checks passed for {packages} packages and reviewed first-party literals. Manual policy and injection review remains required."
    );
    Ok(())
}
