use filescope_store::types::*;

#[test]
fn compact_fact_serde_round_trip() {
    let fact = CompactCachedFileFact {
        path: 42,
        content_hash: [1u8; 8],
        category: CachedFileCategory::Source(CachedLanguage::TypeScript),
        imports: vec![CompactCachedImportRecord {
            specifier: 10,
            names: vec![CompactCachedImportedName {
                local: 11,
                imported: 12,
            }],
            default: None,
            namespace: None,
            is_type_only: false,
            is_side_effect: false,
            span: CachedSpan { start: 0, end: 20 },
        }],
        exports: vec![CompactCachedExportRecord {
            kind: CompactCachedExportKind::ReExportWildcard { source: 99 },
            names: vec![],
            is_type_only: false,
            span: CachedSpan { start: 30, end: 50 },
        }],
        dynamic_imports: vec![CompactCachedDynamicImportRecord {
            specifier: 77,
            span: CachedSpan { start: 60, end: 80 },
        }],
        annotations: vec![CompactCachedAnnotation {
            key: 5,
            value: vec![1, 2, 3],
        }],
        collector_fingerprint: [0u8; 8],
    };
    let bytes = postcard::to_allocvec(&fact).unwrap();
    let restored: CompactCachedFileFact = postcard::from_bytes(&bytes).unwrap();
    assert_eq!(fact, restored);
}

#[test]
fn compact_export_kinds_use_u32_source() {
    let kinds = vec![
        CompactCachedExportKind::Named,
        CompactCachedExportKind::Default,
        CompactCachedExportKind::ReExportNamed { source: 1 },
        CompactCachedExportKind::ReExportWildcard { source: 2 },
        CompactCachedExportKind::ReExportNamespace {
            source: 3,
            namespace: 4,
        },
    ];
    for kind in kinds {
        let bytes = postcard::to_allocvec(&kind).unwrap();
        let restored: CompactCachedExportKind = postcard::from_bytes(&bytes).unwrap();
        assert_eq!(restored, kind);
    }
}

#[test]
fn compact_annotation_preserves_opaque_value() {
    let ann = CompactCachedAnnotation {
        key: 7,
        value: vec![0xFF, 0x00, 0xAB],
    };
    let bytes = postcard::to_allocvec(&ann).unwrap();
    let restored: CompactCachedAnnotation = postcard::from_bytes(&bytes).unwrap();
    assert_eq!(restored.value, vec![0xFF, 0x00, 0xAB]);
}
