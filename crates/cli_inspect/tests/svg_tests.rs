//! Tests for SVG rendering of inspect results.

use soll_cli_inspect::output::{InspectData, InspectEdge, InspectNode};
use soll_cli_inspect::svg::render_svg;
use std::collections::HashMap;

fn sample_data() -> InspectData {
    InspectData {
        root: "src/b.ts".to_string(),
        nodes: vec![
            InspectNode {
                path: "src/a.ts".to_string(),
                annotations: HashMap::new(),
            },
            InspectNode {
                path: "src/b.ts".to_string(),
                annotations: {
                    let mut m = HashMap::new();
                    m.insert(
                        "barrel".to_string(),
                        serde_json::json!({"hasStarExport": false}),
                    );
                    m
                },
            },
            InspectNode {
                path: "src/c.ts".to_string(),
                annotations: HashMap::new(),
            },
        ],
        edges: vec![
            InspectEdge {
                from: "src/b.ts".to_string(),
                to: "src/a.ts".to_string(),
                kind: "Resolved".to_string(),
                is_type_only: false,
                symbols: vec!["foo".to_string()],
                raw_specifier: None,
            },
            InspectEdge {
                from: "src/c.ts".to_string(),
                to: "src/b.ts".to_string(),
                kind: "Resolved".to_string(),
                is_type_only: false,
                symbols: vec!["bar".to_string()],
                raw_specifier: None,
            },
        ],
        node_count: 3,
        edge_count: 2,
    }
}

#[test]
fn render_svg_produces_valid_svg_document() {
    let svg = render_svg(&sample_data());
    assert!(svg.starts_with("<svg"), "must start with <svg tag");
    assert!(svg.contains("</svg>"), "must end with closing svg tag");
}

#[test]
fn render_svg_contains_all_node_paths() {
    let svg = render_svg(&sample_data());
    assert!(svg.contains("src/a.ts"), "must contain node a.ts");
    assert!(svg.contains("src/b.ts"), "must contain node b.ts");
    assert!(svg.contains("src/c.ts"), "must contain node c.ts");
}

#[test]
fn render_svg_root_node_has_distinct_style() {
    let svg = render_svg(&sample_data());
    // Root node should have a thicker border
    assert!(
        svg.contains("stroke-width=\"3\"") || svg.contains("stroke-width=\"2\""),
        "root node must have a thicker border"
    );
}

#[test]
fn render_svg_contains_edge_lines() {
    let svg = render_svg(&sample_data());
    assert!(
        svg.contains("<line") || svg.contains("<path"),
        "must contain edge lines"
    );
}

#[test]
fn render_svg_contains_annotation_text() {
    let svg = render_svg(&sample_data());
    assert!(
        svg.contains("barrel"),
        "must contain barrel annotation text"
    );
}

#[test]
fn render_svg_single_node_graph() {
    let data = InspectData {
        root: "src/a.ts".to_string(),
        nodes: vec![InspectNode {
            path: "src/a.ts".to_string(),
            annotations: HashMap::new(),
        }],
        edges: vec![],
        node_count: 1,
        edge_count: 0,
    };
    let svg = render_svg(&data);
    assert!(svg.starts_with("<svg"));
    assert!(svg.contains("src/a.ts"));
}

#[test]
fn render_svg_cross_reference_edges_are_dashed() {
    // Diamond: d->b, d->c, b->a, c->a (a reachable via two paths)
    let data = InspectData {
        root: "src/d.ts".to_string(),
        nodes: vec![
            InspectNode {
                path: "src/a.ts".to_string(),
                annotations: HashMap::new(),
            },
            InspectNode {
                path: "src/b.ts".to_string(),
                annotations: HashMap::new(),
            },
            InspectNode {
                path: "src/c.ts".to_string(),
                annotations: HashMap::new(),
            },
            InspectNode {
                path: "src/d.ts".to_string(),
                annotations: HashMap::new(),
            },
        ],
        edges: vec![
            InspectEdge {
                from: "src/d.ts".to_string(),
                to: "src/b.ts".to_string(),
                kind: "Resolved".to_string(),
                is_type_only: false,
                symbols: vec![],
                raw_specifier: None,
            },
            InspectEdge {
                from: "src/d.ts".to_string(),
                to: "src/c.ts".to_string(),
                kind: "Resolved".to_string(),
                is_type_only: false,
                symbols: vec![],
                raw_specifier: None,
            },
            InspectEdge {
                from: "src/b.ts".to_string(),
                to: "src/a.ts".to_string(),
                kind: "Resolved".to_string(),
                is_type_only: false,
                symbols: vec![],
                raw_specifier: None,
            },
            InspectEdge {
                from: "src/c.ts".to_string(),
                to: "src/a.ts".to_string(),
                kind: "Resolved".to_string(),
                is_type_only: false,
                symbols: vec![],
                raw_specifier: None,
            },
        ],
        node_count: 4,
        edge_count: 4,
    };
    let svg = render_svg(&data);
    assert!(
        svg.contains("stroke-dasharray"),
        "cross-reference edge must be dashed"
    );
}
