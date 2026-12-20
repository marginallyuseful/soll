#![allow(clippy::disallowed_methods)]

mod affected;
mod check_repo;
mod plan;
mod task;
mod task_model;
mod verify;

use clap::{Parser, Subcommand};
use std::process;

#[derive(Parser)]
#[command(name = "xtask")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Manage tasks in a plan
    Task {
        /// Plan name (resolves docs/plans/todo/<name>.json or docs/plans/done/<name>.json)
        #[arg(long)]
        plan: String,

        #[command(subcommand)]
        command: task::TaskCommand,
    },
    /// Manage plans (list, create, migrate)
    Plan {
        #[command(subcommand)]
        command: plan::PlanCommand,
    },
    /// Run verification pipeline (fmt + clippy + nextest)
    Verify(verify::VerifyArgs),
    /// Run the standard integration suite against an arbitrary git repository
    CheckRepo(check_repo::CheckRepoArgs),
}

fn main() {
    let cli = Cli::parse();

    let result = match cli.command {
        Command::Task { plan, command } => task::run(&plan, command),
        Command::Plan { command } => plan::run(command),
        Command::Verify(args) => verify::run(args),
        Command::CheckRepo(args) => check_repo::run(args),
    };

    if let Err(e) = result {
        eprintln!(
            "{}",
            serde_json::to_string(&serde_json::json!({ "error": e })).unwrap()
        );
        process::exit(1);
    }
}
