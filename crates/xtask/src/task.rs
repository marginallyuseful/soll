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
    /// Move a task backward in the lifecycle.
    ///
    /// Demotion paths:
    ///   in-progress -> pending      (clears started_at)
    ///   done        -> in-progress  (clears completed_at, refreshes started_at)
    ///   blocked     -> pending      (clears blocker note if present)
    ///   pending     -> error (already at the bottom)
    ///
    /// If demoting a `done` task in a plan that's been auto-archived to
    /// docs/plans/done/, the plan is automatically moved back to
    /// docs/plans/todo/ since it now has incomplete work.
    ///
    /// Use --reason to record why the demotion happened (appended to the
    /// task's `notes` field with a timestamp). Strongly recommended for
    /// auditability — backwards transitions are rare and worth a paper trail.
    Demote {
        id: String,
        #[arg(long)]
        reason: Option<String>,
    },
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
        TaskCommand::Demote { id, reason } => {
            let info = task_model::resolve_plan_mutable(&workspace_root, plan)?;
            cmd_demote(&workspace_root, &info, &id, reason.as_deref())
        }
    }
}

/// Demote a task to its previous lifecycle state.
///
/// Encodes the lifecycle transitions documented on `TaskCommand::Demote`.
/// When demoting a `done` task whose plan has been archived to
/// `docs/plans/done/`, the plan file is moved back to `docs/plans/todo/`
/// because it now has incomplete work — keeping `done/` semantically
/// meaningful ("every task complete").
///
/// `reason`, when provided, is appended to the task's `notes` field with
/// a timestamp prefix (`[demoted YYYY-MM-DD ...]`) so the audit trail
/// survives across sessions.
fn cmd_demote(
    workspace_root: &Path,
    info: &PlanInfo,
    id: &str,
    reason: Option<&str>,
) -> Result<(), String> {
    let mut file = task_model::load(&info.path)?;
    let idx = task_model::find_task_index(&file.tasks, id)
        .ok_or_else(|| format!("task not found: {id}"))?;

    let prev_status = file.tasks[idx].status.clone();
    let new_status = match prev_status {
        TaskStatus::Pending => {
            return Err(format!(
                "task {id} is already 'pending' — cannot demote further"
            ));
        }
        TaskStatus::InProgress => TaskStatus::Pending,
        TaskStatus::Blocked => TaskStatus::Pending,
        TaskStatus::Done => TaskStatus::InProgress,
    };

    // Apply the new state, clearing or refreshing timestamps appropriately.
    file.tasks[idx].status = new_status.clone();
    match new_status {
        TaskStatus::Pending => {
            file.tasks[idx].started_at = None;
            file.tasks[idx].completed_at = None;
        }
        TaskStatus::InProgress => {
            // Demote done -> in-progress: clear completed_at, refresh started_at
            // so the new "start" of work is timestamped from the demotion.
            file.tasks[idx].completed_at = None;
            file.tasks[idx].started_at = Some(Utc::now());
        }
        _ => {}
    }

    if let Some(text) = reason {
        let stamp = Utc::now().format("%Y-%m-%d %H:%M UTC").to_string();
        let note = format!("[demoted {stamp}] {text}");
        file.tasks[idx].notes = match file.tasks[idx].notes.take() {
            Some(existing) if !existing.is_empty() => Some(format!("{existing}\n{note}")),
            _ => Some(note),
        };
    }

    // If the plan was archived (all done) and we're now demoting a done
    // task, the plan no longer satisfies "all tasks done". Move it back
    // to todo/ so plan-status, plan list, and the rest of the pipeline
    // see it as in-progress work.
    let unarchived = info.location == PlanLocation::Done;
    let final_path = if unarchived {
        let todo_dir = task_model::plans_todo_dir(workspace_root);
        // Save first (so the new content lands), then move.
        task_model::save(&info.path, &file)?;
        task_model::atomic_move(&info.path, &todo_dir)?
    } else {
        task_model::save(&info.path, &file)?;
        info.path.clone()
    };

    let confirmation = serde_json::json!({
        "action": "demoted",
        "id": file.tasks[idx].id,
        "title": file.tasks[idx].title,
        "from": prev_status.to_string(),
        "to": new_status.to_string(),
        "unarchived": unarchived,
        "plan_path": final_path,
        "reason": reason,
    });
    println!(
        "{}",
        soll_core::json::to_string_pretty(&confirmation).unwrap()
    );
    Ok(())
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
    println!("{}", soll_core::json::to_string_pretty(&output).unwrap());
    Ok(())
}

fn cmd_show(path: &Path, id: &str) -> Result<(), String> {
    let mut file = task_model::load(path)?;
    task_model::compute_blocked_by(&mut file.tasks);

    let idx = task_model::find_task_index(&file.tasks, id)
        .ok_or_else(|| format!("task not found: {id}"))?;

    println!(
        "{}",
        soll_core::json::to_string_pretty(&file.tasks[idx]).unwrap()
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
    println!(
        "{}",
        soll_core::json::to_string_pretty(&confirmation).unwrap()
    );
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
    println!(
        "{}",
        soll_core::json::to_string_pretty(&confirmation).unwrap()
    );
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
            println!("{}", soll_core::json::to_string_pretty(&task).unwrap());
        }
        None => {
            let archived = info.location == PlanLocation::Done;
            println!(
                "{}",
                soll_core::json::to_string_pretty(&serde_json::json!({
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

    // ── demote tests ────────────────────────────────────────────────────────────────

    fn make_in_progress_task(id: &str) -> task_model::Task {
        let mut t = make_task(id, TaskStatus::InProgress);
        t.started_at = Some(Utc::now());
        t
    }

    fn make_done_task(id: &str) -> task_model::Task {
        let mut t = make_task(id, TaskStatus::Done);
        t.started_at = Some(Utc::now());
        t.completed_at = Some(Utc::now());
        t
    }

    #[test]
    fn cmd_demote_in_progress_to_pending_clears_started_at() {
        let file = make_tasks_file(vec![make_in_progress_task("T-001")]);
        let tmp = setup_workspace(&file, "p", PlanLocation::Todo);
        let info = plan_info(&tmp, "p", PlanLocation::Todo);
        cmd_demote(tmp.path(), &info, "T-001", None).unwrap();
        let reloaded = task_model::load(&info.path).unwrap();
        assert_eq!(reloaded.tasks[0].status, TaskStatus::Pending);
        assert!(reloaded.tasks[0].started_at.is_none());
        assert!(reloaded.tasks[0].completed_at.is_none());
    }

    #[test]
    fn cmd_demote_done_to_in_progress_refreshes_started_at() {
        let file = make_tasks_file(vec![make_done_task("T-001")]);
        let tmp = setup_workspace(&file, "p", PlanLocation::Todo);
        let info = plan_info(&tmp, "p", PlanLocation::Todo);
        cmd_demote(tmp.path(), &info, "T-001", None).unwrap();
        let reloaded = task_model::load(&info.path).unwrap();
        assert_eq!(reloaded.tasks[0].status, TaskStatus::InProgress);
        assert!(reloaded.tasks[0].started_at.is_some());
        assert!(reloaded.tasks[0].completed_at.is_none());
    }

    #[test]
    fn cmd_demote_blocked_to_pending() {
        let file = make_tasks_file(vec![make_task("T-001", TaskStatus::Blocked)]);
        let tmp = setup_workspace(&file, "p", PlanLocation::Todo);
        let info = plan_info(&tmp, "p", PlanLocation::Todo);
        cmd_demote(tmp.path(), &info, "T-001", None).unwrap();
        let reloaded = task_model::load(&info.path).unwrap();
        assert_eq!(reloaded.tasks[0].status, TaskStatus::Pending);
    }

    #[test]
    fn cmd_demote_pending_returns_error() {
        let file = make_tasks_file(vec![make_task("T-001", TaskStatus::Pending)]);
        let tmp = setup_workspace(&file, "p", PlanLocation::Todo);
        let info = plan_info(&tmp, "p", PlanLocation::Todo);
        let result = cmd_demote(tmp.path(), &info, "T-001", None);
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("already 'pending'"));
    }

    #[test]
    fn cmd_demote_with_reason_appends_to_notes() {
        let file = make_tasks_file(vec![make_in_progress_task("T-001")]);
        let tmp = setup_workspace(&file, "p", PlanLocation::Todo);
        let info = plan_info(&tmp, "p", PlanLocation::Todo);
        cmd_demote(tmp.path(), &info, "T-001", Some("spec was wrong")).unwrap();
        let reloaded = task_model::load(&info.path).unwrap();
        let notes = reloaded.tasks[0].notes.as_ref().unwrap();
        assert!(notes.starts_with("[demoted "));
        assert!(notes.contains("spec was wrong"));
    }

    #[test]
    fn cmd_demote_with_reason_preserves_existing_notes() {
        let mut t = make_in_progress_task("T-001");
        t.notes = Some("earlier note".to_string());
        let file = make_tasks_file(vec![t]);
        let tmp = setup_workspace(&file, "p", PlanLocation::Todo);
        let info = plan_info(&tmp, "p", PlanLocation::Todo);
        cmd_demote(tmp.path(), &info, "T-001", Some("new reason")).unwrap();
        let reloaded = task_model::load(&info.path).unwrap();
        let notes = reloaded.tasks[0].notes.as_ref().unwrap();
        assert!(notes.starts_with("earlier note\n[demoted "));
        assert!(notes.contains("new reason"));
    }

    #[test]
    fn cmd_demote_unarchives_plan_from_done_back_to_todo() {
        let file = make_tasks_file(vec![make_done_task("T-001")]);
        let tmp = setup_workspace(&file, "p", PlanLocation::Done);
        let info = plan_info(&tmp, "p", PlanLocation::Done);
        assert!(info.path.exists());
        cmd_demote(tmp.path(), &info, "T-001", None).unwrap();

        // Plan should now be in todo/, not done/.
        let todo_path = tmp.path().join("docs/plans/todo/p.json");
        let done_path = tmp.path().join("docs/plans/done/p.json");
        assert!(
            todo_path.exists(),
            "plan should be in todo/ after unarchive"
        );
        assert!(
            !done_path.exists(),
            "plan should no longer be in done/ after unarchive"
        );

        let reloaded = task_model::load(&todo_path).unwrap();
        assert_eq!(reloaded.tasks[0].status, TaskStatus::InProgress);
    }

    #[test]
    fn cmd_demote_unknown_task_returns_error() {
        let file = make_tasks_file(vec![make_task("T-001", TaskStatus::Pending)]);
        let tmp = setup_workspace(&file, "p", PlanLocation::Todo);
        let info = plan_info(&tmp, "p", PlanLocation::Todo);
        let result = cmd_demote(tmp.path(), &info, "T-999", None);
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("task not found"));
    }
}
