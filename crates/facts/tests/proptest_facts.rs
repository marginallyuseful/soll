//! Property-based tests verifying determinism guarantees for fact extraction.
//!
//! Uses `proptest` to generate arbitrary inputs and asserts that each extraction
//! function returns the same result when called twice with identical inputs.

use std::path::Path;

use proptest::prelude::*;
use soll_core::{DiagnosticBag, FileId, Interner, MemoryFs};
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_facts::extract::extract_file_fact;
use soll_facts::types::ContentHash;

/// Generates a valid TypeScript identifier matching `[a-z][a-z0-9]{0,30}`.
fn ts_identifier() -> impl Strategy<Value = String> {
    prop::string::string_regex("[a-z][a-z0-9]{0,30}").unwrap()
}

/// Builds a one-line TypeScript import statement from an identifier.
fn ts_import_statement(name: &str) -> String {
    format!("import {{ {name} }} from './{name}';\n")
}

/// Builds a one-line TypeScript export statement from an identifier.
fn ts_export_statement(name: &str) -> String {
    format!("export const {name} = 1;\n")
}

proptest! {
    /// `ContentHash::from_bytes` must return the same value for the same input.
    #[test]
    fn proptest_facts_content_hash_from_bytes_is_deterministic(
        bytes in prop::collection::vec(any::<u8>(), 0..512)
    ) {
        let h1 = ContentHash::from_bytes(&bytes);
        let h2 = ContentHash::from_bytes(&bytes);
        prop_assert_eq!(h1, h2);
    }

    /// Same file content must produce identical ContentHash via extract_file_fact.
    #[test]
    fn proptest_facts_extract_content_hash_is_deterministic(name in ts_identifier()) {
        let source = ts_import_statement(&name);
        let root = Path::new("/project");
        let file_path = Path::new("/project/src/a.ts");

        let mut fs1 = MemoryFs::new();
        fs1.add_file("/project/src/a.ts", &source);
        let mut fs2 = MemoryFs::new();
        fs2.add_file("/project/src/a.ts", &source);

        let mut interner1 = Interner::new();
        let mut diag1 = DiagnosticBag::new();
        let fid1 = FileId::new(interner1.intern("/project/src/a.ts"));
        let registry1 = FactCollectorRegistry::new();

        let mut interner2 = Interner::new();
        let mut diag2 = DiagnosticBag::new();
        let fid2 = FileId::new(interner2.intern("/project/src/a.ts"));
        let registry2 = FactCollectorRegistry::new();

        let fact1 = extract_file_fact(file_path, root, fid1, &mut interner1, &fs1, &mut diag1, &registry1)
            .expect("first extraction should succeed");
        let fact2 = extract_file_fact(file_path, root, fid2, &mut interner2, &fs2, &mut diag2, &registry2)
            .expect("second extraction should succeed");

        prop_assert_eq!(fact1.content_hash, fact2.content_hash);
    }

    /// Same content must produce identical import/export counts.
    #[test]
    fn proptest_facts_extract_import_export_counts_are_deterministic(
        name in ts_identifier(),
        extra in prop::collection::vec(ts_identifier(), 0..5)
    ) {
        let mut source = ts_import_statement(&name);
        for extra_name in &extra {
            if extra_name != &name {
                source.push_str(&ts_import_statement(extra_name));
            }
        }
        let root = Path::new("/project");
        let file_path = Path::new("/project/src/b.ts");

        let mut fs1 = MemoryFs::new();
        fs1.add_file("/project/src/b.ts", &source);
        let mut fs2 = MemoryFs::new();
        fs2.add_file("/project/src/b.ts", &source);

        let mut int1 = Interner::new();
        let mut d1 = DiagnosticBag::new();
        let fid1 = FileId::new(int1.intern("/project/src/b.ts"));
        let reg1 = FactCollectorRegistry::new();

        let mut int2 = Interner::new();
        let mut d2 = DiagnosticBag::new();
        let fid2 = FileId::new(int2.intern("/project/src/b.ts"));
        let reg2 = FactCollectorRegistry::new();

        let f1 = extract_file_fact(file_path, root, fid1, &mut int1, &fs1, &mut d1, &reg1).unwrap();
        let f2 = extract_file_fact(file_path, root, fid2, &mut int2, &fs2, &mut d2, &reg2).unwrap();

        prop_assert_eq!(f1.parsed.imports.len(), f2.parsed.imports.len());
        prop_assert_eq!(f1.parsed.exports.len(), f2.parsed.exports.len());
    }

    /// Export-only source must produce identical export counts.
    #[test]
    fn proptest_facts_extract_export_count_is_deterministic(name in ts_identifier()) {
        let source = ts_export_statement(&name);
        let root = Path::new("/project");
        let file_path = Path::new("/project/src/c.ts");

        let mut fs1 = MemoryFs::new();
        fs1.add_file("/project/src/c.ts", &source);
        let mut fs2 = MemoryFs::new();
        fs2.add_file("/project/src/c.ts", &source);

        let mut int1 = Interner::new();
        let mut d1 = DiagnosticBag::new();
        let fid1 = FileId::new(int1.intern("/project/src/c.ts"));
        let reg1 = FactCollectorRegistry::new();

        let mut int2 = Interner::new();
        let mut d2 = DiagnosticBag::new();
        let fid2 = FileId::new(int2.intern("/project/src/c.ts"));
        let reg2 = FactCollectorRegistry::new();

        let f1 = extract_file_fact(file_path, root, fid1, &mut int1, &fs1, &mut d1, &reg1).unwrap();
        let f2 = extract_file_fact(file_path, root, fid2, &mut int2, &fs2, &mut d2, &reg2).unwrap();

        prop_assert_eq!(f1.parsed.exports.len(), f2.parsed.exports.len());
    }

    /// Same file set must produce identical FactsMap length.
    #[test]
    fn proptest_facts_collect_map_length_is_deterministic(
        names in prop::collection::vec(ts_identifier(), 1..8)
    ) {
        use soll_core::interner::InternerExt;
        use soll_facts::collection::{collect_facts, CollectFactsContext};
        use std::path::PathBuf;

        let unique: Vec<_> = {
            let mut seen = std::collections::HashSet::new();
            names.into_iter().filter(|n| seen.insert(n.clone())).collect()
        };

        let mut fs1 = MemoryFs::new();
        let mut fs2 = MemoryFs::new();
        let mut paths = Vec::new();

        for name in &unique {
            let p = format!("/project/src/{name}.ts");
            let content = ts_import_statement(name);
            fs1.add_file(&p, &content);
            fs2.add_file(&p, &content);
            paths.push(PathBuf::from(&p));
        }

        let root = Path::new("/project");
        let reg1 = FactCollectorRegistry::new();
        let reg2 = FactCollectorRegistry::new();

        let mut int1 = Interner::new();
        let mut d1 = DiagnosticBag::new();
        let ctx1 = CollectFactsContext {
            root,
            vfs: &fs1,
            registry: &reg1,
            cache_validator: None,
            index_sizes: None,
            blob_cache: None,
            resolved_manifest: None,
            source_hash: None,
        };
        let (map1, _profile1, _sub1) = collect_facts(&paths, &mut int1, &mut d1, &ctx1, None);

        let mut int2 = Interner::new();
        let mut d2 = DiagnosticBag::new();
        let ctx2 = CollectFactsContext {
            root,
            vfs: &fs2,
            registry: &reg2,
            cache_validator: None,
            index_sizes: None,
            blob_cache: None,
            resolved_manifest: None,
            source_hash: None,
        };
        let (map2, _profile2, _sub2) = collect_facts(&paths, &mut int2, &mut d2, &ctx2, None);

        prop_assert_eq!(map1.len(), map2.len());
    }
}
