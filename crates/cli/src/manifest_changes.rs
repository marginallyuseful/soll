use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process;

/// Resolves the set of changed external packages by auto-detecting
/// dependency-manifest changes among the root-relative `changed` paths.
///
/// Any changed path that classifies as a precisely-diffable lockfile
/// ([`soll_lockfile::manifest`]) is diffed against its base pre-image
/// (from `base`, defaulting to `HEAD`) with no explicit lockfile flag needed —
/// this is what closes F-1 for the default `soll affected --changed
/// <lockfile>` / `--base <ref>` invocations. Manifests that cannot be
/// diffed precisely are returned as [`Deopt`](soll_lockfile::manifest::Deopt)
/// records instead.
///
/// Config (`[affected] manifest-deopt` in `soll.toml`) is the sole
/// enable/disable mechanism for this behavior — there is no CLI flag.
/// When `manifest_deopt_enabled` is `false`, returns empty results
/// unconditionally (opting fully out of F-1 handling).
pub fn resolve_changed_packages(
    changed: &[PathBuf],
    base: Option<&str>,
    manifest_deopt_enabled: bool,
    root: &Path,
) -> (HashSet<String>, Vec<soll_lockfile::manifest::Deopt>) {
    let mut changed_packages = HashSet::new();
    let mut deopts: Vec<soll_lockfile::manifest::Deopt> = Vec::new();

    if manifest_deopt_enabled && !changed.is_empty() {
        let read_base = |p: &Path| base_text(base, root, &p.to_string_lossy());
        let read_current = |p: &Path| {
            // The input `p` is root-relative; join with root to read from disk.
            std::fs::read_to_string(root.join(p)).ok()
        };
        let resolution =
            soll_lockfile::manifest::resolve_manifest_changes(changed, &read_base, &read_current);
        changed_packages.extend(resolution.changed_packages);
        deopts.extend(resolution.deopts);
    }

    (changed_packages, deopts)
}

/// Reads the text of a root-relative file before the change, like the manifest rule of F-1.
/// Without `--base`, it reads HEAD. When HEAD has the text on disk, the change is committed,
/// so it reads the parent of HEAD. It returns `None` when the parent or the file in the parent
/// cannot be read, for example in a clone with no parent commit.
pub fn base_text(base: Option<&str>, root: &Path, rel_path: &str) -> Option<String> {
    let base_ref = base.unwrap_or("HEAD");
    let base_explicit = base.is_some();
    let candidate = git_show_base(base_ref, rel_path);
    if !base_explicit {
        if let Some(ref current) = candidate {
            let disk_path = root.join(rel_path);
            if std::fs::read_to_string(&disk_path).ok().as_ref() == Some(current) {
                return git_show_base(&format!("{base_ref}~1"), rel_path);
            }
        }
    }
    candidate
}

/// Reads the old (base-ref) version of a file from git.
///
/// Uses `git show <base>:<path>` to retrieve the file content at the given
/// base ref. Returns `None` if git fails (e.g., the file is new and has no
/// base version).
pub fn git_show_base(base: &str, rel_path: &str) -> Option<String> {
    let output = process::Command::new("git")
        .args(["show", &format!("{base}:{rel_path}")])
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    String::from_utf8(output.stdout).ok()
}
