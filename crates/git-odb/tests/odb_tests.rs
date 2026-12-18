/// Integration tests for the unified GitOdb API.
///
/// Creates branched repos and tests ref resolution, tree diffing,
/// merge-base computation, ancestor walking, and tree collection against
/// `git` CLI output.
use soll_git_odb::{bytes_to_hex, hex_to_bytes, GitOdb};
use std::process::Command;
use tempfile::TempDir;

/// Helper: create a temp git repo with user config.
///
/// Disables GPG/SSH commit signing to avoid blocking on credential prompts
/// (e.g. 1Password) when global git config has `commit.gpgsign = true`.
fn make_repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    Command::new("git")
        .args(["init", "-b", "main"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    Command::new("git")
        .args(["config", "user.email", "test@test.com"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    Command::new("git")
        .args(["config", "user.name", "Test"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    Command::new("git")
        .args(["config", "commit.gpgsign", "false"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    dir
}

/// Helper: git rev-parse.
fn rev_parse(dir: &std::path::Path, rev: &str) -> String {
    let output = Command::new("git")
        .args(["rev-parse", rev])
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(output.status.success(), "git rev-parse failed for {rev}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

/// Helper: run a git command.
fn git(dir: &std::path::Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Create a branched repo:
/// ```text
///   c1 (initial) -- c2 (main: modify a.txt) -- c3 (main: add c.txt)
///                \
///                 c4 (feature: add b.txt, modify a.txt)
/// ```
fn make_branched_repo() -> TempDir {
    let dir = make_repo();
    let p = dir.path();

    // Initial commit (c1).
    std::fs::write(p.join("a.txt"), "initial a").unwrap();
    git(p, &["add", "a.txt"]);
    git(p, &["commit", "-m", "c1: initial"]);

    // Create feature branch from c1.
    git(p, &["checkout", "-b", "feature"]);

    // Feature commit (c4): add b.txt, modify a.txt.
    std::fs::write(p.join("b.txt"), "feature b").unwrap();
    std::fs::write(p.join("a.txt"), "feature a").unwrap();
    git(p, &["add", "a.txt", "b.txt"]);
    git(p, &["commit", "-m", "c4: feature changes"]);

    // Switch back to main.
    git(p, &["checkout", "main"]);

    // Main commit c2: modify a.txt.
    std::fs::write(p.join("a.txt"), "main a v2").unwrap();
    git(p, &["add", "a.txt"]);
    git(p, &["commit", "-m", "c2: main modify a"]);

    // Main commit c3: add c.txt.
    std::fs::write(p.join("c.txt"), "main c").unwrap();
    git(p, &["add", "c.txt"]);
    git(p, &["commit", "-m", "c3: main add c"]);

    dir
}

#[test]
fn resolve_head() {
    let dir = make_branched_repo();
    let odb = GitOdb::open(dir.path()).unwrap();

    let expected = rev_parse(dir.path(), "HEAD");
    let oid = odb.resolve_ref("HEAD").unwrap();
    assert_eq!(bytes_to_hex(&oid), expected);
}

#[test]
fn resolve_feature_branch() {
    let dir = make_branched_repo();
    let odb = GitOdb::open(dir.path()).unwrap();

    let expected = rev_parse(dir.path(), "feature");
    let oid = odb.resolve_ref("refs/heads/feature").unwrap();
    assert_eq!(bytes_to_hex(&oid), expected);
}

#[test]
fn diff_tree_paths_between_commits() {
    let dir = make_branched_repo();
    let odb = GitOdb::open(dir.path()).unwrap();

    // Diff between c1 (initial) and feature (c4).
    let c1_hex = rev_parse(dir.path(), "main~2");
    let c4_hex = rev_parse(dir.path(), "feature");

    let c1_oid = hex_to_bytes(&c1_hex).unwrap();
    let c4_oid = hex_to_bytes(&c4_hex).unwrap();

    let mut paths = odb.diff_tree_paths(&c1_oid, &c4_oid).unwrap();
    paths.sort();

    // Feature changed a.txt and added b.txt relative to c1.
    assert_eq!(paths, vec!["a.txt", "b.txt"]);
}

#[test]
fn diff_tree_paths_main_changes() {
    let dir = make_branched_repo();
    let odb = GitOdb::open(dir.path()).unwrap();

    // Diff between c1 and c3 (main HEAD).
    let c1_hex = rev_parse(dir.path(), "main~2");
    let c3_hex = rev_parse(dir.path(), "main");

    let c1_oid = hex_to_bytes(&c1_hex).unwrap();
    let c3_oid = hex_to_bytes(&c3_hex).unwrap();

    let mut paths = odb.diff_tree_paths(&c1_oid, &c3_oid).unwrap();
    paths.sort();

    // Main changed a.txt and added c.txt relative to c1.
    assert_eq!(paths, vec!["a.txt", "c.txt"]);
}

#[test]
fn merge_base_of_main_and_feature() {
    let dir = make_branched_repo();
    let odb = GitOdb::open(dir.path()).unwrap();

    let main_hex = rev_parse(dir.path(), "main");
    let feature_hex = rev_parse(dir.path(), "feature");

    let main_oid = hex_to_bytes(&main_hex).unwrap();
    let feature_oid = hex_to_bytes(&feature_hex).unwrap();

    let mb = odb.merge_base(&main_oid, &feature_oid).unwrap();
    let mb_hex = bytes_to_hex(&mb);

    // Compare against git merge-base.
    let output = Command::new("git")
        .args(["merge-base", "main", "feature"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let expected = String::from_utf8(output.stdout).unwrap().trim().to_string();

    assert_eq!(mb_hex, expected);
}

#[test]
fn diff_tree_with_subdirectories() {
    let dir = make_repo();
    let p = dir.path();

    // Create initial structure with subdirectory.
    std::fs::create_dir_all(p.join("src")).unwrap();
    std::fs::write(p.join("src/main.rs"), "fn main() {}").unwrap();
    std::fs::write(p.join("README.md"), "# Hello").unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-m", "initial"]);

    let c1_hex = rev_parse(p, "HEAD");

    // Add a file in subdirectory and modify one at root.
    std::fs::write(p.join("src/lib.rs"), "pub fn lib() {}").unwrap();
    std::fs::write(p.join("README.md"), "# Updated").unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-m", "add lib, update readme"]);

    let c2_hex = rev_parse(p, "HEAD");

    let odb = GitOdb::open(p).unwrap();
    let c1_oid = hex_to_bytes(&c1_hex).unwrap();
    let c2_oid = hex_to_bytes(&c2_hex).unwrap();

    let mut paths = odb.diff_tree_paths(&c1_oid, &c2_oid).unwrap();
    paths.sort();

    assert_eq!(paths, vec!["README.md", "src/lib.rs"]);
}

#[test]
fn resolve_ref_packed() {
    let dir = make_repo();
    let p = dir.path();

    std::fs::write(p.join("file.txt"), "content").unwrap();
    git(p, &["add", "file.txt"]);
    git(p, &["commit", "-m", "initial"]);

    // Pack refs.
    git(p, &["pack-refs", "--all"]);

    let odb = GitOdb::open(p).unwrap();
    let expected = rev_parse(p, "refs/heads/main");
    let oid = odb.resolve_ref("refs/heads/main").unwrap();
    assert_eq!(bytes_to_hex(&oid), expected);
}

#[test]
fn walk_ancestors_linear_history() {
    // Three commits: c1 → c2 → c3 (HEAD).
    // Ancestors of HEAD should be [c2, c1] (2 entries).
    let dir = make_repo();
    let p = dir.path();
    git(p, &["commit", "--allow-empty", "-m", "c1"]);
    git(p, &["commit", "--allow-empty", "-m", "c2"]);
    git(p, &["commit", "--allow-empty", "-m", "c3"]);

    let odb = GitOdb::open(p).unwrap();
    let head = odb.resolve_ref("HEAD").unwrap();
    let ancestors = odb.walk_ancestors(&head, 10);
    assert_eq!(ancestors.len(), 2);
}

#[test]
fn walk_ancestors_depth_limit() {
    // Three commits; requesting depth=1 should return only one ancestor.
    let dir = make_repo();
    let p = dir.path();
    git(p, &["commit", "--allow-empty", "-m", "c1"]);
    git(p, &["commit", "--allow-empty", "-m", "c2"]);
    git(p, &["commit", "--allow-empty", "-m", "c3"]);

    let odb = GitOdb::open(p).unwrap();
    let head = odb.resolve_ref("HEAD").unwrap();
    let ancestors = odb.walk_ancestors(&head, 1);
    assert_eq!(ancestors.len(), 1);
}

#[test]
fn walk_ancestors_root_commit() {
    // Root commit has no parents; ancestor list must be empty.
    let dir = make_repo();
    let p = dir.path();
    git(p, &["commit", "--allow-empty", "-m", "root"]);

    let odb = GitOdb::open(p).unwrap();
    let head = odb.resolve_ref("HEAD").unwrap();
    let ancestors = odb.walk_ancestors(&head, 10);
    assert!(ancestors.is_empty());
}

#[test]
fn git_common_dir_normal_repo() {
    // For a plain (non-worktree) repository the common dir equals `.git`.
    let dir = make_repo();
    let p = dir.path();
    let odb = GitOdb::open(p).unwrap();
    assert_eq!(odb.git_common_dir(), p.join(".git"));
}

#[test]
fn collect_tree_oids_flat_repo() {
    // A commit with two files at the repo root must produce a map with two
    // entries whose keys match the file names exactly.
    let dir = make_repo();
    let p = dir.path();
    std::fs::write(p.join("a.txt"), "hello").unwrap();
    std::fs::write(p.join("b.txt"), "world").unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-m", "init"]);

    let odb = GitOdb::open(p).unwrap();
    let head = odb.resolve_ref("HEAD").unwrap();
    let oids = odb.collect_tree_oids(&head).unwrap();
    assert_eq!(oids.len(), 2);
    assert!(oids.contains_key("a.txt"));
    assert!(oids.contains_key("b.txt"));
}

#[test]
fn read_object_size_matches_data_len() {
    // For every blob in a commit tree, read_object_size must return the same
    // value as read_object().data.len().
    let dir = make_repo();
    let p = dir.path();
    std::fs::write(p.join("small.txt"), "hi").unwrap();
    std::fs::write(p.join("medium.txt"), "x".repeat(5_000)).unwrap();
    std::fs::create_dir_all(p.join("sub")).unwrap();
    std::fs::write(p.join("sub/nested.txt"), "nested content here").unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-m", "blobs"]);

    let odb = GitOdb::open(p).unwrap();
    let head = odb.resolve_ref("HEAD").unwrap();
    let oids = odb.collect_tree_oids(&head).unwrap();

    for (path, oid) in &oids {
        let obj = odb.read_object(oid).expect("read_object should succeed");
        let size = odb
            .read_object_size(oid)
            .expect("read_object_size should succeed");
        assert_eq!(
            size,
            obj.data.len() as u64,
            "size mismatch for {path}: read_object_size={size}, data.len()={}",
            obj.data.len()
        );
    }
}

fn commit_empty(dir: &std::path::Path, message: &str) {
    git(dir, &["commit", "--allow-empty", "-m", message]);
}

#[test]
fn resolve_rev_matches_git_rev_parse_for_loose_and_packed_objects() {
    let dir = make_repo();
    for message in ["one", "two", "three", "four"] {
        commit_empty(dir.path(), message);
    }
    git(dir.path(), &["checkout", "-b", "side", "HEAD~2"]);
    commit_empty(dir.path(), "side");
    git(dir.path(), &["merge", "--no-ff", "main", "-m", "merge"]);
    let head = rev_parse(dir.path(), "HEAD");
    let short = head[..10].to_string();

    let specs = [
        "HEAD".to_string(),
        "HEAD^".to_string(),
        "HEAD^1".to_string(),
        "HEAD^2".to_string(),
        "HEAD~2".to_string(),
        "HEAD^2~1".to_string(),
        "HEAD^2^".to_string(),
        "HEAD^^".to_string(),
        "HEAD^0".to_string(),
        "main~3".to_string(),
        short.clone(),
        format!("{short}~2"),
        format!("{short}^2"),
    ];
    let check = |label: &str| {
        let odb = GitOdb::open(dir.path()).unwrap();
        for spec in &specs {
            let expected = rev_parse(dir.path(), spec);
            let actual = bytes_to_hex(&odb.resolve_rev(spec).unwrap());
            assert_eq!(actual, expected, "{label}: {spec}");
        }
    };
    check("loose");
    git(dir.path(), &["gc", "--quiet"]);
    check("packed");
}

#[test]
fn resolve_rev_errors_name_the_failing_part() {
    let dir = make_repo();
    commit_empty(dir.path(), "one");
    commit_empty(dir.path(), "two");
    let odb = GitOdb::open(dir.path()).unwrap();
    let reason = |spec: &str| odb.resolve_rev(spec).unwrap_err().reason;

    assert!(reason("HEAD~5").contains("'~5'"));
    assert!(reason("HEAD^3").contains("'^3'"));
    assert!(reason("HEAD~1~1").contains("'~1'"));
    assert!(reason("HEAD^{commit}").contains("'^{commit}'"));
    assert!(reason("HEAD~99999999999999999999").contains("invalid suffix"));
    assert!(reason("missing^").contains("cannot resolve 'missing'"));
    assert!(reason("^").contains("empty revision"));
}
