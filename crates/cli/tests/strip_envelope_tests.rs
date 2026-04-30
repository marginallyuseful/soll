//! Tests for the strip-specific JSON envelope.

use soll_cli::output::{StripCliResponse, StripData, StripTiming};

#[test]
fn strip_envelope_serialises_to_expected_shape() {
    let resp = StripCliResponse::ok(
        StripData {
            path: "src/foo.ts".into(),
            stripped: "const x = 1;\n".into(),
            essential_bytes: 0,
            total_bytes: 13,
        },
        StripTiming {
            total_ms: 12,
            parse_ms: 8,
            diff_ms: 3,
            emit_ms: 1,
        },
    );
    let s = serde_json::to_value(&resp).unwrap();
    assert_eq!(s["ok"], true);
    assert_eq!(s["data"]["path"], "src/foo.ts");
    assert_eq!(s["data"]["essentialBytes"], 0);
    assert_eq!(s["data"]["totalBytes"], 13);
    assert_eq!(s["timing"]["totalMs"], 12);
    assert_eq!(s["timing"]["parseMs"], 8);
}
