import pathlib

path = pathlib.Path("crates/facts/src/collection.rs")
text = path.read_text()


def replace(old, new):
    global text
    assert text.count(old) == 1, old
    text = text.replace(old, new)


replace(
    "if tier1_eligible && unchanged {",
    'if tier1_eligible && unchanged && std::env::var("SOLL_TIER1").is_err() {',
)
replace(
    "cached.filter(|c| c.collector_fingerprint == blob_fp)\n                    {\n                        // Override path",
    'cached.filter(|c| c.collector_fingerprint == blob_fp && std::env::var("SOLL_TIER2").is_err())\n                    {\n                        // Override path',
)
replace(
    "    let profile = build_timing_profile(&timings);\n    let sub_timing",
    """    eprintln!("HITS tier1={total_tier1} tier2={total_tier2} misses={total_misses} files={}", map.iter().count());
    if let Ok(out) = std::env::var("SOLL_DUMP") {
        let mut lines: Vec<String> = map
            .iter()
            .map(|(_, f)| {
                let c = to_cached(f, interner, &[0; 8]);
                let mut annotations: Vec<String> = c
                    .annotations
                    .iter()
                    .map(|a| format!("{}={}", a.key, String::from_utf8_lossy(&a.value)))
                    .collect();
                annotations.sort();
                format!(
                    "{}\\timports {:?}\\texports {:?}\\tannotations {:?}\\tcategory {:?}",
                    f.path.as_str(),
                    c.imports,
                    c.exports,
                    annotations,
                    c.category
                )
            })
            .collect();
        lines.sort();
        std::fs::write(out, lines.join("\\n")).ok();
    }
    let profile = build_timing_profile(&timings);\n    let sub_timing""",
)
path.write_text(text)
