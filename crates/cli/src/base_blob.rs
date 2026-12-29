use std::cell::RefCell;
use std::collections::BTreeSet;
use std::process::Command;

use crate::output::CliError;

pub const BASE_BLOB_UNREADABLE: &str = "BASE_BLOB_UNREADABLE";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BaseRead {
    Text(String),
    Absent,
    NotUtf8,
    RootCommit,
    Unreadable(String),
}

enum Entry {
    Absent,
    Blob,
    NotBlob,
}

pub fn read_base(base: &str, rel_path: &str) -> BaseRead {
    match entry_in_base(base, rel_path) {
        Err(message) => BaseRead::Unreadable(message),
        Ok(Entry::Absent | Entry::NotBlob) => BaseRead::Absent,
        Ok(Entry::Blob) => show_blob(base, rel_path),
    }
}

fn entry_in_base(base: &str, rel_path: &str) -> Result<Entry, String> {
    let output = Command::new("git")
        .args(["ls-tree", "-z", "--full-tree", base, "--", rel_path])
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if !output.status.success() {
        return Err(git_message(&output));
    }
    let listing = String::from_utf8_lossy(&output.stdout);
    let kind = listing
        .split('\0')
        .filter_map(|record| record.split_once('\t'))
        .find(|(_, path)| *path == rel_path)
        .and_then(|(meta, _)| meta.split_whitespace().nth(1).map(str::to_owned));
    Ok(match kind.as_deref() {
        None => Entry::Absent,
        Some("blob") => Entry::Blob,
        Some(_) => Entry::NotBlob,
    })
}

fn show_blob(base: &str, rel_path: &str) -> BaseRead {
    let output = match Command::new("git")
        .args(["show", &format!("{base}:{rel_path}")])
        .output()
    {
        Ok(output) => output,
        Err(e) => return BaseRead::Unreadable(format!("cannot run git: {e}")),
    };
    if !output.status.success() {
        return BaseRead::Unreadable(git_message(&output));
    }
    match String::from_utf8(output.stdout) {
        Ok(text) => BaseRead::Text(text),
        Err(_) => BaseRead::NotUtf8,
    }
}

pub fn is_root_commit(rev: &str) -> bool {
    let parents = Command::new("git")
        .args(["rev-list", "--parents", "-n", "1", rev])
        .output();
    let Ok(parents) = parents else {
        return false;
    };
    if !parents.status.success()
        || String::from_utf8_lossy(&parents.stdout)
            .split_whitespace()
            .count()
            != 1
    {
        return false;
    }
    Command::new("git")
        .args(["rev-parse", "--is-shallow-repository"])
        .output()
        .map(|shallow| {
            shallow.status.success() && String::from_utf8_lossy(&shallow.stdout).trim() == "false"
        })
        .unwrap_or(false)
}

fn git_succeeds(args: &[&str]) -> bool {
    Command::new("git")
        .args(args)
        .output()
        .is_ok_and(|output| output.status.success())
}

fn has_unborn_head() -> bool {
    git_succeeds(&["symbolic-ref", "--quiet", "HEAD"])
        && !git_succeeds(&["rev-parse", "--verify", "--quiet", "HEAD"])
}

fn git_message(output: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let message = stderr
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if message.is_empty() {
        format!("git exited with {}", output.status)
    } else {
        message
    }
}

#[derive(Default)]
pub struct BaseReadErrors {
    seen: RefCell<BTreeSet<(String, String, String)>>,
}

impl BaseReadErrors {
    pub fn read(&self, base: &str, rel_path: &str) -> Option<String> {
        match self.read_outcome(base, rel_path) {
            BaseRead::Text(text) => Some(text),
            BaseRead::Absent
            | BaseRead::NotUtf8
            | BaseRead::RootCommit
            | BaseRead::Unreadable(_) => None,
        }
    }

    pub fn read_head(&self, rel_path: &str) -> Option<String> {
        let outcome = read_base("HEAD", rel_path);
        if matches!(outcome, BaseRead::Unreadable(_)) && has_unborn_head() {
            return None;
        }
        self.record("HEAD", rel_path, &outcome);
        match outcome {
            BaseRead::Text(text) => Some(text),
            BaseRead::Absent
            | BaseRead::NotUtf8
            | BaseRead::RootCommit
            | BaseRead::Unreadable(_) => None,
        }
    }

    pub fn read_outcome(&self, base: &str, rel_path: &str) -> BaseRead {
        let outcome = read_base(base, rel_path);
        self.record(base, rel_path, &outcome);
        outcome
    }

    pub fn read_parent_outcome(&self, rev: &str, rel_path: &str) -> BaseRead {
        let parent = format!("{rev}~1");
        let outcome = read_base(&parent, rel_path);
        if matches!(outcome, BaseRead::Unreadable(_)) && is_root_commit(rev) {
            return BaseRead::RootCommit;
        }
        self.record(&parent, rel_path, &outcome);
        outcome
    }

    fn record(&self, base: &str, rel_path: &str, outcome: &BaseRead) {
        if let BaseRead::Unreadable(message) = outcome {
            self.seen
                .borrow_mut()
                .insert((rel_path.to_owned(), base.to_owned(), message.clone()));
        }
    }

    pub fn take(&self) -> Vec<CliError> {
        std::mem::take(&mut *self.seen.borrow_mut())
            .into_iter()
            .map(|(path, base, message)| CliError {
                code: BASE_BLOB_UNREADABLE.to_string(),
                message: format!("cannot read {path} at base {base}: {message}"),
                file: Some(path),
                line: None,
                column: None,
                help: Some(
                    "soll treats the file as new in the base and selects more files; fetch the missing objects or pass a base revision that this clone has"
                        .to_string(),
                ),
            })
            .collect()
    }
}
