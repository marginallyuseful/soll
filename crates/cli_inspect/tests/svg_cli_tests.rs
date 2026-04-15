//! Tests for SVG output path through the inspect API.

use std::path::Path;

use soll_cli_inspect::inspect;
use soll_cli_inspect::output::{InspectOptions, OutputFormat};
use soll_cli_inspect::svg::render_svg;
use soll_core::{MemoryFs, WorkspaceTopology};
use soll_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;
use std::path::PathBuf;

fn build(fs: &MemoryFs, files: &[&str]) -> soll_graph::facts_pipeline::GraphBuildResult {
    let paths: Vec<PathBuf> = files.iter().map(|s| PathBuf::from(s)).collect();
    let topology = WorkspaceTopology::empty();
    let input = PipelineInput {
        files: &paths,
        root: Path::new("/p"),
        topology: &topology,
        vfs: fs,
        file_set: None,
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (result, _timing) = FactsPipelineBuilder::new().build(&input, &mut ReducerCache::new());
    result
}

#[test]
fn svg_output_from_inspect_pipeline() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file(
        "/p/src/b.ts",
        "import { a } from './a';\nexport const b = a;",
    );
    fs.add_file("/p/src/c.ts", "import { b } from './b';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts", "/p/src/c.ts"]);
    let options = InspectOptions {
        format: OutputFormat::Svg,
        ..Default::default()
    };

    let (data, errors) = inspect("src/b.ts", Path::new("/p"), &result, &options);
    assert!(errors.is_empty());
    let data = data.expect("must have data");

    let svg = render_svg(&data);
    assert!(svg.starts_with("<svg"));
    assert!(svg.contains("src/a.ts"));
    assert!(svg.contains("src/b.ts"));
    assert!(svg.contains("src/c.ts"));
}
