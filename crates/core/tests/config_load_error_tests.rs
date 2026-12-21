use std::path::Path;

use soll_core::config::SollConfig;
use soll_core::MemoryFs;

fn load_error(contents: &str) -> String {
    let mut fs = MemoryFs::new();
    fs.add_file("/project/soll.toml", contents);
    SollConfig::load_or_default(Path::new("/project"), &fs)
        .expect_err("a broken soll.toml is an error")
}

#[test]
fn unknown_key_is_an_error_with_the_toml_message() {
    let message = load_error("[resolve]\nbogus = 1\n");

    assert!(message.contains("soll.toml"), "{message}");
    assert!(message.contains("line 2, column 1"), "{message}");
    assert!(message.contains("unknown field `bogus`"), "{message}");
}

#[test]
fn syntax_error_is_an_error_with_the_toml_message() {
    let message = load_error("[resolve\nfile-relative = true\n");

    assert!(message.contains("soll.toml"), "{message}");
    assert!(message.contains("TOML parse error at line 1"), "{message}");
}

#[test]
fn type_error_is_an_error() {
    let message = load_error("[resolve]\nworkspaces = \"x\"\n");

    assert!(message.contains("soll.toml"), "{message}");
    assert!(message.contains("invalid type"), "{message}");
}

#[test]
fn deprecated_key_still_loads_with_a_warning() {
    let mut fs = MemoryFs::new();
    fs.add_file("/project/soll.toml", "[resolve]\ntsconfig-paths = true\n");

    let (config, warnings) = SollConfig::load_or_default(Path::new("/project"), &fs)
        .expect("the deprecated key is accepted");

    assert_eq!(config, SollConfig::default());
    assert_eq!(warnings.len(), 1);
}
