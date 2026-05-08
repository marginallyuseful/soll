//! Serialization tests for inspect output types.

use soll_cli_inspect::output::{InspectData, InspectEdge, InspectNode};
use std::collections::HashMap;

#[test]
fn inspect_data_serializes_to_expected_json_shape() {
    let data = InspectData {
        root: "src/a.ts".to_string(),
        nodes: vec![
            InspectNode {
                path: "src/a.ts".to_string(),
                annotations: HashMap::new(),
            },
            InspectNode {
                path: "src/b.ts".to_string(),
                annotations: HashMap::new(),
            },
        ],
        edges: vec![InspectEdge {
            from: "src/b.ts".to_string(),
            to: "src/a.ts".to_string(),
            kind: "Resolved".to_string(),
            is_type_only: false,
            symbols: vec!["foo".to_string()],
            raw_specifier: None,
        }],
        node_count: 2,
        edge_count: 1,
    };

    let json = serde_json::to_value(&data).expect("must serialize");

    assert_eq!(json["root"], "src/a.ts");
    assert_eq!(json["nodes"].as_array().unwrap().len(), 2);
    assert_eq!(json["nodes"][0]["path"], "src/a.ts");
    assert!(json["nodes"][0]["annotations"].is_object());
    assert_eq!(json["edges"].as_array().unwrap().len(), 1);
    assert_eq!(json["edges"][0]["from"], "src/b.ts");
    assert_eq!(json["edges"][0]["to"], "src/a.ts");
    assert_eq!(json["edges"][0]["kind"], "Resolved");
    assert_eq!(json["edges"][0]["isTypeOnly"], false);
    assert_eq!(json["edges"][0]["symbols"][0], "foo");
    assert_eq!(json["nodeCount"], 2);
    assert_eq!(json["edgeCount"], 1);
}

#[test]
fn inspect_node_annotations_serialize_as_json_values() {
    let mut annotations = HashMap::new();
    annotations.insert(
        "barrel".to_string(),
        serde_json::json!({"hasStarExport": true}),
    );

    let node = InspectNode {
        path: "src/index.ts".to_string(),
        annotations,
    };

    let json = serde_json::to_value(&node).expect("must serialize");
    assert_eq!(json["annotations"]["barrel"]["hasStarExport"], true);
}
