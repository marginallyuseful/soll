use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Serialize, Deserialize)]
pub struct TasksFile {
    #[serde(rename = "$schema", default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    pub tasks: Vec<Task>,
    pub phases: Vec<Phase>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub status: TaskStatus,
    pub depends_on: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked_by: Vec<String>,
    pub objective: String,
    pub context_files: Vec<String>,
    pub interface_contract: String,
    pub test_file: String,
    pub test_filter: String,
    pub verify_command: String,
    pub deliverables: Vec<String>,
    pub smart: SmartCriteria,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assignee: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SmartCriteria {
    pub specific: String,
    pub measurable: String,
    pub actionable: String,
    pub relevant: String,
    pub timebound: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TaskStatus {
    Pending,
    InProgress,
    Done,
    Blocked,
}

impl std::fmt::Display for TaskStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TaskStatus::Pending => write!(f, "pending"),
            TaskStatus::InProgress => write!(f, "in-progress"),
            TaskStatus::Done => write!(f, "done"),
            TaskStatus::Blocked => write!(f, "blocked"),
        }
    }
}

impl std::str::FromStr for TaskStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "pending" => Ok(TaskStatus::Pending),
            "in-progress" => Ok(TaskStatus::InProgress),
            "done" => Ok(TaskStatus::Done),
            "blocked" => Ok(TaskStatus::Blocked),
            _ => Err(format!("invalid status: {s}")),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Phase {
    pub id: u32,
    pub name: String,
    pub task_ids: Vec<String>,
}

/// Summary view of a task for list output.
#[derive(Debug, Serialize)]
pub struct TaskSummary {
    pub id: String,
    pub title: String,
    pub status: TaskStatus,
    pub depends_on: Vec<String>,
    pub blocked_by: Vec<String>,
}

// -- Plan directory layout --

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PlanLocation {
    Todo,
    Done,
}

#[derive(Debug, Clone)]
pub struct PlanInfo {
    pub name: String,
    pub location: PlanLocation,
    pub path: PathBuf,
}

pub fn plans_todo_dir(workspace_root: &Path) -> PathBuf {
    workspace_root.join("docs").join("plans").join("todo")
}

pub fn plans_done_dir(workspace_root: &Path) -> PathBuf {
    workspace_root.join("docs").join("plans").join("done")
}

pub fn all_tasks_done(tasks: &[Task]) -> bool {
    !tasks.is_empty() && tasks.iter().all(|t| t.status == TaskStatus::Done)
}

/// Resolve a plan by name, searching `docs/plans/todo/` first, then `docs/plans/done/`.
pub fn resolve_plan(workspace_root: &Path, name: &str) -> Result<PlanInfo, String> {
    let todo_path = plans_todo_dir(workspace_root).join(format!("{name}.json"));
    if todo_path.exists() {
        return Ok(PlanInfo {
            name: name.to_string(),
            location: PlanLocation::Todo,
            path: todo_path,
        });
    }

    let done_path = plans_done_dir(workspace_root).join(format!("{name}.json"));
    if done_path.exists() {
        return Ok(PlanInfo {
            name: name.to_string(),
            location: PlanLocation::Done,
            path: done_path,
        });
    }

    // Legacy fallback: check tasks/ directory
    let legacy_path = plan_file_path(workspace_root, name);
    if legacy_path.exists() {
        return Ok(PlanInfo {
            name: name.to_string(),
            location: PlanLocation::Todo,
            path: legacy_path,
        });
    }

    Err(format!(
        "plan '{name}' not found in docs/plans/todo/ or docs/plans/done/"
    ))
}

/// Resolve a plan that must be mutable (only in `docs/plans/todo/`).
/// Returns an error if the plan is archived in `docs/plans/done/`.
pub fn resolve_plan_mutable(workspace_root: &Path, name: &str) -> Result<PlanInfo, String> {
    let todo_path = plans_todo_dir(workspace_root).join(format!("{name}.json"));
    if todo_path.exists() {
        return Ok(PlanInfo {
            name: name.to_string(),
            location: PlanLocation::Todo,
            path: todo_path,
        });
    }

    // Legacy fallback: check tasks/ directory
    let legacy_path = plan_file_path(workspace_root, name);
    if legacy_path.exists() {
        return Ok(PlanInfo {
            name: name.to_string(),
            location: PlanLocation::Todo,
            path: legacy_path,
        });
    }

    let done_path = plans_done_dir(workspace_root).join(format!("{name}.json"));
    if done_path.exists() {
        return Err(format!(
            "plan '{name}' is archived in docs/plans/done/ and cannot be modified"
        ));
    }

    Err(format!("plan '{name}' not found in docs/plans/todo/"))
}

/// Move a file atomically to a destination directory (same filesystem rename).
pub fn atomic_move(src: &Path, dest_dir: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("failed to create directory {}: {e}", dest_dir.display()))?;
    let filename = src
        .file_name()
        .ok_or_else(|| format!("invalid source path: {}", src.display()))?;
    let dest = dest_dir.join(filename);
    fs::rename(src, &dest).map_err(|e| {
        format!(
            "failed to move {} to {}: {e}",
            src.display(),
            dest.display()
        )
    })?;
    Ok(dest)
}

/// Legacy path for migration support.
pub fn plan_file_path(workspace_root: &Path, plan: &str) -> PathBuf {
    workspace_root.join("tasks").join(format!("{plan}.json"))
}

pub fn load(path: &Path) -> Result<TasksFile, String> {
    let contents =
        fs::read_to_string(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    serde_json::from_str(&contents).map_err(|e| format!("failed to parse {}: {e}", path.display()))
}

pub fn save(path: &Path, file: &TasksFile) -> Result<(), String> {
    let json =
        soll_core::json::to_string_pretty(file).map_err(|e| format!("failed to serialize: {e}"))?;

    // Write to temp file then rename for atomicity.
    let dir = path.parent().ok_or("invalid path")?;
    let tmp = dir.join(".tasks.tmp.json");
    fs::write(&tmp, format!("{json}\n")).map_err(|e| format!("failed to write temp file: {e}"))?;
    fs::rename(&tmp, path).map_err(|e| format!("failed to rename temp file: {e}"))?;
    Ok(())
}

/// Compute blocked_by for each task from the inverse of depends_on.
pub fn compute_blocked_by(tasks: &mut [Task]) {
    // Build a map: task_id -> list of task IDs that depend on it.
    let mut inverse: HashMap<String, Vec<String>> = HashMap::new();
    for task in tasks.iter() {
        for dep in &task.depends_on {
            inverse
                .entry(dep.clone())
                .or_default()
                .push(task.id.clone());
        }
    }

    for task in tasks.iter_mut() {
        task.blocked_by = inverse.remove(&task.id).unwrap_or_default();
    }
}

pub fn find_task_index(tasks: &[Task], id: &str) -> Option<usize> {
    let id_upper = id.to_uppercase();
    tasks.iter().position(|t| t.id.to_uppercase() == id_upper)
}

/// Check if a task is unblocked: all depends_on entries that exist in the
/// current plan have status Done. Dependencies referencing tasks outside the
/// plan (cross-plan deps) are assumed satisfied — those plans are already
/// archived as done.
pub fn is_unblocked(task: &Task, tasks: &[Task]) -> bool {
    task.depends_on.iter().all(|dep_id| {
        match tasks.iter().find(|t| t.id == *dep_id) {
            Some(t) => t.status == TaskStatus::Done,
            None => true, // cross-plan dependency, assumed done
        }
    })
}

// -- Mutants watermark --
// Tracks when the last successful mutation testing run happened.
// Stored as an RFC 3339 timestamp in `docs/plans/.mutants-watermark`.
// Plans archived after this timestamp are "untested by mutants".

/// Path to the mutants watermark file.
pub fn mutants_watermark_path(workspace_root: &Path) -> PathBuf {
    workspace_root
        .join("docs")
        .join("plans")
        .join(".mutants-watermark")
}

/// Read the last mutation testing timestamp. Returns `None` if the file
/// is missing or malformed (meaning mutants have never been run).
pub fn read_mutants_watermark(workspace_root: &Path) -> Option<DateTime<Utc>> {
    fs::read_to_string(mutants_watermark_path(workspace_root))
        .ok()
        .and_then(|s| DateTime::parse_from_rfc3339(s.trim()).ok())
        .map(|dt| dt.with_timezone(&Utc))
}

/// Stamp the watermark with the current time (called after a successful mutants run).
pub fn stamp_mutants_watermark(workspace_root: &Path) -> Result<DateTime<Utc>, String> {
    let now = Utc::now();
    fs::write(
        mutants_watermark_path(workspace_root),
        format!("{}\n", now.to_rfc3339()),
    )
    .map_err(|e| format!("failed to write mutants watermark: {e}"))?;
    Ok(now)
}

/// Derives the archive time of a plan from its tasks' `completed_at` timestamps.
/// Returns the maximum `completed_at` across all tasks, or `None` if no task
/// has a completion timestamp.
pub fn plan_archived_at(file: &TasksFile) -> Option<DateTime<Utc>> {
    file.tasks.iter().filter_map(|t| t.completed_at).max()
}

/// Returns the names of plans in `docs/plans/done/` that were archived after
/// the mutants watermark. If no watermark exists, all done plans are returned.
pub fn plans_since_last_mutants(workspace_root: &Path) -> Result<Vec<String>, String> {
    let watermark = read_mutants_watermark(workspace_root);
    let done_dir = plans_done_dir(workspace_root);

    if !done_dir.exists() {
        return Ok(vec![]);
    }

    let mut untested = Vec::new();
    let entries = fs::read_dir(&done_dir)
        .map_err(|e| format!("failed to read {}: {e}", done_dir.display()))?;

    for entry in entries {
        let entry = entry.map_err(|e| format!("readdir error: {e}"))?;
        let path = entry.path();
        if path.extension().is_some_and(|ext| ext == "json") {
            let file = load(&path)?;
            let archived_at = plan_archived_at(&file);
            let after_watermark = match (watermark, archived_at) {
                (Some(wm), Some(at)) => at > wm,
                (None, _) => true,  // no watermark = never run = all untested
                (_, None) => false, // no timestamp on plan = can't determine, skip
            };
            if after_watermark {
                let name = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("unknown")
                    .to_string();
                untested.push(name);
            }
        }
    }

    untested.sort();
    Ok(untested)
}

/// Find the workspace root by walking up from CWD looking for a Cargo.toml with [workspace].
pub fn find_workspace_root() -> Result<PathBuf, String> {
    let mut dir = std::env::current_dir().map_err(|e| format!("cannot get cwd: {e}"))?;
    loop {
        let cargo_toml = dir.join("Cargo.toml");
        if cargo_toml.exists() {
            let contents = fs::read_to_string(&cargo_toml).unwrap_or_default();
            if contents.contains("[workspace]") {
                return Ok(dir);
            }
        }
        if !dir.pop() {
            return Err("could not find workspace root (no Cargo.toml with [workspace])".into());
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use tempfile::TempDir;

    /// Create a minimal valid Task with the given id and status.
    pub(crate) fn make_task(id: &str, status: TaskStatus) -> Task {
        Task {
            id: id.to_string(),
            title: format!("Task {id}"),
            status,
            depends_on: vec![],
            blocked_by: vec![],
            objective: "Test objective".to_string(),
            context_files: vec![],
            interface_contract: String::new(),
            test_file: String::new(),
            test_filter: String::new(),
            verify_command: String::new(),
            deliverables: vec![],
            smart: SmartCriteria {
                specific: String::new(),
                measurable: String::new(),
                actionable: String::new(),
                relevant: String::new(),
                timebound: String::new(),
            },
            notes: None,
            assignee: None,
            started_at: None,
            completed_at: None,
        }
    }

    /// Wrap tasks in a TasksFile with empty phases.
    pub(crate) fn make_tasks_file(tasks: Vec<Task>) -> TasksFile {
        TasksFile {
            schema: Some("../tasks.schema.json".to_string()),
            tasks,
            phases: vec![],
        }
    }

    /// Create a tempdir with the plan file written at the appropriate location.
    pub(crate) fn setup_workspace(file: &TasksFile, name: &str, loc: PlanLocation) -> TempDir {
        let tmp = TempDir::new().expect("failed to create tempdir");
        let dir = match loc {
            PlanLocation::Todo => tmp.path().join("docs").join("plans").join("todo"),
            PlanLocation::Done => tmp.path().join("docs").join("plans").join("done"),
        };
        fs::create_dir_all(&dir).expect("failed to create plan dir");
        let path = dir.join(format!("{name}.json"));
        save(&path, file).expect("failed to save fixture");
        tmp
    }

    #[test]
    fn make_task_helper_produces_valid_struct() {
        let task = make_task("T-001", TaskStatus::Pending);
        assert_eq!(task.id, "T-001");
        assert_eq!(task.status, TaskStatus::Pending);
        assert_eq!(task.title, "Task T-001");
        assert!(task.depends_on.is_empty());
        assert!(task.started_at.is_none());
        assert!(task.completed_at.is_none());
    }

    // -- TaskStatus Display / FromStr --

    #[test]
    fn task_status_display_round_trips() {
        let cases = vec![
            (TaskStatus::Pending, "pending"),
            (TaskStatus::InProgress, "in-progress"),
            (TaskStatus::Done, "done"),
            (TaskStatus::Blocked, "blocked"),
        ];
        for (status, expected_str) in cases {
            assert_eq!(status.to_string(), expected_str);
            let parsed: TaskStatus = expected_str.parse().unwrap();
            assert_eq!(parsed, status);
        }
    }

    #[test]
    fn task_status_from_str_rejects_invalid() {
        assert!("bogus".parse::<TaskStatus>().is_err());
    }

    // -- all_tasks_done --

    #[test]
    fn all_tasks_done_empty_is_false() {
        assert!(!all_tasks_done(&[]));
    }

    #[test]
    fn all_tasks_done_mixed_is_false() {
        let tasks = vec![
            make_task("T-001", TaskStatus::Done),
            make_task("T-002", TaskStatus::Pending),
        ];
        assert!(!all_tasks_done(&tasks));
    }

    #[test]
    fn all_tasks_done_all_done_is_true() {
        let tasks = vec![
            make_task("T-001", TaskStatus::Done),
            make_task("T-002", TaskStatus::Done),
        ];
        assert!(all_tasks_done(&tasks));
    }

    // -- compute_blocked_by --

    #[test]
    fn compute_blocked_by_inverts_depends_on() {
        let mut tasks = vec![make_task("T-001", TaskStatus::Done), {
            let mut t = make_task("T-002", TaskStatus::Pending);
            t.depends_on = vec!["T-001".to_string()];
            t
        }];
        compute_blocked_by(&mut tasks);
        assert_eq!(tasks[0].blocked_by, vec!["T-002".to_string()]);
        assert!(tasks[1].blocked_by.is_empty());
    }

    #[test]
    fn compute_blocked_by_clears_previous() {
        let mut tasks = vec![make_task("T-001", TaskStatus::Pending)];
        tasks[0].blocked_by = vec!["STALE".to_string()];
        compute_blocked_by(&mut tasks);
        assert!(tasks[0].blocked_by.is_empty());
    }

    // -- find_task_index --

    #[test]
    fn find_task_index_case_insensitive() {
        let tasks = vec![make_task("T-001", TaskStatus::Pending)];
        assert_eq!(find_task_index(&tasks, "t-001"), Some(0));
    }

    #[test]
    fn find_task_index_missing_returns_none() {
        let tasks = vec![make_task("T-001", TaskStatus::Pending)];
        assert_eq!(find_task_index(&tasks, "NONEXISTENT"), None);
    }

    // -- is_unblocked --

    #[test]
    fn is_unblocked_no_deps() {
        let tasks = vec![make_task("T-001", TaskStatus::Pending)];
        assert!(is_unblocked(&tasks[0], &tasks));
    }

    #[test]
    fn is_unblocked_deps_all_done() {
        let tasks = vec![make_task("T-001", TaskStatus::Done), {
            let mut t = make_task("T-002", TaskStatus::Pending);
            t.depends_on = vec!["T-001".to_string()];
            t
        }];
        assert!(is_unblocked(&tasks[1], &tasks));
    }

    #[test]
    fn is_unblocked_deps_not_done() {
        let tasks = vec![make_task("T-001", TaskStatus::Pending), {
            let mut t = make_task("T-002", TaskStatus::Pending);
            t.depends_on = vec!["T-001".to_string()];
            t
        }];
        assert!(!is_unblocked(&tasks[1], &tasks));
    }

    #[test]
    fn is_unblocked_cross_plan_dep_assumed_done() {
        let tasks = vec![{
            let mut t = make_task("T-001", TaskStatus::Pending);
            t.depends_on = vec!["CORE-005".to_string()];
            t
        }];
        assert!(is_unblocked(&tasks[0], &tasks));
    }

    // -- plan_file_path --

    #[test]
    fn plan_file_path_returns_legacy_location() {
        let root = Path::new("/workspace");
        let path = plan_file_path(root, "my-plan");
        assert_eq!(path, PathBuf::from("/workspace/tasks/my-plan.json"));
    }

    // -- load / save filesystem tests --

    #[test]
    fn load_valid_plan_parses_tasks() {
        let file = make_tasks_file(vec![
            make_task("T-001", TaskStatus::Pending),
            make_task("T-002", TaskStatus::Done),
        ]);
        let tmp = setup_workspace(&file, "test-plan", PlanLocation::Todo);
        let path = tmp.path().join("docs/plans/todo/test-plan.json");
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.tasks.len(), 2);
        assert_eq!(loaded.tasks[0].status, TaskStatus::Pending);
        assert_eq!(loaded.tasks[1].status, TaskStatus::Done);
    }

    #[test]
    fn load_missing_file_returns_error() {
        let err = load(Path::new("/nonexistent/plan.json")).unwrap_err();
        assert!(err.contains("failed to read"), "got: {err}");
    }

    #[test]
    fn load_malformed_json_returns_error() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("bad.json");
        fs::write(&path, "not json at all").unwrap();
        let err = load(&path).unwrap_err();
        assert!(err.contains("failed to parse"), "got: {err}");
    }

    #[test]
    fn save_and_load_round_trip() {
        let file = make_tasks_file(vec![make_task("T-001", TaskStatus::InProgress)]);
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("round-trip.json");
        save(&path, &file).unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.tasks.len(), 1);
        assert_eq!(loaded.tasks[0].id, "T-001");
        assert_eq!(loaded.tasks[0].status, TaskStatus::InProgress);
    }

    #[test]
    fn save_leaves_no_temp_file() {
        let file = make_tasks_file(vec![]);
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("clean.json");
        save(&path, &file).unwrap();
        let tmp_file = tmp.path().join(".tasks.tmp.json");
        assert!(!tmp_file.exists(), "temp file should be removed after save");
    }

    fn fully_populated_file() -> TasksFile {
        let mut first = make_task("T-001", TaskStatus::Done);
        first.notes = Some("note".to_string());
        first.assignee = Some("agent".to_string());
        first.started_at = Some(Utc::now());
        first.completed_at = Some(Utc::now());
        let mut second = make_task("T-002", TaskStatus::Pending);
        second.depends_on = vec!["T-001".to_string()];
        let mut file = make_tasks_file(vec![first, second]);
        file.phases = vec![Phase {
            id: 1,
            name: "Phase".to_string(),
            task_ids: vec!["T-001".to_string(), "T-002".to_string()],
        }];
        file
    }

    #[test]
    fn save_twice_writes_the_same_bytes() {
        let file = fully_populated_file();
        let tmp = TempDir::new().unwrap();
        let first = tmp.path().join("first.json");
        let second = tmp.path().join("second.json");

        save(&first, &file).unwrap();
        save(&second, &load(&first).unwrap()).unwrap();

        assert_eq!(fs::read(&first).unwrap(), fs::read(&second).unwrap());
    }

    #[test]
    fn save_writes_the_keys_of_each_object_in_sorted_order() {
        let file = fully_populated_file();
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("sorted.json");

        save(&path, &file).unwrap();

        let written = fs::read_to_string(&path).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&written).unwrap();
        let canonical = format!("{}\n", soll_core::json::to_string_pretty(&parsed).unwrap());
        assert_eq!(written, canonical);
        let position = |key: &str| written.find(key).unwrap();
        assert!(position("\"$schema\"") < position("\"phases\""));
        assert!(position("\"phases\"") < position("\"tasks\""));
    }

    fn committed_plan_paths() -> Vec<PathBuf> {
        let plans = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/plans");
        let mut paths = Vec::new();
        for dir in [plans.join("todo"), plans.join("done")] {
            for entry in fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.extension().is_some_and(|ext| ext == "json") {
                    paths.push(path);
                }
            }
        }
        paths.sort();
        paths
    }

    #[test]
    fn save_leaves_the_bytes_of_every_committed_plan_unchanged() {
        let paths = committed_plan_paths();
        assert!(!paths.is_empty(), "no plan files found in docs/plans");
        let tmp = TempDir::new().unwrap();
        let mut changed = Vec::new();
        for path in &paths {
            let name = path.file_name().unwrap();
            let copy = tmp.path().join(name);
            match load(path) {
                Ok(file) => save(&copy, &file).unwrap(),
                Err(err) => {
                    changed.push(format!("{}: {err}", path.display()));
                    continue;
                }
            }
            if fs::read(path).unwrap() != fs::read(&copy).unwrap() {
                changed.push(path.display().to_string());
            }
        }
        assert!(
            changed.is_empty(),
            "save(load(file)) changes {} of {} plan files:\n{}",
            changed.len(),
            paths.len(),
            changed.join("\n")
        );
    }

    // -- resolve_plan --

    #[test]
    fn resolve_plan_finds_todo_first() {
        let file = make_tasks_file(vec![make_task("T-001", TaskStatus::Pending)]);
        let tmp = setup_workspace(&file, "my-plan", PlanLocation::Todo);
        // Also put a copy in done/
        let done_dir = tmp.path().join("docs/plans/done");
        fs::create_dir_all(&done_dir).unwrap();
        save(&done_dir.join("my-plan.json"), &file).unwrap();

        let info = resolve_plan(tmp.path(), "my-plan").unwrap();
        assert_eq!(info.location, PlanLocation::Todo);
    }

    #[test]
    fn resolve_plan_falls_back_to_done() {
        let file = make_tasks_file(vec![make_task("T-001", TaskStatus::Done)]);
        let tmp = setup_workspace(&file, "archived", PlanLocation::Done);
        let info = resolve_plan(tmp.path(), "archived").unwrap();
        assert_eq!(info.location, PlanLocation::Done);
    }

    #[test]
    fn resolve_plan_not_found_returns_error() {
        let tmp = TempDir::new().unwrap();
        let err = resolve_plan(tmp.path(), "ghost").unwrap_err();
        assert!(err.contains("not found"), "got: {err}");
    }

    #[test]
    fn resolve_plan_mutable_rejects_done() {
        let file = make_tasks_file(vec![make_task("T-001", TaskStatus::Done)]);
        let tmp = setup_workspace(&file, "archived", PlanLocation::Done);
        let err = resolve_plan_mutable(tmp.path(), "archived").unwrap_err();
        assert!(err.contains("archived"), "got: {err}");
    }

    #[test]
    fn resolve_plan_mutable_finds_todo() {
        let file = make_tasks_file(vec![make_task("T-001", TaskStatus::Pending)]);
        let tmp = setup_workspace(&file, "active", PlanLocation::Todo);
        let info = resolve_plan_mutable(tmp.path(), "active").unwrap();
        assert_eq!(info.location, PlanLocation::Todo);
    }

    // -- mutants watermark --

    #[test]
    fn read_mutants_watermark_missing_file_returns_none() {
        let tmp = TempDir::new().unwrap();
        assert!(read_mutants_watermark(tmp.path()).is_none());
    }

    #[test]
    fn stamp_and_read_watermark_round_trips() {
        let tmp = TempDir::new().unwrap();
        fs::create_dir_all(tmp.path().join("docs/plans")).unwrap();
        let stamped = stamp_mutants_watermark(tmp.path()).unwrap();
        let read_back = read_mutants_watermark(tmp.path()).unwrap();
        // Timestamps should match to the second (rfc3339 serialization may truncate sub-second).
        assert!((stamped - read_back).num_seconds().abs() <= 1);
    }

    #[test]
    fn mutants_watermark_path_is_in_plans_dir() {
        let root = Path::new("/workspace");
        assert_eq!(
            mutants_watermark_path(root),
            PathBuf::from("/workspace/docs/plans/.mutants-watermark")
        );
    }

    #[test]
    fn plan_archived_at_returns_max_completed_at() {
        let mut t1 = make_task("T-001", TaskStatus::Done);
        t1.completed_at = Some(Utc::now() - chrono::Duration::hours(2));
        let mut t2 = make_task("T-002", TaskStatus::Done);
        let later = Utc::now();
        t2.completed_at = Some(later);
        let file = make_tasks_file(vec![t1, t2]);
        let archived = plan_archived_at(&file).unwrap();
        assert!((archived - later).num_seconds().abs() <= 1);
    }

    #[test]
    fn plan_archived_at_returns_none_when_no_completed_at() {
        let file = make_tasks_file(vec![make_task("T-001", TaskStatus::Pending)]);
        assert!(plan_archived_at(&file).is_none());
    }

    #[test]
    fn plans_since_last_mutants_no_watermark_returns_all_done() {
        let tmp = TempDir::new().unwrap();
        let done_dir = tmp.path().join("docs/plans/done");
        fs::create_dir_all(&done_dir).unwrap();
        // Create a done plan with completed_at
        let mut t = make_task("T-001", TaskStatus::Done);
        t.completed_at = Some(Utc::now());
        let file = make_tasks_file(vec![t]);
        save(&done_dir.join("plan-a.json"), &file).unwrap();

        let untested = plans_since_last_mutants(tmp.path()).unwrap();
        assert_eq!(untested, vec!["plan-a"]);
    }

    #[test]
    fn plans_since_last_mutants_filters_by_watermark() {
        let tmp = TempDir::new().unwrap();
        let done_dir = tmp.path().join("docs/plans/done");
        fs::create_dir_all(&done_dir).unwrap();

        // Plan archived before watermark
        let mut t_old = make_task("T-001", TaskStatus::Done);
        t_old.completed_at = Some(Utc::now() - chrono::Duration::hours(2));
        let old_file = make_tasks_file(vec![t_old]);
        save(&done_dir.join("old-plan.json"), &old_file).unwrap();

        // Stamp watermark
        fs::create_dir_all(tmp.path().join("docs/plans")).unwrap();
        stamp_mutants_watermark(tmp.path()).unwrap();

        // Plan archived after watermark
        let mut t_new = make_task("T-002", TaskStatus::Done);
        t_new.completed_at = Some(Utc::now() + chrono::Duration::hours(1));
        let new_file = make_tasks_file(vec![t_new]);
        save(&done_dir.join("new-plan.json"), &new_file).unwrap();

        let untested = plans_since_last_mutants(tmp.path()).unwrap();
        assert_eq!(untested, vec!["new-plan"]);
    }

    #[test]
    fn plans_since_last_mutants_excludes_plan_archived_at_watermark_time() {
        let tmp = TempDir::new().unwrap();
        let done_dir = tmp.path().join("docs/plans/done");
        fs::create_dir_all(&done_dir).unwrap();

        // Use a fixed timestamp for both watermark and plan.
        let fixed_time = Utc::now();

        // Write watermark with fixed time.
        let wm_path = tmp.path().join("docs/plans/.mutants-watermark");
        fs::write(&wm_path, format!("{}\n", fixed_time.to_rfc3339())).unwrap();

        // Plan archived at exactly the watermark time should NOT be included
        // (it was already tested in the mutants run that set the watermark).
        let mut t = make_task("T-001", TaskStatus::Done);
        t.completed_at = Some(fixed_time);
        let file = make_tasks_file(vec![t]);
        save(&done_dir.join("same-time.json"), &file).unwrap();

        let untested = plans_since_last_mutants(tmp.path()).unwrap();
        assert!(
            untested.is_empty(),
            "plan archived at exactly watermark time should be excluded, got: {untested:?}"
        );
    }

    #[test]
    fn plans_since_last_mutants_empty_done_dir_returns_empty() {
        let tmp = TempDir::new().unwrap();
        let done_dir = tmp.path().join("docs/plans/done");
        fs::create_dir_all(&done_dir).unwrap();
        let untested = plans_since_last_mutants(tmp.path()).unwrap();
        assert!(untested.is_empty());
    }

    #[test]
    fn plans_since_last_mutants_no_done_dir_returns_empty() {
        let tmp = TempDir::new().unwrap();
        let untested = plans_since_last_mutants(tmp.path()).unwrap();
        assert!(untested.is_empty());
    }

    // -- atomic_move --

    #[test]
    fn atomic_move_creates_dest_dir() {
        let tmp = TempDir::new().unwrap();
        let src = tmp.path().join("source.json");
        fs::write(&src, "{}").unwrap();
        let dest_dir = tmp.path().join("new/nested/dir");
        let result = atomic_move(&src, &dest_dir).unwrap();
        assert!(result.exists());
        assert!(!src.exists());
    }

    #[test]
    fn atomic_move_preserves_filename() {
        let tmp = TempDir::new().unwrap();
        let src = tmp.path().join("my-plan.json");
        fs::write(&src, "{}").unwrap();
        let dest_dir = tmp.path().join("dest");
        let result = atomic_move(&src, &dest_dir).unwrap();
        assert_eq!(result.file_name().unwrap(), "my-plan.json");
    }
}
