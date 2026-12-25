use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

fn write(root: &Path, path: &str, content: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().expect("parent directory")).expect("create directory");
    std::fs::write(file, content).expect("write file");
}

fn git(root: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(root)
        .status()
        .expect("spawn git");
    assert!(status.success(), "git {args:?} failed");
}

fn affected(root: &Path, changed: &str, warm: bool) -> BTreeSet<String> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_soll"));
    command.args(["affected", "--task", "test", "--changed", changed]);
    if !warm {
        command.arg("--no-cache");
    }
    let output = command
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).expect("soll JSON");
    json["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|entry| entry["path"].as_str().expect("path").to_string())
        .collect()
}

#[test]
fn a_cached_file_with_macro_use_keeps_its_other_module_edges() {
    let repository = TempDir::new().expect("create repository directory");
    let root = repository.path();
    for (path, content) in [
        (
            "Cargo.toml",
            "[package]\nname = \"m\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        (
            "src/lib.rs",
            "#[macro_use]\nmod macros;\nmod engine;\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn works() {\n        assert_eq!(answer!(), crate::engine::run());\n    }\n}\n",
        ),
        (
            "src/macros.rs",
            "macro_rules! answer {\n    () => {\n        42\n    };\n}\n",
        ),
        ("src/engine.rs", "pub fn run() -> u32 {\n    42\n}\n"),
    ] {
        write(root, path, content);
    }
    git(root, &["init", "-q"]);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "base"]);
    affected(root, "src/engine.rs", true);

    write(root, "src/engine.rs", "pub fn run() -> u32 {\n    43\n}\n");
    git(root, &["commit", "-qam", "change"]);

    let cold = affected(root, "src/engine.rs", false);
    assert!(cold.contains("src/lib.rs"), "cold run: {cold:?}");
    assert_eq!(affected(root, "src/engine.rs", true), cold);
}
