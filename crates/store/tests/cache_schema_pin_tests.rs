use std::fmt::Debug;

use serde::{de::DeserializeOwned, Serialize};
use soll_core::TypeTag;
use soll_store::types::{
    CachedCacheScope, CachedDataLanguage, CachedExportKind, CachedFileCategory, CachedFileFact,
    CachedLanguage, GraphCacheFile, Manifest, CACHE_SCHEMA_VERSION,
};

const PINNED_SCHEMA_VERSION: u32 = 103;

const SHAPE_CHANGED: &str =
    "the stored shape changed: bump CACHE_SCHEMA_VERSION in crates/store/src/types.rs and update the golden";

const FACT_BYTES: &str = "0a706b672f6d6f642e70790102030405060708000801052e2f646570010162016101016401026e730101010103090104052e2f737263016e01017801790101030901062e2f6c617a7903090404666c616702000105636f756e740201070474657874030201610b707974686f6e2e64697273041f0101700909090909090909";
const FACT_DEBUG: &str = r#"CachedFileFact { path: "pkg/mod.py", content_hash: [1, 2, 3, 4, 5, 6, 7, 8], category: Source(Python), imports: [CachedImportRecord { specifier: "./dep", names: [CachedImportedName { local: "b", imported: "a" }], default: Some("d"), namespace: Some("ns"), is_type_only: true, all_specifiers_type: true, is_side_effect: true, is_dynamic: true, span: CachedSpan { start: 3, end: 9 } }], exports: [CachedExportRecord { kind: ReExportNamespace { source: "./src", namespace: "n" }, names: [CachedExportedName { local: "x", exported: "y" }], is_type_only: true, all_specifiers_type: true, span: CachedSpan { start: 3, end: 9 } }], dynamic_imports: [CachedDynamicImportRecord { specifier: "./lazy", span: CachedSpan { start: 3, end: 9 } }], annotations: [CachedAnnotation { key: "flag", value: [0, 1] }, CachedAnnotation { key: "count", value: [1, 7] }, CachedAnnotation { key: "text", value: [2, 1, 97] }, CachedAnnotation { key: "python.dirs", value: [31, 1, 1, 112] }], collector_fingerprint: [9, 9, 9, 9, 9, 9, 9, 9] }"#;
const GRAPH_BYTES: &str = "02020202020202020204612e707904622e7079010004612e7079010662617272656c020a00010001085265736f6c766564010101660101016201000100010101000108726571756573747301000108726571756573747301000104636f6465036d73670104612e7079010102010304010468656c70";
const GRAPH_DEBUG: &str = r#"GraphCacheFile { invalidation_key: [2, 2, 2, 2, 2, 2, 2, 2], strings: ["a.py", "b.py"], nodes: [CachedGraphNode { file_id_idx: 0, path: "a.py", annotations: [CachedAnnotation { key: "barrel", value: [10, 0] }] }], edges: [CachedGraphEdge { from_idx: 0, to_idx: 1, kind: "Resolved", is_type_only: true, symbols: ["f"], is_wildcard: true, raw_specifier: Some("b") }], forward: [(0, [0])], reverse: [(1, [0])], external_nodes: [CachedExternalNode { name: "requests", imported_by: [0] }], external_imported_by: [("requests", [0])], diagnostics: [CachedDiagnostic { code_name: "code", message: "msg", file: Some("a.py"), span_start_end: Some((1, 2)), line_column: Some((3, 4)), help: Some("help") }] }"#;
const MANIFEST_BYTES: &str = "000303030303030303050104612e70790404040404040404010108646972007370656304612e70790a45786163744d6174636801087265717565737473020101010101016104612e707901010201010173010606060606060606";
const MANIFEST_DEBUG: &str = r#"Manifest { schema_version: 0, collector_fingerprint: [3, 3, 3, 3, 3, 3, 3, 3], config_hash: 5, entries: [("a.py", [4, 4, 4, 4, 4, 4, 4, 4])], resolutions: Some([ResolutionCacheEntry { key: "dir\0spec", resolution: CachedResolution { resolved_path: "a.py", reducer_name: "ExactMatch", is_external: true, external_package: "requests", scope: TopologyDependent } }]), graph_bytes: Some([1]), extension_index: Some([("a", "a.py")]), topology_bytes: Some([2]), interner_strings: Some(["s"]), resolution_stamp: Some([6, 6, 6, 6, 6, 6, 6, 6]) }"#;

const LANGUAGE_VARIANTS: &str =
    "TypeScript TypeScriptReact JavaScript JavaScriptReact Rust Kotlin Php GitHubActions Python";
const DATA_LANGUAGE_VARIANTS: &str = "Json Yaml Toml";
const FILE_CATEGORY_VARIANTS: &str = "Source(TypeScript) Data(Json) Config Unknown";
const EXPORT_KIND_VARIANTS: &str = r#"Named Default ReExportNamed { source: "" } ReExportWildcard { source: "" } ReExportNamespace { source: "", namespace: "" }"#;
const CACHE_SCOPE_VARIANTS: &str = "Core FileLocal TopologyDependent Global";
const ANNOTATION_TAGS: &str = "0=Bool 1=U32 2=String 3=VecString 4=HashMapStringString 5=HashMapStringVecString 6=HashMapStringVecU8 7=GhaJobInfo 8=VecGhaJobInfo 9=SymbolFlow 10=BarrelInfo 11=VecPhpDeclaration 12=ExternalDependency 13=GeneratedHeader 14=Generated 15=JestConfig 16=VitestConfig 17=VitestWorkspace 18=VitestAliases 19=BunConfig 20=VecSpringRoute 21=VecKotlinDeclaration 22=ContentHash8 23=VecNonLiteralSpecifier 24=IncompleteParse 26=VecPythonStringTarget 27=VecPythonPathRef 28=VecPythonSite 29=VecPythonTestLiteral 30=VecPythonModuleMark 31=PythonDirectoryDependencies 32=ReadInputDirectoryDependencies";

fn from_hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).expect(SHAPE_CHANGED))
        .collect()
}

fn assert_round_trip<T: Serialize + DeserializeOwned + Debug>(
    golden_bytes: &str,
    golden_debug: &str,
) {
    let bytes = from_hex(golden_bytes);
    let sample: T = postcard::from_bytes(&bytes).expect(SHAPE_CHANGED);
    assert_eq!(format!("{sample:?}"), golden_debug, "{SHAPE_CHANGED}");
    assert_eq!(
        postcard::to_allocvec(&sample).expect(SHAPE_CHANGED),
        bytes,
        "{SHAPE_CHANGED}"
    );
}

fn variant_names<T: DeserializeOwned + Debug>(payload: &[u8]) -> String {
    (0u8..128)
        .map_while(|index| {
            let bytes: Vec<u8> = std::iter::once(index)
                .chain(payload.iter().copied())
                .collect();
            postcard::from_bytes::<T>(&bytes).ok()
        })
        .map(|variant| format!("{variant:?}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn annotation_tags() -> String {
    (0u8..=255)
        .filter_map(|byte| TypeTag::from_u8(byte).map(|tag| (byte, tag)))
        .inspect(|(byte, tag)| assert_eq!(*tag as u8, *byte, "{SHAPE_CHANGED}"))
        .map(|(byte, tag)| format!("{byte}={tag:?}"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn schema_version_matches_the_pinned_version() {
    assert_eq!(
        CACHE_SCHEMA_VERSION, PINNED_SCHEMA_VERSION,
        "{SHAPE_CHANGED}"
    );
}

#[test]
fn file_fact_shape_matches_the_golden() {
    assert_round_trip::<CachedFileFact>(FACT_BYTES, FACT_DEBUG);
}

#[test]
fn graph_cache_shape_matches_the_golden() {
    assert_round_trip::<GraphCacheFile>(GRAPH_BYTES, GRAPH_DEBUG);
}

#[test]
fn manifest_shape_matches_the_golden() {
    assert_round_trip::<Manifest>(MANIFEST_BYTES, MANIFEST_DEBUG);
}

#[test]
fn enum_variants_match_the_golden() {
    assert_eq!(
        variant_names::<CachedLanguage>(&[]),
        LANGUAGE_VARIANTS,
        "{SHAPE_CHANGED}"
    );
    assert_eq!(
        variant_names::<CachedDataLanguage>(&[]),
        DATA_LANGUAGE_VARIANTS,
        "{SHAPE_CHANGED}"
    );
    assert_eq!(
        variant_names::<CachedFileCategory>(&[0]),
        FILE_CATEGORY_VARIANTS,
        "{SHAPE_CHANGED}"
    );
    assert_eq!(
        variant_names::<CachedExportKind>(&[0, 0]),
        EXPORT_KIND_VARIANTS,
        "{SHAPE_CHANGED}"
    );
    assert_eq!(
        variant_names::<CachedCacheScope>(&[]),
        CACHE_SCOPE_VARIANTS,
        "{SHAPE_CHANGED}"
    );
}

#[test]
fn annotation_tags_match_the_golden() {
    assert_eq!(annotation_tags(), ANNOTATION_TAGS, "{SHAPE_CHANGED}");
}
