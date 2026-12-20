//! SVG rendering of inspect sub-graphs with tree layout.
//!
//! Produces a self-contained SVG document that visualises the transitive
//! dependency/dependent graph discovered by `soll inspect`. The root node
//! sits at the centre; dependencies fan out below it and dependents fan out
//! above it. Edges that are not part of the BFS spanning tree (cross-
//! references) are rendered with dashed lines so the viewer can distinguish
//! tree edges from back/cross edges.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::output::InspectData;

/// Horizontal width of each node rectangle in SVG user units.
const NODE_WIDTH: f64 = 220.0;
/// Vertical height of the base node rectangle (before annotations).
const NODE_HEIGHT: f64 = 40.0;
/// Line height for annotation text rendered below the node path label.
const ANNOTATION_LINE_HEIGHT: f64 = 14.0;
/// Horizontal gap between sibling nodes on the same level.
const H_GAP: f64 = 40.0;
/// Vertical gap between levels in the tree.
const V_GAP: f64 = 60.0;
/// Font size for path labels, in SVG user units.
const FONT_SIZE: f64 = 12.0;
/// Padding around the entire diagram.
const PADDING: f64 = 20.0;

/// Fill colour for the root node rectangle.
const ROOT_FILL: &str = "#e8f0fe";
/// Fill colour for non-root node rectangles.
const DEFAULT_FILL: &str = "#fff";
/// Stroke colour for node borders and tree edges.
const STROKE_COLOR: &str = "#333";
/// Stroke colour for cross-reference (non-tree) edges.
const CROSS_REF_COLOR: &str = "#999";

/// Renders an [`InspectData`] payload as a self-contained SVG string.
///
/// The layout places the root node in the centre of the vertical axis.
/// Direct and transitive dependencies are arranged in BFS layers below
/// the root, while dependents are arranged in BFS layers above it.
///
/// Cross-reference edges (edges present in the data but not part of the
/// BFS spanning tree) are drawn with dashed lines so the viewer can
/// distinguish them from spanning-tree edges.
pub fn render_svg(data: &InspectData) -> String {
    // Build adjacency lists: forward (from -> [to]) and reverse (to -> [from]).
    let (fwd, rev) = build_adjacency(data);

    // BFS from root in each direction to produce spanning trees.
    let dep_layers = bfs_layers(&data.root, &fwd);
    let mut dnt_layers = bfs_layers(&data.root, &rev);

    // The root appears as layer 0 in both trees — drop it from the
    // dependents tree to avoid duplicating it.
    if !dnt_layers.is_empty() {
        dnt_layers.remove(0);
    }

    // Collect spanning-tree edges so we can classify cross-references.
    let tree_edges = collect_tree_edges(&data.root, &fwd, &rev);

    // Build per-node annotation counts for height calculations.
    let annotation_counts: HashMap<&str, usize> = data
        .nodes
        .iter()
        .map(|n| (n.path.as_str(), n.annotations.len()))
        .collect();

    // Compute node positions.
    let positions = layout(&dep_layers, &dnt_layers, &annotation_counts);

    // Determine canvas size.
    let (canvas_w, canvas_h) = canvas_size(&positions, &annotation_counts);

    // Build SVG.
    let mut svg = String::with_capacity(4096);

    svg.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{canvas_w}\" height=\"{canvas_h}\" \
         viewBox=\"0 0 {canvas_w} {canvas_h}\" style=\"font-family:monospace;font-size:{FONT_SIZE}px\">\n"
    ));

    // Render edges first (below nodes).
    for edge in &data.edges {
        let Some(&(fx, fy)) = positions.get(edge.from.as_str()) else {
            continue;
        };
        let Some(&(tx, ty)) = positions.get(edge.to.as_str()) else {
            continue;
        };

        let from_h = node_total_height(
            annotation_counts
                .get(edge.from.as_str())
                .copied()
                .unwrap_or(0),
        );
        let to_h = node_total_height(
            annotation_counts
                .get(edge.to.as_str())
                .copied()
                .unwrap_or(0),
        );

        // Edge goes from bottom-centre of `from` to top-centre of `to` when
        // `from` is above `to`, and vice-versa.
        let (x1, y1, x2, y2) = if fy < ty {
            // from is above to
            (
                fx + NODE_WIDTH / 2.0,
                fy + from_h,
                tx + NODE_WIDTH / 2.0,
                ty,
            )
        } else if fy > ty {
            // from is below to
            (fx + NODE_WIDTH / 2.0, fy, tx + NODE_WIDTH / 2.0, ty + to_h)
        } else {
            // same row — connect right edge to left edge
            (fx + NODE_WIDTH, fy + from_h / 2.0, tx, ty + to_h / 2.0)
        };

        let is_tree = tree_edges.contains(&(edge.from.as_str(), edge.to.as_str()));

        if is_tree {
            svg.push_str(&format!(
                "  <line x1=\"{x1}\" y1=\"{y1}\" x2=\"{x2}\" y2=\"{y2}\" \
                 stroke=\"{STROKE_COLOR}\" stroke-width=\"1\" />\n"
            ));
        } else {
            svg.push_str(&format!(
                "  <line x1=\"{x1}\" y1=\"{y1}\" x2=\"{x2}\" y2=\"{y2}\" \
                 stroke=\"{CROSS_REF_COLOR}\" stroke-width=\"1\" stroke-dasharray=\"5,5\" />\n"
            ));
        }
    }

    // Render nodes.
    let annotations_map: HashMap<&str, &HashMap<String, serde_json::Value>> = data
        .nodes
        .iter()
        .map(|n| (n.path.as_str(), &n.annotations))
        .collect();

    let mut placed: Vec<(&str, (f64, f64))> = positions
        .iter()
        .map(|(path, position)| (*path, *position))
        .collect();
    placed.sort_unstable_by(|a, b| a.0.cmp(b.0));

    for (path, (x, y)) in placed {
        let ann_count = annotation_counts.get(path).copied().unwrap_or(0);
        let total_h = node_total_height(ann_count);
        let is_root = path == data.root.as_str();

        let fill = if is_root { ROOT_FILL } else { DEFAULT_FILL };
        let sw = if is_root { 3 } else { 1 };

        svg.push_str(&format!(
            "  <rect x=\"{x}\" y=\"{y}\" width=\"{NODE_WIDTH}\" height=\"{total_h}\" \
             rx=\"4\" ry=\"4\" fill=\"{fill}\" stroke=\"{STROKE_COLOR}\" stroke-width=\"{sw}\" />\n"
        ));

        // Path label — vertically centred in the base NODE_HEIGHT area.
        let text_x = x + 8.0;
        let text_y = y + NODE_HEIGHT / 2.0 + FONT_SIZE / 3.0;
        svg.push_str(&format!(
            "  <text x=\"{text_x}\" y=\"{text_y}\" fill=\"{STROKE_COLOR}\">{}</text>\n",
            xml_escape(path)
        ));

        // Annotations — smaller text below the path label.
        if let Some(anns) = annotations_map.get(path) {
            let mut sorted_anns: Vec<(&String, &serde_json::Value)> = anns.iter().collect();
            sorted_anns.sort_unstable_by(|a, b| a.0.cmp(b.0));
            for (i, (key, value)) in sorted_anns.into_iter().enumerate() {
                let ann_y = y + NODE_HEIGHT + (i as f64 + 0.8) * ANNOTATION_LINE_HEIGHT;
                let rendered = soll_core::json::to_string(value).unwrap_or_default();
                let label = format!("{key}: {rendered}");
                svg.push_str(&format!(
                    "  <text x=\"{text_x}\" y=\"{ann_y}\" fill=\"{CROSS_REF_COLOR}\" \
                     font-size=\"10\">{}</text>\n",
                    xml_escape(&label)
                ));
            }
        }
    }

    svg.push_str("</svg>");
    svg
}

/// Computes the total height of a node rectangle, accounting for annotations.
fn node_total_height(annotation_count: usize) -> f64 {
    NODE_HEIGHT + annotation_count as f64 * ANNOTATION_LINE_HEIGHT
}

/// Adjacency list mapping a node path to its neighbours.
type AdjacencyMap<'a> = HashMap<&'a str, Vec<&'a str>>;

/// Builds forward and reverse adjacency lists from the edge set.
fn build_adjacency(data: &InspectData) -> (AdjacencyMap<'_>, AdjacencyMap<'_>) {
    let mut fwd: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut rev: HashMap<&str, Vec<&str>> = HashMap::new();

    for edge in &data.edges {
        fwd.entry(edge.from.as_str())
            .or_default()
            .push(edge.to.as_str());
        rev.entry(edge.to.as_str())
            .or_default()
            .push(edge.from.as_str());
    }

    (fwd, rev)
}

/// Runs BFS from `start` using the given adjacency map, returning layers
/// (level 0 = the start node, level 1 = direct neighbours, etc.).
fn bfs_layers<'a>(start: &'a str, adj: &AdjacencyMap<'a>) -> Vec<Vec<&'a str>> {
    let mut visited: HashSet<&str> = HashSet::new();
    let mut queue: VecDeque<&str> = VecDeque::new();
    let mut layers: Vec<Vec<&str>> = Vec::new();

    visited.insert(start);
    queue.push_back(start);

    while !queue.is_empty() {
        let mut layer = Vec::new();
        let level_size = queue.len();
        for _ in 0..level_size {
            let node = queue.pop_front().unwrap();
            layer.push(node);
            if let Some(neighbours) = adj.get(node) {
                for &n in neighbours {
                    if visited.insert(n) {
                        queue.push_back(n);
                    }
                }
            }
        }
        layers.push(layer);
    }

    layers
}

/// Collects the set of (from, to) pairs that belong to the BFS spanning
/// trees (one forward from root, one reverse). Any data edge not in this
/// set is a cross-reference.
fn collect_tree_edges<'a>(
    root: &'a str,
    fwd: &AdjacencyMap<'a>,
    rev: &AdjacencyMap<'a>,
) -> HashSet<(&'a str, &'a str)> {
    let mut tree = HashSet::new();

    // Forward tree: root -> dependencies (from -> to).
    bfs_tree_edges(root, fwd, &mut tree, false);

    // Reverse tree: root -> dependents (to -> from, stored as (from, to)
    // matching the original edge direction).
    bfs_tree_edges(root, rev, &mut tree, true);

    tree
}

/// Helper: BFS from `start` along `adj`, inserting tree edges into `out`.
/// When `reverse` is true, the adjacency was built from `rev`, so the
/// actual edge direction in the data is `(neighbour, node)` rather than
/// `(node, neighbour)`.
fn bfs_tree_edges<'a>(
    start: &'a str,
    adj: &AdjacencyMap<'a>,
    out: &mut HashSet<(&'a str, &'a str)>,
    reverse: bool,
) {
    let mut visited: HashSet<&str> = HashSet::new();
    let mut queue: VecDeque<&str> = VecDeque::new();

    visited.insert(start);
    queue.push_back(start);

    while let Some(node) = queue.pop_front() {
        if let Some(neighbours) = adj.get(node) {
            for &n in neighbours {
                if visited.insert(n) {
                    queue.push_back(n);
                    if reverse {
                        // In rev adjacency, the original edge is (n -> node).
                        out.insert((n, node));
                    } else {
                        out.insert((node, n));
                    }
                }
            }
        }
    }
}

/// Assigns (x, y) positions to every node.
///
/// Dependents layers are placed above the root (negative y direction),
/// the root sits in the middle, and dependency layers are placed below.
fn layout<'a>(
    dep_layers: &[Vec<&'a str>],
    dnt_layers: &[Vec<&'a str>],
    annotation_counts: &HashMap<&str, usize>,
) -> HashMap<&'a str, (f64, f64)> {
    let mut positions: HashMap<&str, (f64, f64)> = HashMap::new();

    // We compute y starting from the top.  Level 0 of dependents is the
    // farthest from root.  We reverse dnt_layers so the outermost
    // dependents are at the top.

    let mut y = PADDING;

    // Dependents (reversed so outermost is at top).
    for layer in dnt_layers.iter().rev() {
        let row_h = row_max_height(layer, annotation_counts);
        place_row(layer, y, &mut positions);
        y += row_h + V_GAP;
    }

    // Root (dep_layers[0] contains just the root).
    if !dep_layers.is_empty() {
        let row_h = row_max_height(&dep_layers[0], annotation_counts);
        place_row(&dep_layers[0], y, &mut positions);
        y += row_h + V_GAP;
    }

    // Dependencies (layers 1.. from dep_layers).
    for layer in dep_layers.iter().skip(1) {
        let row_h = row_max_height(layer, annotation_counts);
        place_row(layer, y, &mut positions);
        y += row_h + V_GAP;
    }

    positions
}

/// Places a horizontal row of nodes starting at `PADDING` for the given y coordinate.
fn place_row<'a>(layer: &[&'a str], y: f64, positions: &mut HashMap<&'a str, (f64, f64)>) {
    let mut x = PADDING;
    for &node in layer {
        positions.insert(node, (x, y));
        x += NODE_WIDTH + H_GAP;
    }
}

/// Returns the maximum node height in a row, based on annotation counts.
fn row_max_height(layer: &[&str], annotation_counts: &HashMap<&str, usize>) -> f64 {
    layer
        .iter()
        .map(|n| node_total_height(annotation_counts.get(n).copied().unwrap_or(0)))
        .fold(NODE_HEIGHT, f64::max)
}

/// Computes the canvas width and height from the set of node positions.
fn canvas_size(
    positions: &HashMap<&str, (f64, f64)>,
    annotation_counts: &HashMap<&str, usize>,
) -> (f64, f64) {
    let mut max_x: f64 = 0.0;
    let mut max_y: f64 = 0.0;

    for (path, &(x, y)) in positions {
        let h = node_total_height(annotation_counts.get(path).copied().unwrap_or(0));
        max_x = max_x.max(x + NODE_WIDTH);
        max_y = max_y.max(y + h);
    }

    (max_x + PADDING, max_y + PADDING)
}

/// Escapes XML special characters in text content.
fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_escape_handles_special_chars() {
        assert_eq!(
            xml_escape("a&b<c>d\"e'f"),
            "a&amp;b&lt;c&gt;d&quot;e&apos;f"
        );
    }

    #[test]
    fn xml_escape_passes_through_plain_text() {
        assert_eq!(xml_escape("hello world"), "hello world");
    }

    #[test]
    fn node_total_height_without_annotations() {
        assert!((node_total_height(0) - NODE_HEIGHT).abs() < f64::EPSILON);
    }

    #[test]
    fn node_total_height_with_annotations() {
        let expected = NODE_HEIGHT + 3.0 * ANNOTATION_LINE_HEIGHT;
        assert!((node_total_height(3) - expected).abs() < f64::EPSILON);
    }
}
