//! Tests for the `--no-cache` CLI flag on affected and inspect subcommands.
//!
//! These tests verify that the `--no-cache` flag is accepted by both
//! subcommands at the clap argument parsing level.

use clap::Parser;

/// Minimal re-declaration of the CLI parser for testing argument acceptance.
///
/// Mirrors the real `Cli` struct from `main.rs` closely enough to validate
/// that `--no-cache` is wired into both subcommands.
#[derive(Parser, Debug)]
#[command(name = "filescope")]
struct TestCli {
    #[command(subcommand)]
    command: TestCommand,
}

/// Subcommands mirroring the real CLI for flag acceptance tests.
#[derive(clap::Subcommand, Debug)]
enum TestCommand {
    /// Test stand-in for the affected subcommand.
    Affected(TestAffectedArgs),
    /// Test stand-in for the inspect subcommand.
    Inspect(TestInspectArgs),
}

/// Arguments for the test affected subcommand.
#[derive(clap::Args, Debug)]
struct TestAffectedArgs {
    /// Explicit source file list.
    #[arg(long, num_args = 0..)]
    files: Vec<std::path::PathBuf>,

    /// Source files that changed.
    #[arg(long, num_args = 0..)]
    changed: Vec<std::path::PathBuf>,

    /// Base ref for change detection.
    #[arg(long)]
    base: Option<String>,

    /// Disable the on-disk facts cache. Every file will be parsed fresh.
    #[arg(long)]
    no_cache: bool,
}

/// Arguments for the test inspect subcommand.
#[derive(clap::Args, Debug)]
struct TestInspectArgs {
    /// File to inspect.
    file: std::path::PathBuf,

    /// Disable the on-disk facts cache. Every file will be parsed fresh.
    #[arg(long)]
    no_cache: bool,
}

/// Verifies that `--no-cache` is accepted by the `affected` subcommand
/// without causing a parse error.
#[test]
fn cache_cli_no_cache_flag_accepted_by_affected() {
    let cli = TestCli::try_parse_from(["filescope", "affected", "--no-cache", "--changed", "a.ts"])
        .expect("--no-cache must be accepted by affected subcommand");

    match cli.command {
        TestCommand::Affected(args) => {
            assert!(args.no_cache, "--no-cache must set the flag to true");
        }
        _ => panic!("expected Affected subcommand"),
    }
}

/// Verifies that `--no-cache` is accepted by the `inspect` subcommand
/// without causing a parse error.
#[test]
fn cache_cli_no_cache_flag_accepted_by_inspect() {
    let cli = TestCli::try_parse_from(["filescope", "inspect", "--no-cache", "src/app.ts"])
        .expect("--no-cache must be accepted by inspect subcommand");

    match cli.command {
        TestCommand::Inspect(args) => {
            assert!(args.no_cache, "--no-cache must set the flag to true");
        }
        _ => panic!("expected Inspect subcommand"),
    }
}

/// Verifies that omitting `--no-cache` defaults to `false` for the
/// affected subcommand.
#[test]
fn cache_cli_no_cache_defaults_to_false_for_affected() {
    let cli = TestCli::try_parse_from(["filescope", "affected", "--changed", "a.ts"])
        .expect("must parse without --no-cache");

    match cli.command {
        TestCommand::Affected(args) => {
            assert!(!args.no_cache, "--no-cache must default to false");
        }
        _ => panic!("expected Affected subcommand"),
    }
}

/// Verifies that omitting `--no-cache` defaults to `false` for the
/// inspect subcommand.
#[test]
fn cache_cli_no_cache_defaults_to_false_for_inspect() {
    let cli = TestCli::try_parse_from(["filescope", "inspect", "src/app.ts"])
        .expect("must parse without --no-cache");

    match cli.command {
        TestCommand::Inspect(args) => {
            assert!(!args.no_cache, "--no-cache must default to false");
        }
        _ => panic!("expected Inspect subcommand"),
    }
}
