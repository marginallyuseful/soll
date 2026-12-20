use crate::task_model::{self, PlanLocation, TaskStatus};
use clap::Subcommand;
use std::fs;
use std::path::Path;

#[derive(Subcommand)]
pub enum PlanCommand {
    /// List all plans grouped by status (todo/done)
    List,
    /// Create a new empty plan
    Create {
        /// Plan name (creates docs/plans/todo/<name>.json)
        #[arg(long)]
        name: String,
    },
    /// Migrate plans from legacy tasks/ directory to docs/plans/todo|done/
    Migrate,
}

pub fn run(cmd: PlanCommand) -> Result<(), String> {
    let workspace_root = task_model::find_workspace_root()?;

    match cmd {
        PlanCommand::List => cmd_list(&workspace_root),
        PlanCommand::Create { name } => cmd_create(&workspace_root, &name),
        PlanCommand::Migrate => cmd_migrate(&workspace_root),
    }
}

fn scan_plans(dir: &Path) -> Result<Vec<serde_json::Value>, String> {
    if !dir.exists() {
        return Ok(vec![]);
    }

    let mut plans = Vec::new();
    let entries =
        fs::read_dir(dir).map_err(|e| format!("failed to read {}: {e}", dir.display()))?;

    for entry in entries {
        let entry = entry.map_err(|e| format!("failed to read entry: {e}"))?;
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown")
            .to_string();

        let file = task_model::load(&path)?;
        let total = file.tasks.len();
        let done = file
            .tasks
            .iter()
            .filter(|t| t.status == TaskStatus::Done)
            .count();
        let in_progress = file
            .tasks
            .iter()
            .filter(|t| t.status == TaskStatus::InProgress)
            .count();

        let mut plan = serde_json::json!({
            "name": name,
            "total": total,
            "done": done,
        });
        if in_progress > 0 {
            plan.as_object_mut()
                .unwrap()
                .insert("in_progress".to_string(), serde_json::json!(in_progress));
        }
        plans.push(plan);
    }

    plans.sort_by(|a, b| {
        a["name"]
            .as_str()
            .unwrap_or("")
            .cmp(b["name"].as_str().unwrap_or(""))
    });

    Ok(plans)
}

fn cmd_list(workspace_root: &Path) -> Result<(), String> {
    let todo = scan_plans(&task_model::plans_todo_dir(workspace_root))?;
    let done = scan_plans(&task_model::plans_done_dir(workspace_root))?;

    let output = serde_json::json!({
        "todo": todo,
        "done": done,
    });
    println!("{}", soll_core::json::to_string_pretty(&output).unwrap());
    Ok(())
}

fn cmd_create(workspace_root: &Path, name: &str) -> Result<(), String> {
    // Check if plan already exists anywhere
    if task_model::resolve_plan(workspace_root, name).is_ok() {
        return Err(format!("plan '{name}' already exists"));
    }

    let todo_dir = task_model::plans_todo_dir(workspace_root);
    fs::create_dir_all(&todo_dir).map_err(|e| format!("failed to create docs/plans/todo/: {e}"))?;

    let plan_path = todo_dir.join(format!("{name}.json"));
    let content = serde_json::json!({
        "$schema": "../tasks.schema.json",
        "tasks": [],
        "phases": []
    });

    let json = soll_core::json::to_string_pretty(&content)
        .map_err(|e| format!("failed to serialize: {e}"))?;

    // Atomic write via temp file
    let tmp = todo_dir.join(format!(".{name}.tmp.json"));
    fs::write(&tmp, format!("{json}\n")).map_err(|e| format!("failed to write temp file: {e}"))?;
    fs::rename(&tmp, &plan_path).map_err(|e| format!("failed to rename temp file: {e}"))?;

    let output = serde_json::json!({
        "action": "created",
        "name": name,
        "path": plan_path.display().to_string(),
    });
    println!("{}", soll_core::json::to_string_pretty(&output).unwrap());
    Ok(())
}

fn cmd_migrate(workspace_root: &Path) -> Result<(), String> {
    let tasks_dir = workspace_root.join("tasks");
    if !tasks_dir.exists() {
        return Err("tasks/ directory not found".into());
    }

    let entries = fs::read_dir(&tasks_dir).map_err(|e| format!("failed to read tasks/: {e}"))?;

    let mut moves = Vec::new();

    for entry in entries {
        let entry = entry.map_err(|e| format!("failed to read entry: {e}"))?;
        let path = entry.path();

        // Skip non-JSON and the schema file
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let filename = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if filename == "tasks.schema.json" {
            continue;
        }

        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown")
            .to_string();

        // Load and update $schema ref
        let mut file = task_model::load(&path)?;
        file.schema = Some("../tasks.schema.json".to_string());

        let destination = if task_model::all_tasks_done(&file.tasks) {
            PlanLocation::Done
        } else {
            PlanLocation::Todo
        };

        let dest_dir = match destination {
            PlanLocation::Todo => task_model::plans_todo_dir(workspace_root),
            PlanLocation::Done => task_model::plans_done_dir(workspace_root),
        };

        // Save updated file first (updates $schema), then move
        task_model::save(&path, &file)?;
        let new_path = task_model::atomic_move(&path, &dest_dir)?;

        moves.push(serde_json::json!({
            "name": name,
            "from": path.display().to_string(),
            "to": new_path.display().to_string(),
            "location": destination,
        }));
    }

    // Copy schema file to docs/plans/
    let schema_src = tasks_dir.join("tasks.schema.json");
    if schema_src.exists() {
        let plans_dir = workspace_root.join("docs").join("plans");
        fs::create_dir_all(&plans_dir).map_err(|e| format!("failed to create docs/plans/: {e}"))?;
        let schema_dest = plans_dir.join("tasks.schema.json");
        fs::copy(&schema_src, &schema_dest).map_err(|e| format!("failed to copy schema: {e}"))?;
    }

    let output = serde_json::json!({
        "action": "migrated",
        "moves": moves,
    });
    println!("{}", soll_core::json::to_string_pretty(&output).unwrap());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task_model::tests::{make_task, make_tasks_file, setup_workspace};
    use crate::task_model::PlanLocation;
    use tempfile::TempDir;

    #[test]
    fn scan_plans_empty_dir_returns_empty() {
        let tmp = TempDir::new().unwrap();
        let result = scan_plans(&tmp.path().join("nonexistent")).unwrap();
        assert!(result.is_empty());
    }

    #[test]
    fn scan_plans_counts_tasks_correctly() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("plans");
        fs::create_dir_all(&dir).unwrap();

        let file1 = make_tasks_file(vec![
            make_task("T-001", TaskStatus::Done),
            make_task("T-002", TaskStatus::Pending),
        ]);
        task_model::save(&dir.join("alpha.json"), &file1).unwrap();

        let file2 = make_tasks_file(vec![make_task("T-001", TaskStatus::Done)]);
        task_model::save(&dir.join("beta.json"), &file2).unwrap();

        let plans = scan_plans(&dir).unwrap();
        assert_eq!(plans.len(), 2);
        // sorted by name
        assert_eq!(plans[0]["name"], "alpha");
        assert_eq!(plans[0]["total"], 2);
        assert_eq!(plans[0]["done"], 1);
        assert_eq!(plans[1]["name"], "beta");
        assert_eq!(plans[1]["total"], 1);
        assert_eq!(plans[1]["done"], 1);
    }

    #[test]
    fn scan_plans_includes_in_progress_count() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("plans");
        fs::create_dir_all(&dir).unwrap();

        let file = make_tasks_file(vec![
            make_task("T-001", TaskStatus::InProgress),
            make_task("T-002", TaskStatus::Pending),
        ]);
        task_model::save(&dir.join("wip.json"), &file).unwrap();

        let plans = scan_plans(&dir).unwrap();
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0]["in_progress"], 1);
    }

    #[test]
    fn scan_plans_omits_in_progress_when_zero() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("plans");
        fs::create_dir_all(&dir).unwrap();

        let file = make_tasks_file(vec![make_task("T-001", TaskStatus::Pending)]);
        task_model::save(&dir.join("no-wip.json"), &file).unwrap();

        let plans = scan_plans(&dir).unwrap();
        assert_eq!(plans.len(), 1);
        assert!(plans[0].get("in_progress").is_none());
    }

    #[test]
    fn scan_plans_ignores_non_json_files() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("plans");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("readme.txt"), "not a plan").unwrap();

        let file = make_tasks_file(vec![make_task("T-001", TaskStatus::Pending)]);
        task_model::save(&dir.join("real.json"), &file).unwrap();

        let plans = scan_plans(&dir).unwrap();
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0]["name"], "real");
    }

    #[test]
    fn cmd_list_groups_by_todo_and_done() {
        let tmp = TempDir::new().unwrap();
        let todo_dir = tmp.path().join("docs/plans/todo");
        let done_dir = tmp.path().join("docs/plans/done");
        fs::create_dir_all(&todo_dir).unwrap();
        fs::create_dir_all(&done_dir).unwrap();

        let active = make_tasks_file(vec![make_task("T-001", TaskStatus::Pending)]);
        task_model::save(&todo_dir.join("active.json"), &active).unwrap();

        let archived = make_tasks_file(vec![make_task("T-001", TaskStatus::Done)]);
        task_model::save(&done_dir.join("archived.json"), &archived).unwrap();

        assert!(cmd_list(tmp.path()).is_ok());
    }

    #[test]
    fn cmd_create_scaffolds_empty_plan() {
        let tmp = TempDir::new().unwrap();
        cmd_create(tmp.path(), "new-plan").unwrap();

        let path = tmp.path().join("docs/plans/todo/new-plan.json");
        assert!(path.exists());

        let loaded = task_model::load(&path).unwrap();
        assert!(loaded.tasks.is_empty());
        assert!(loaded.phases.is_empty());
        assert_eq!(loaded.schema.as_deref(), Some("../tasks.schema.json"));
    }

    #[test]
    fn cmd_create_rejects_duplicate() {
        let file = make_tasks_file(vec![]);
        let tmp = setup_workspace(&file, "existing", PlanLocation::Todo);
        let err = cmd_create(tmp.path(), "existing").unwrap_err();
        assert!(err.contains("already exists"), "got: {err}");
    }

    #[test]
    fn cmd_migrate_moves_completed_to_done() {
        let tmp = TempDir::new().unwrap();
        let tasks_dir = tmp.path().join("tasks");
        fs::create_dir_all(&tasks_dir).unwrap();

        let file = make_tasks_file(vec![make_task("T-001", TaskStatus::Done)]);
        task_model::save(&tasks_dir.join("completed.json"), &file).unwrap();

        cmd_migrate(tmp.path()).unwrap();

        let done_path = tmp.path().join("docs/plans/done/completed.json");
        assert!(done_path.exists(), "completed plan should be in done/");
        assert!(
            !tasks_dir.join("completed.json").exists(),
            "should be moved from tasks/"
        );
    }

    #[test]
    fn cmd_migrate_moves_incomplete_to_todo() {
        let tmp = TempDir::new().unwrap();
        let tasks_dir = tmp.path().join("tasks");
        fs::create_dir_all(&tasks_dir).unwrap();

        let file = make_tasks_file(vec![
            make_task("T-001", TaskStatus::Done),
            make_task("T-002", TaskStatus::Pending),
        ]);
        task_model::save(&tasks_dir.join("wip.json"), &file).unwrap();

        cmd_migrate(tmp.path()).unwrap();

        let todo_path = tmp.path().join("docs/plans/todo/wip.json");
        assert!(todo_path.exists(), "incomplete plan should be in todo/");
    }

    #[test]
    fn cmd_migrate_no_tasks_dir_returns_error() {
        let tmp = TempDir::new().unwrap();
        let err = cmd_migrate(tmp.path()).unwrap_err();
        assert!(err.contains("not found"), "got: {err}");
    }

    #[test]
    fn cmd_migrate_copies_schema_file() {
        let tmp = TempDir::new().unwrap();
        let tasks_dir = tmp.path().join("tasks");
        fs::create_dir_all(&tasks_dir).unwrap();

        // Create schema file
        fs::write(tasks_dir.join("tasks.schema.json"), r#"{"type":"object"}"#).unwrap();

        // Need at least one plan file for migrate to process (but schema is copied regardless)
        let file = make_tasks_file(vec![make_task("T-001", TaskStatus::Done)]);
        task_model::save(&tasks_dir.join("plan.json"), &file).unwrap();

        cmd_migrate(tmp.path()).unwrap();

        let schema_dest = tmp.path().join("docs/plans/tasks.schema.json");
        assert!(
            schema_dest.exists(),
            "schema should be copied to docs/plans/"
        );
    }
}
