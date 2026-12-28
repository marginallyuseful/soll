//! The comparison by name decides the workspace deopt. It must give the
//! result of the hashes that have no "scc" and no "peer" block, so an edge
//! change inside a cycle, or a peer move, alone keeps the deopt.

use std::path::{Path, PathBuf};

use soll_lockfile::manifest::{resolve_manifest_changes, ManifestResolution};

fn resolve(file: &str, old: &str, new: &str) -> ManifestResolution {
    let (old, new) = (old.to_string(), new.to_string());
    resolve_manifest_changes(
        &[PathBuf::from(file)],
        &|_: &Path| Some(old.clone()),
        &|_: &Path| Some(new.clone()),
    )
}

fn assert_deopt(file: &str, old: &str, new: &str) {
    let got = resolve(file, old, new);
    assert!(
        got.changed_packages.is_empty(),
        "{file}: no name is reported: {:?}",
        got.changed_packages
    );
    assert_eq!(got.deopts.len(), 1, "{file}: the workspace deopt stays");
}

/// Cycle x -> y -> z -> x, with `z -> y` added when `edge` is set.
fn cycle_edges(edge: bool) -> Vec<(&'static str, Vec<&'static str>)> {
    let z = if edge { vec!["x", "y"] } else { vec!["x"] };
    vec![
        ("x", vec!["y", "lib"]),
        ("y", vec!["z"]),
        ("z", z),
        ("lib", vec![]),
    ]
}

fn pnpm_v6(edges: &[(&str, Vec<&str>)], importer: &str) -> String {
    let mut out = format!(
        "lockfileVersion: '6.0'\n\nimporters:\n  app-lib:\n    dependencies:\n      lib:\n        specifier: '*'\n        version: {importer}\n\npackages:\n"
    );
    for (name, deps) in edges {
        out.push_str(&format!(
            "  /{name}@1.0.0:\n    resolution: {{integrity: sha512-{name}a==}}\n"
        ));
        if !deps.is_empty() {
            out.push_str("    dependencies:\n");
            for dep in deps {
                out.push_str(&format!("      {dep}: 1.0.0\n"));
            }
        }
    }
    out
}

fn npm(edges: &[(&str, Vec<&str>)]) -> String {
    let mut packages = serde_json::Map::new();
    packages.insert("".into(), serde_json::json!({"name": "r"}));
    for (name, deps) in edges {
        let mut entry =
            serde_json::json!({"version": "1.0.0", "integrity": format!("sha512-{name}a==")});
        if !deps.is_empty() {
            let map: serde_json::Map<String, serde_json::Value> = deps
                .iter()
                .map(|d| (d.to_string(), "1.0.0".into()))
                .collect();
            entry["dependencies"] = map.into();
        }
        packages.insert(format!("node_modules/{name}"), entry);
    }
    serde_json::json!({"name": "r", "lockfileVersion": 3, "packages": packages}).to_string()
}

#[test]
fn cycle_edge_alone_keeps_the_deopt_in_pnpm_v6() {
    for (old, new) in [(false, true), (true, false)] {
        assert_deopt(
            "pnpm-lock.yaml",
            &pnpm_v6(&cycle_edges(old), "1.0.0"),
            &pnpm_v6(&cycle_edges(new), "1.0.0"),
        );
    }
}

#[test]
fn cycle_edge_alone_keeps_the_deopt_in_npm() {
    for (old, new) in [(false, true), (true, false)] {
        assert_deopt(
            "package-lock.json",
            &npm(&cycle_edges(old)),
            &npm(&cycle_edges(new)),
        );
    }
}

/// The importer text is no package, so the switch alone adds no name.
#[test]
fn cycle_edge_with_importer_switch_keeps_the_deopt_in_pnpm_v6() {
    assert_deopt(
        "pnpm-lock.yaml",
        &pnpm_v6(&cycle_edges(false), "1.0.0"),
        &pnpm_v6(&cycle_edges(true), "2.0.0"),
    );
}

#[test]
fn cycle_edge_with_an_unrelated_change_still_reports_both() {
    let mut base = cycle_edges(false);
    base.push(("other", vec![]));
    let mut edited = cycle_edges(true);
    edited.push(("other", vec![]));
    let old = pnpm_v6(&base, "1.0.0");
    let new = pnpm_v6(&edited, "1.0.0").replace("othera", "otherb");
    let got = resolve("pnpm-lock.yaml", &old, &new);
    assert!(got.deopts.is_empty(), "{:?}", got.deopts);
    assert!(
        got.changed_packages.contains("other"),
        "{:?}",
        got.changed_packages
    );
    assert!(
        got.changed_packages.contains("z"),
        "{:?}",
        got.changed_packages
    );
}
