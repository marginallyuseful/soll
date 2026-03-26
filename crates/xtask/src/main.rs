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
        /// Plan name (resolves plans/todo/<name>.json or plans/done/<name>.json)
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
}

fn main() {
    let cli = Cli::parse();

    let result = match cli.command {
        Command::Task { plan, command } => task::run(&plan, command),
        Command::Plan { command } => plan::run(command),
        Command::Verify(args) => verify::run(args),
    };

    if let Err(e) = result {
        eprintln!(
            "{}",
            serde_json::to_string(&serde_json::json!({ "error": e })).unwrap()
        );
        process::exit(1);
    }
}
