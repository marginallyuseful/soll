//! Criterion benchmarks for the lightweight TypeScript import/export parser.
//!
//! Measures parse throughput on real-world OSS corpora (swr, jest) when
//! available in the OSS cache directory. Falls back to a synthetic corpus
//! if the real repos are not cached.

use std::path::Path;

use criterion::{criterion_group, criterion_main, Criterion, Throughput};
use filescope_core::{DiagnosticBag, FileId, InternId, Interner};
use filescope_parser::parse_typescript;

/// Recursively collect all `.ts` / `.tsx` / `.d.ts` files under `dir`.
/// Returns `(source_text, is_tsx, is_dts)` tuples with contents pre-read.
fn collect_ts_files(dir: &Path) -> Vec<(String, bool, bool)> {
    let mut files = Vec::new();
    collect_ts_files_recursive(dir, &mut files);
    files
}

fn collect_ts_files_recursive(dir: &Path, out: &mut Vec<(String, bool, bool)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            // Skip node_modules and hidden directories.
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if name.starts_with('.') || name == "node_modules" {
                continue;
            }
            collect_ts_files_recursive(&path, out);
        } else if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            let is_dts = path.to_string_lossy().ends_with(".d.ts");
            let (is_ts, is_tsx) = match ext {
                "ts" => (true, false),
                "tsx" => (true, true),
                _ => continue,
            };
            if is_ts {
                if let Ok(source) = std::fs::read_to_string(&path) {
                    out.push((source, is_tsx, is_dts));
                }
            }
        }
    }
}

/// Benchmark parsing all files in a corpus.
fn bench_parse_corpus(c: &mut Criterion, name: &str, dir: &Path) {
    let files = collect_ts_files(dir);
    if files.is_empty() {
        return;
    }

    let total_bytes: usize = files.iter().map(|(s, _, _)| s.len()).sum();
    let file_count = files.len();

    let mut group = c.benchmark_group(name);
    group.throughput(Throughput::Bytes(total_bytes as u64));

    group.bench_function(format!("{file_count}_files"), |b| {
        b.iter(|| {
            let mut interner = Interner::new();
            let mut diags = DiagnosticBag::new();
            for (i, (source, tsx, dts)) in files.iter().enumerate() {
                parse_typescript(
                    source,
                    FileId::new(InternId(i as u32)),
                    *tsx,
                    *dts,
                    &mut interner,
                    &mut diags,
                );
            }
        });
    });

    group.finish();
}

/// Benchmark with a synthetic corpus when OSS repos are not available.
fn bench_synthetic(c: &mut Criterion) {
    let sources: Vec<(String, bool, bool)> = (0..100)
        .map(|i| {
            let source = format!(
                "import {{ foo{i} }} from './mod{i}';\n\
                 import type {{ Type{i} }} from './types{i}';\n\
                 export {{ foo{i} }};\n\
                 export const bar{i} = 1;\n\
                 export default function main{i}() {{}}\n"
            );
            (source, false, false)
        })
        .collect();

    let total_bytes: usize = sources.iter().map(|(s, _, _)| s.len()).sum();

    let mut group = c.benchmark_group("synthetic");
    group.throughput(Throughput::Bytes(total_bytes as u64));

    group.bench_function("100_files", |b| {
        b.iter(|| {
            let mut interner = Interner::new();
            let mut diags = DiagnosticBag::new();
            for (i, (source, tsx, dts)) in sources.iter().enumerate() {
                parse_typescript(
                    source,
                    FileId::new(InternId(i as u32)),
                    *tsx,
                    *dts,
                    &mut interner,
                    &mut diags,
                );
            }
        });
    });

    group.finish();
}

fn benches(c: &mut Criterion) {
    // Repo cache paths (used by integration tests).
    let repo_cache = Path::new("../../.repo-cache");

    for name in &[
        "trpc",
        "react-router",
        "shadcn-ui",
        "turborepo",
        "effect-ts",
    ] {
        let dir = repo_cache.join(name);
        if dir.exists() {
            bench_parse_corpus(c, name, &dir);
        }
    }

    // OSS cache paths (used by jest integration tests).
    let oss_cache = Path::new("../../packages/jest/tests/.oss-cache");
    for name in &["swr", "jest"] {
        let dir = oss_cache.join(name);
        if dir.exists() {
            bench_parse_corpus(c, name, &dir);
        }
    }

    // Always run the synthetic benchmark for baseline comparison.
    bench_synthetic(c);
}

criterion_group!(parse_benches, benches);
criterion_main!(parse_benches);
