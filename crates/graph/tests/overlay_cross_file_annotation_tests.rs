use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use rustc_hash::FxHashSet;
use soll_core::annotations::{AnnotationKey, TypeTag};
use soll_core::category::Language;
use soll_core::config::SollConfig;
use soll_core::{DiagnosticBag, Interner, OsFs};
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_facts::custom::traits::{
    AstRequirement, CollectorContext, CollectorOutput, FactCollector,
};
use soll_graph::cached_builder::{CachedBuildResult, CachedGraphBuilder};
use soll_graph::dirty_overlay::{OverlayFallback, OverlayPolicy};
use soll_graph::reducer::cache::ReducerCache;
use soll_store::git_cache::GitCache;
use tempfile::TempDir;

const SOURCE_HASH: &str = "overlay-cross-file-annotation-test-source-hash";
const THEME_KEY: AnnotationKey<bool> = AnnotationKey::new("site_theme_input", TypeTag::Bool);
const THEME_PATH: &str = "src/theme.ts";
const OTHER_PATH: &str = "src/other.ts";

#[derive(Debug)]
struct ThemeCollector;

impl FactCollector for ThemeCollector {
    fn name(&self) -> &str {
        "Theme"
    }

    fn languages(&self) -> &[Language] {
        &[Language::TypeScript]
    }

    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::FullAst
    }

    fn writes_cross_file_annotations(&self) -> &[&'static str] {
        &[THEME_KEY.name]
    }

    fn collect(
        &self,
        ctx: &CollectorContext<'_>,
        _interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        let mut output = CollectorOutput::default();
        if ctx.path.as_str() == THEME_PATH {
            output.annotations.set(&THEME_KEY, &true);
        }
        output
    }
}

fn git(root: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap_or_else(|e| panic!("git {}: {e}", args.join(" ")));
    assert!(
        out.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn committed_repository() -> TempDir {
    let dir = TempDir::new().expect("temp dir");
    let root = dir.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "t@example.com"]);
    git(root, &["config", "user.name", "t"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join(THEME_PATH),
        "import { other } from './other';\nexport const theme = other;\n",
    )
    .unwrap();
    std::fs::write(root.join(OTHER_PATH), "export const other = 1;\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "initial"]);
    dir
}

fn registry() -> FactCollectorRegistry {
    FactCollectorRegistry::new().add(ThemeCollector)
}

fn build(root: &Path, policy: OverlayPolicy) -> CachedBuildResult {
    let cache = Arc::new(GitCache::open(root).expect("git cache"));
    let mut reducers = ReducerCache::new();
    CachedGraphBuilder::new(root, SollConfig::default())
        .with_git_cache(cache)
        .with_source_hash(SOURCE_HASH.to_owned())
        .with_registry(registry())
        .with_overlay(policy)
        .build(&OsFs, &mut reducers)
        .expect("build")
}

fn overlay_fallback_after_edit(path: &str) -> Option<OverlayFallback> {
    let dir = committed_repository();
    let root = dir.path();
    build(root, OverlayPolicy::Disabled);
    build(root, OverlayPolicy::Disabled);
    let mut content = std::fs::read_to_string(root.join(path)).unwrap();
    content.push('\n');
    std::fs::write(root.join(path), content).unwrap();
    let seeds: FxHashSet<String> = [path.to_owned()].into_iter().collect();
    build(root, OverlayPolicy::Seeds(seeds)).overlay_fallback
}

#[test]
fn a_cross_file_annotation_outside_any_list_blocks_the_overlay() {
    assert_eq!(
        overlay_fallback_after_edit(THEME_PATH),
        Some(OverlayFallback::ConfigInput)
    );
}

#[test]
fn an_edit_of_a_file_without_the_annotation_takes_the_overlay() {
    assert_eq!(overlay_fallback_after_edit(OTHER_PATH), None);
}
