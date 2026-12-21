//! End-to-end integration test: build a small workspace through
//! `SollInner` (which is what the napi-exported `Soll` wraps) and
//! snapshot the JSON shape. Catches conversion + camelCase issues.

use soll_core::vfs::MemoryFs;
use soll_napi::graph_api::{BuildGraphInput, SollInner};

#[test]
fn get_graph_end_to_end_json_shape() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/lib.ts", "export const x = 1;");
    fs.add_file("project/app.ts", "import { x } from './lib';");

    let input = BuildGraphInput {
        root: "project".to_string(),
        files: vec!["project/app.ts".into(), "project/lib.ts".into()],
        base_ref: None,
        config: None,
    };
    let (mut inner, _result) = SollInner::build(input, &fs).expect("the graph builds");
    let entries = inner.get_graph(None, &fs);

    let json = serde_json::to_value(&entries).expect("serialise");

    // Asserting on the full shape catches accidental field renames.
    assert_eq!(json[0]["path"], "app.ts");
    assert_eq!(json[0]["imports"][0]["to"], "lib.ts");
    assert_eq!(json[0]["imports"][0]["kind"], "resolved");
    assert_eq!(json[0]["imports"][0]["rawSpecifier"], "./lib");
    assert_eq!(json[0]["imports"][0]["isTypeOnly"], false);
    assert_eq!(json[1]["path"], "lib.ts");
    assert!(json[1]["exports"].is_array());
    assert!(json[0]["externalImports"].is_array());
}
