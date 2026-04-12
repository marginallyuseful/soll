use crate::task_model::{self, PlanInfo, PlanLocation, TaskStatus, TaskSummary};
use chrono::Utc;
use clap::Subcommand;
use std::path::Path;

#[derive(Subcommand)]
pub enum TaskCommand {
    /// List tasks, optionally filtered by status
    List {
        #[arg(long)]
        status: Option<String>,
    },
    /// Show full details of a task
    Show { id: String },
    /// Mark a task as in-progress
    Start { id: String },
    /// Mark a task as done
    Done { id: String },
    /// Show the next unblocked pending task
    Next,
}

pub fn run(plan: &str, cmd: TaskCommand) -> Result<(), String> {
    let workspace_root = task_model::find_workspace_root()?;

    match cmd {
        TaskCommand::List { status } => {
            let info = task_model::resolve_plan(&workspace_root, plan)?;
            cmd_list(&info, status.as_deref())
        }
        TaskCommand::Show { id } => {
            let info = task_model::resolve_plan(&workspace_root, plan)?;
            cmd_show(&info.path, &id)
        }
        TaskCommand::Start { id } => {
            let info = task_model::resolve_plan_mutable(&workspace_root, plan)?;
            cmd_start(&info.path, &id)
        }
        TaskCommand::Done { id } => {
            let info = task_model::resolve_plan_mutable(&workspace_root, plan)?;
            cmd_done(&workspace_root, &info.path, &id)
        }
        TaskCommand::Next => {
            let info = task_model::resolve_plan(&workspace_root, plan)?;
            cmd_next(&info)
        }
    }
}

fn collect_list(info: &PlanInfo, status_filter: Option<&str>) -> Result<Vec<TaskSummary>, String> {
    let mut file = task_model::load(&info.path)?;
    task_model::compute_blocked_by(&mut file.tasks);

    let filter = status_filter.map(|s| s.parse::<TaskStatus>()).transpose()?;

    Ok(file
        .tasks
        .iter()
        .filter(|t| filter.as_ref().is_none_or(|f| t.status == *f))
        .map(|t| TaskSummary {
            id: t.id.clone(),
            title: t.title.clone(),
            status: t.status.clone(),
            depends_on: t.depends_on.clone(),
            blocked_by: t.blocked_by.clone(),
        })
        .collect())
}

fn cmd_list(info: &PlanInfo, status_filter: Option<&str>) -> Result<(), String> {
    let summaries = collect_list(info, status_filter)?;
    let output = serde_json::json!({
        "plan": info.name,
        "location": info.location,
        "tasks": summaries,
    });
    println!("{}", serde_json::to_string_pretty(&output).unwrap());
    Ok(())
}

fn cmd_show(path: &Path, id: &str) -> Result<(), String> {
    let mut file = task_model::load(path)?;
    task_model::compute_blocked_by(&mut file.tasks);

    let idx = task_model::find_task_index(&file.tasks, id)
        .ok_or_else(|| format!("task not found: {id}"))?;

    println!(
        "{}",
        serde_json::to_string_pretty(&file.tasks[idx]).unwrap()
    );
    Ok(())
}

fn cmd_start(path: &Path, id: &str) -> Result<(), String> {
    let mut file = task_model::load(path)?;

    let idx = task_model::find_task_index(&file.tasks, id)
        .ok_or_else(|| format!("task not found: {id}"))?;

    if file.tasks[idx].status != TaskStatus::Pending {
        return Err(format!(
            "task {} has status '{}', expected 'pending'",
            id, file.tasks[idx].status
        ));
    }

    file.tasks[idx].status = TaskStatus::InProgress;
    file.tasks[idx].started_at = Some(Utc::now());
    task_model::save(path, &file)?;

    let confirmation = serde_json::json!({
        "action": "started",
        "id": file.tasks[idx].id,
        "title": file.tasks[idx].title,
        "started_at": file.tasks[idx].started_at,
    });
    println!("{}", serde_json::to_string_pretty(&confirmation).unwrap());
    Ok(())
}

fn cmd_done(workspace_root: &Path, path: &Path, id: &str) -> Result<(), String> {
    let mut file = task_model::load(path)?;

    let idx = task_model::find_task_index(&file.tasks, id)
        .ok_or_else(|| format!("task not found: {id}"))?;

    if file.tasks[idx].status != TaskStatus::InProgress {
        return Err(format!(
            "task {} has status '{}', expected 'in-progress'",
            id, file.tasks[idx].status
        ));
    }

    file.tasks[idx].status = TaskStatus::Done;
    file.tasks[idx].completed_at = Some(Utc::now());
    task_model::save(path, &file)?;

    // Check if all tasks are done — auto-archive to docs/plans/done/
    let archived = if task_model::all_tasks_done(&file.tasks) {
        let done_dir = task_model::plans_done_dir(workspace_root);
        task_model::atomic_move(path, &done_dir)?;
        true
    } else {
        false
    };

    let untested_plans = if archived {
        task_model::plans_since_last_mutants(workspace_root)?
    } else {
        vec![]
    };

    let confirmation = build_done_confirmation(&file.tasks[idx], archived, &untested_plans);
    println!("{}", serde_json::to_string_pretty(&confirmation).unwrap());
    Ok(())
}

/// Threshold: run mutation testing every N archived plans.
const MUTANTS_INTERVAL: usize = 5;

/// Builds the JSON confirmation output for `cargo xtask task done`.
///
/// When `archived` is true (all tasks complete, plan moved to done/),
/// includes a `post_plan_verification` object prompting the agent to
/// run post-plan verification. When the number of untested plans reaches
/// the interval threshold, the confirmation signals that mutation testing
/// is due.
fn build_done_confirmation(
    task: &task_model::Task,
    archived: bool,
    untested_plans: &[String],
) -> serde_json::Value {
    let mutants_due = untested_plans.len() >= MUTANTS_INTERVAL;

    let mut confirmation = serde_json::json!({
        "action": "done",
        "id": task.id,
        "title": task.title,
        "started_at": task.started_at,
        "completed_at": task.completed_at,
        "archived": archived,
    });

    if archived {
        let command = if mutants_due {
            "cargo xtask verify --post-plan --mutants"
        } else {
            "cargo xtask verify --post-plan"
        };
        let count = untested_plans.len();
        let message = if mutants_due {
            format!(
                "All tasks done. {count} plans since last mutation testing — mutants due. Run post-plan verification with --mutants."
            )
        } else {
            format!(
                "All tasks done. {count}/{MUTANTS_INTERVAL} plans until next mutation testing. Run post-plan verification."
            )
        };
        confirmation["post_plan_verification"] = serde_json::json!({
            "required": true,
            "command": command,
            "mutants_due": mutants_due,
            "plans_since_last_mutants": untested_plans,
            "message": message,
        });
    }

    confirmation
}

/// Find the next unblocked pending task, returning its index (if any).
fn find_next_task(info: &PlanInfo) -> Result<Option<task_model::Task>, String> {
    let mut file = task_model::load(&info.path)?;
    task_model::compute_blocked_by(&mut file.tasks);

    let tasks_snapshot: Vec<_> = file.tasks.clone();

    Ok(file
        .tasks
        .into_iter()
        .find(|t| t.status == TaskStatus::Pending && task_model::is_unblocked(t, &tasks_snapshot)))
}

fn cmd_next(info: &PlanInfo) -> Result<(), String> {
    match find_next_task(info)? {
        Some(task) => {
            println!("{}", serde_json::to_string_pretty(&task).unwrap());
        }
        None => {
            let archived = info.location == PlanLocation::Done;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "plan": info.name,
                    "task": null,
                    "message": if archived {
                        "Plan is archived — all tasks done"
                    } else {
                        "No unblocked pending tasks"
                    }
                }))
                .unwrap()
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task_model::tests::{make_task, make_tasks_file, setup_workspace};
    use crate::task_model::{PlanInfo, PlanLocation, TaskStatus};

    fn plan_info(tmp: &tempfile::TempDir, name: &str, loc: PlanLocation) -> PlanInfo {
        let dir = match loc {
            PlanLocation::Todo => tmp.path().join("docs/plans/todo"),
            PlanLocation::Done => tmp.path().join("docs/plans/done"),
        };
        PlanInfo {
            name: name.to_string(),
            location: loc,
            path: dir.join(format!("{name}.json")),
        }
    }

    #[test]
    fn collect_list_returns_all_tasks_unfiltered() {
        let file = make_tasks_file(vec![
            make_task("T-001", TaskStatus::Pending),
            make_task("T-002", TaskStatus::InProgress),
            make_task("T-003", TaskStatus::Done),
        ]);
        let tmp = setup_workspace(&file, "test", PlanLocation::Todo);
        let info = plan_info(&tmp, "test", PlanLocation::Todo);
        let result = collect_list(&info, None).unwrap();
        assert_eq!(result.len(), 3);
    }

    #[test]
    fn collect_list_with_status_filter_narrows_results() {
        let file = make_tasks_file(vec![
            make_task("T-001", TaskStatus::Pending),
            make_task("T-002", TaskStatus::Done),
            make_task("T-003", TaskStatus::Done),
        ]);
        let tmp = setup_workspace(&file, "test", PlanLocation::Todo);
        let info = plan_info(&tmp, "test", PlanLocation::Todo);
        let result = collect_list(&info, Some("pending")).unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].status, TaskStatus::Pending);
    }

    #[test]
    fn collect_list_with_invalid_status_returns_error() {
        let file = make_tasks_file(vec![make_task("T-001", TaskStatus::Pending)]);
        let tmp = setup_workspace(&file, "test", PlanLocation::Todo);
        let info = plan_info(&tmp, "test", PlanLocation::Todo);
        let err = collect_list(&info, Some("bogus")).unwrap_err();
        assert!(err.contains("invalid status"), "got: {err}");
    }

    #[test]
    fn cmd_show_valid_id_returns_ok() {
        let file = make_tasks_file(vec![make_task("T-001", TaskStatus::Pending)]);
        let tmp = setup_workspace(&file, "test", PlanLocation::Todo);
        let path = tmp.path().join("docs/plans/todo/test.json");
        assert!(cmd_show(&path, "T-001").is_ok());
    }

    #[test]
    fn cmd_show_unknown_id_returns_error() {
        let file = make_tasks_file(vec![make_task("T-001", TaskStatus::Pending)]);
        let tmp = setup_workspace(&file, "test", PlanLocation::Todo);
        let path = tmp.path().join("docs/plans/todo/test.json");
        let err = cmd_show(&path, "NONEXISTENT").unwrap_err();
        assert!(err.contains("task not found"), "got: {err}");
    }

    #[test]
    fn cmd_start_pending_transitions_to_in_progress() {
        let file = make_tasks_file(vec![make_task("T-001", TaskStatus::Pending)]);
        let tmp = setup_workspace(&file, "test", PlanLocation::Todo);
        let path = tmp.path().join("docs/plans/todo/test.json");
        cmd_start(&path, "T-001").unwrap();

        let reloaded = task_model::load(&path).unwrap();
        assert_eq!(reloaded.tasks[0].status, TaskStatus::InProgress);
        assert!(reloaded.tasks[0].started_at.is_some());
    }

    #[test]
    fn cmd_start_non_pending_returns_error() {
        let file = make_tasks_file(vec![make_task("T-001", TaskStatus::InProgress)]);
        let tmp = setup_workspace(&file, "test", PlanLocation::Todo);
        let path = tmp.path().join("docs/plans/todo/test.json");
        let err = cmd_start(&path, "T-001").unwrap_err();
        assert!(err.contains("expected 'pending'"), "got: {err}");
    }

    #[test]
    fn cmd_done_in_progress_transitions_to_done() {
        let file = make_tasks_file(vec![
            make_task("T-001", TaskStatus::InProgress),
            make_task("T-002", TaskStatus::Pending),
        ]);
        let tmp = setup_workspace(&file, "test", PlanLocation::Todo);
        let path = tmp.path().join("docs/plans/todo/test.json");
        cmd_done(tmp.path(), &path, "T-001").unwrap();

        let reloaded = task_model::load(&path).unwrap();
        assert_eq!(reloaded.tasks[0].status, TaskStatus::Done);
        assert!(reloaded.tasks[0].completed_at.is_some());
    }

    #[test]
    fn cmd_done_non_in_progress_returns_error() {
        let file = make_tasks_file(vec![make_task("T-001", TaskStatus::Pending)]);
        let tmp = setup_workspace(&file, "test", PlanLocation::Todo);
        let path = tmp.path().join("docs/plans/todo/test.json");
        let err = cmd_done(tmp.path(), &path, "T-001").unwrap_err();
        assert!(err.contains("expected 'in-progress'"), "got: {err}");
    }

    #[test]
    fn cmd_done_last_task_triggers_archive() {
        let file = make_tasks_file(vec![make_task("T-001", TaskStatus::InProgress)]);
        let tmp = setup_workspace(&file, "test", PlanLocation::Todo);
        let path = tmp.path().join("docs/plans/todo/test.json");
        cmd_done(tmp.path(), &path, "T-001").unwrap();

        // File should have moved to done/
        assert!(!path.exists(), "file should be moved from todo/");
        let done_path = tmp.path().join("docs/plans/done/test.json");
        assert!(done_path.exists(), "file should be in done/");
    }

    #[test]
    fn find_next_task_returns_first_unblocked_pending() {
        let mut t2 = make_task("T-002", TaskStatus::Pending);
        t2.depends_on = vec!["T-001".to_string()];
        let file = make_tasks_file(vec![make_task("T-001", TaskStatus::Done), t2]);
        let tmp = setup_workspace(&file, "test", PlanLocation::Todo);
        let info = plan_info(&tmp, "test", PlanLocation::Todo);
        let next = find_next_task(&info).unwrap();
        assert!(next.is_some());
        assert_eq!(next.unwrap().id, "T-002");
    }

    #[test]
    fn find_next_task_all_blocked_returns_none() {
        let mut t1 = make_task("T-001", TaskStatus::Pending);
        t1.depends_on = vec!["T-002".to_string()];
        let mut t2 = make_task("T-002", TaskStatus::Pending);
        t2.depends_on = vec!["T-001".to_string()];
        let file = make_tasks_file(vec![t1, t2]);
        let tmp = setup_workspace(&file, "test", PlanLocation::Todo);
        let info = plan_info(&tmp, "test", PlanLocation::Todo);
        let next = find_next_task(&info).unwrap();
        assert!(next.is_none());
    }

    #[test]
    fn find_next_task_skips_done_tasks() {
        let file = make_tasks_file(vec![
            make_task("T-001", TaskStatus::Done),
            make_task("T-002", TaskStatus::Done),
        ]);
        let tmp = setup_workspace(&file, "test", PlanLocation::Todo);
        let info = plan_info(&tmp, "test", PlanLocation::Todo);
        let next = find_next_task(&info).unwrap();
        assert!(next.is_none());
    }

    #[test]
    fn find_next_task_skips_in_progress() {
        let file = make_tasks_file(vec![
            make_task("T-001", TaskStatus::InProgress),
            make_task("T-002", TaskStatus::Pending),
        ]);
        let tmp = setup_workspace(&file, "test", PlanLocation::Todo);
        let info = plan_info(&tmp, "test", PlanLocation::Todo);
        let next = find_next_task(&info).unwrap();
        assert!(next.is_some());
        assert_eq!(next.unwrap().id, "T-002");
    }

    #[test]
    fn build_done_confirmation_includes_post_plan_when_archived() {
        let task = make_task("T-001", TaskStatus::Done);
        let untested = vec!["plan-a".to_string()];
        let confirmation = build_done_confirmation(&task, true, &untested);
        let ppv = confirmation
            .get("post_plan_verification")
            .expect("should have post_plan_verification");
        assert_eq!(ppv["required"], true);
        assert_eq!(ppv["command"], "cargo xtask verify --post-plan");
        assert_eq!(ppv["mutants_due"], false);
        assert_eq!(
            ppv["plans_since_last_mutants"],
            serde_json::json!(["plan-a"])
        );
        assert!(ppv["message"]
            .as_str()
            .unwrap()
            .contains("post-plan verification"));
    }

    #[test]
    fn build_done_confirmation_mutants_due_at_threshold() {
        let task = make_task("T-001", TaskStatus::Done);
        let untested: Vec<String> = (1..=5).map(|i| format!("plan-{i}")).collect();
        let confirmation = build_done_confirmation(&task, true, &untested);
        let ppv = confirmation
            .get("post_plan_verification")
            .expect("should have post_plan_verification");
        assert_eq!(ppv["mutants_due"], true);
        assert_eq!(ppv["command"], "cargo xtask verify --post-plan --mutants");
        assert!(ppv["message"].as_str().unwrap().contains("mutants due"));
    }

    #[test]
    fn build_done_confirmation_mutants_not_due_below_threshold() {
        let task = make_task("T-001", TaskStatus::Done);
        let untested: Vec<String> = (1..=4).map(|i| format!("plan-{i}")).collect();
        let confirmation = build_done_confirmation(&task, true, &untested);
        let ppv = confirmation
            .get("post_plan_verification")
            .expect("should have post_plan_verification");
        assert_eq!(ppv["mutants_due"], false);
        assert_eq!(ppv["command"], "cargo xtask verify --post-plan");
    }

    #[test]
    fn build_done_confirmation_excludes_post_plan_when_not_archived() {
        let task = make_task("T-001", TaskStatus::Done);
        let confirmation = build_done_confirmation(&task, false, &[]);
        assert!(confirmation.get("post_plan_verification").is_none());
    }
}
