use soll_store::chunk_overlay::{read_overlay, write_overlay, ChunkEntry, ChunkOverlay};
use std::io::Cursor;

#[test]
fn round_trip_empty_overlay() {
    let overlay = ChunkOverlay {
        schema_version: 1,
        chunks: vec![],
    };
    let mut buf = Vec::new();
    write_overlay(&mut buf, &overlay).unwrap();
    let loaded = read_overlay(&mut Cursor::new(&buf)).unwrap();
    assert_eq!(loaded.chunks.len(), 0);
    assert_eq!(loaded.schema_version, 1);
}

#[test]
fn round_trip_with_chunks() {
    let overlay = ChunkOverlay {
        schema_version: 1,
        chunks: vec![
            ChunkEntry {
                chunk_path: "dist/assets/checkout-a1b2.js".to_owned(),
                content_hash: [0xaa; 8],
                source_files: vec![
                    "src/pages/checkout.tsx".to_owned(),
                    "src/lib/cart.ts".to_owned(),
                ],
            },
            ChunkEntry {
                chunk_path: "dist/assets/vendor-c3d4.js".to_owned(),
                content_hash: [0xbb; 8],
                source_files: vec!["node_modules/react/index.js".to_owned()],
            },
        ],
    };
    let mut buf = Vec::new();
    write_overlay(&mut buf, &overlay).unwrap();
    let loaded = read_overlay(&mut Cursor::new(&buf)).unwrap();
    assert_eq!(loaded.chunks.len(), 2);
    assert_eq!(loaded.chunks[0].chunk_path, "dist/assets/checkout-a1b2.js");
    assert_eq!(loaded.chunks[0].content_hash, [0xaa; 8]);
    assert_eq!(loaded.chunks[0].source_files.len(), 2);
    assert_eq!(loaded.chunks[1].chunk_path, "dist/assets/vendor-c3d4.js");
}
