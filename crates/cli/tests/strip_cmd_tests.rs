//! Tests for the `soll strip` subcommand wiring (parsing only — the
//! end-to-end test that actually invokes the binary lives in
//! `crates/integration-tests/`).

use clap::Parser;

#[derive(clap::Parser, Debug)]
#[command(name = "soll", version)]
struct Cli {
    #[command(subcommand)]
    command: soll_cli::strip_cmd::TestableCommand,
}

#[test]
fn strip_subcommand_parses_path_and_flags() {
    // Re-export the strip args type so tests can exercise the parser without
    // depending on the binary's full Command enum.
    let cli = Cli::try_parse_from([
        "soll",
        "strip",
        "src/foo.ts",
        "--strip-comments",
        "--format",
        "json",
        "--base",
        "main",
    ])
    .expect("parse must succeed");
    let soll_cli::strip_cmd::TestableCommand::Strip(args) = cli.command;
    assert_eq!(args.path.to_str().unwrap(), "src/foo.ts");
    assert!(args.strip_comments);
    assert_eq!(args.format, "json");
    assert_eq!(args.base.as_deref(), Some("main"));
}
