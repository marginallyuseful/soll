import pathlib

path = pathlib.Path("crates/facts/src/collection.rs")
text = path.read_text()
tier1 = "if tier1_eligible && unchanged {"
assert text.count(tier1) == 1
text = text.replace(tier1, "if false && tier1_eligible && unchanged {")
override = "cached.path = rp.as_str().to_owned();\n                        tier2_hits = 1;"
assert text.count(override) == 1
compare = """cached.path = rp.as_str().to_owned();
                        let fresh = to_cached(fact, &local_interner, &blob_fp);
                        if fresh != cached {
                            let keys: Vec<String> = fresh
                                .annotations
                                .iter()
                                .filter(|a| !cached.annotations.contains(a))
                                .chain(cached.annotations.iter().filter(|a| !fresh.annotations.contains(a)))
                                .map(|a| format!("{}={}", a.key, String::from_utf8_lossy(&a.value)).chars().take(200).collect())
                                .collect();
                            eprintln!(
                                "FACTDIFF {} imports={} exports={} category={} annotations={:?}",
                                rp.as_str(),
                                fresh.imports != cached.imports,
                                fresh.exports != cached.exports,
                                fresh.category != cached.category,
                                keys
                            );
                        }
                        tier2_hits = 1;"""
text = text.replace(override, compare)
path.write_text(text)
