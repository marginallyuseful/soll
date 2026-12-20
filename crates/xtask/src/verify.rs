use crate::task_model;
use clap::Args;
use serde::Serialize;
use std::process::{Command, Stdio};
use std::time::Instant;

#[derive(Args)]
pub struct VerifyArgs {
    /// Filter expression for cargo nextest (e.g. "parser::tests")
    #[arg(long)]
    pub filter: Option<String>,

    /// Run cargo-mutants after the standard pipeline
    #[arg(long)]
    pub mutants: bool,

    /// Run post-plan verification: OSS integration tests
    #[arg(long)]
    pub post_plan: bool,

    /// Run only tests in crates affected by uncommitted changes.
    ///
    /// Uses `soll affected --base HEAD` to compute the affected set,
    /// maps affected files to their owning Cargo crate, and scopes
    /// `cargo nextest run` to only those packages. Falls back to the full
    /// suite if soll is unavailable or fails.
    #[arg(long, conflicts_with = "filter")]
    pub affected: bool,

    /// Emit a single JSON envelope with per-step results to stdout.
    ///
    /// Captures stdout/stderr of every step instead of streaming them.
    /// Brief progress notes still go to stderr so long runs aren't silent.
    /// In JSON mode, every step in a lane runs even if a previous step
    /// failed (within-lane fail-fast still applies; cross-lane is parallel
    /// like the default mode). Designed for agents and CI consumers that
    /// want structured failure data.
    #[arg(long)]
    pub json: bool,
}

/// Result of executing a single verification step. Serialized as part of
/// the `--json` envelope. `stdout`/`stderr` are captured verbatim from the
/// child process; `duration_ms` is wall-clock time.
#[derive(Debug, Clone, Serialize)]
pub struct StepOutcome {
    pub label: String,
    pub args: Vec<String>,
    pub ok: bool,
    /// Process exit code, or `null` if the process was killed by a signal.
    pub exit_code: Option<i32>,
    pub duration_ms: u128,
    pub stdout: String,
    pub stderr: String,
}

/// A step that was queued but never started, typically because a prior
/// step in the same lane failed (within-lane fail-fast).
#[derive(Debug, Clone, Serialize)]
pub struct SkippedStep {
    pub label: String,
    pub args: Vec<String>,
    pub reason: String,
}

/// Top-level JSON envelope emitted by `cargo xtask verify --json`.
///
/// Stable shape consumers can rely on:
/// - `ok` is true iff every executed step succeeded *and* no steps were
///   skipped due to upstream failure.
/// - `steps` preserves execution order within each lane; cross-lane order
///   is undefined (cargo and bun lanes run in parallel).
/// - `skipped` is empty unless one or more steps bailed out.
#[derive(Debug, Clone, Serialize)]
pub struct VerifyEnvelope {
    pub ok: bool,
    pub duration_ms: u128,
    pub steps: Vec<StepOutcome>,
    pub skipped: Vec<SkippedStep>,
}

impl VerifyEnvelope {
    /// Build an envelope from collected outcomes, deriving `ok` from the
    /// step results. Pure function for testability.
    pub fn from_parts(
        steps: Vec<StepOutcome>,
        skipped: Vec<SkippedStep>,
        duration_ms: u128,
    ) -> Self {
        let ok = skipped.is_empty() && steps.iter().all(|s| s.ok);
        Self {
            ok,
            duration_ms,
            steps,
            skipped,
        }
    }
}

#[derive(Debug, PartialEq, Clone)]
struct VerifyStep {
    label: String,
    args: Vec<String>,
}

/// The resolved affected-set scope for the nextest step.
///
/// Produced by `run()` from the `--affected` flag and passed to
/// `build_verify_steps` to determine the nextest filtering strategy.
enum AffectedScope {
    /// No affected-set computation — run the full suite.
    None,
    /// File-level: use a nextest `-E` filter expression.
    Filter(String),
    /// Crate-level: scope to these packages via `-p`.
    Packages(Vec<String>),
}

/// Builds the ordered list of verification steps based on flags.
///
/// When `affected` is `Filter(expr)`, the nextest step uses `-E '<expr>'`.
/// When `affected` is `Packages(non-empty)`, the nextest step uses `-p` flags.
/// When `affected` is `Packages(empty)`, the nextest step is skipped.
/// When `affected` is `None`, the full suite runs.
///
/// Returns `Err` if `--post-plan` and `--filter` are both set, or if
/// `--filter` and `affected` are both provided.
fn build_verify_steps(
    filter: Option<&str>,
    mutants: bool,
    post_plan: bool,
    affected: &AffectedScope,
) -> Result<Vec<VerifyStep>, String> {
    if filter.is_some() && !matches!(affected, AffectedScope::None) {
        return Err("--filter and --affected are incompatible".to_string());
    }

    let mut steps = vec![
        VerifyStep {
            label: "cargo fmt --check".to_string(),
            args: vec!["cargo".into(), "fmt".into(), "--check".into()],
        },
        VerifyStep {
            label: "cargo clippy --workspace --all-targets -- -D warnings".to_string(),
            args: vec![
                "cargo".into(),
                "clippy".into(),
                "--workspace".into(),
                "--all-targets".into(),
                "--".into(),
                "-D".into(),
                "warnings".into(),
            ],
        },
    ];

    match (filter, affected) {
        (Some(f), AffectedScope::None) => {
            let expr = format!("test({f})");
            steps.push(VerifyStep {
                label: format!("cargo nextest run -E '{expr}'"),
                args: vec![
                    "cargo".into(),
                    "nextest".into(),
                    "run".into(),
                    "--no-tests=pass".into(),
                    "-E".into(),
                    expr,
                ],
            });
        }
        (None, AffectedScope::Filter(expr)) => {
            steps.push(VerifyStep {
                label: format!("cargo nextest run -E '{expr}'"),
                args: vec![
                    "cargo".into(),
                    "nextest".into(),
                    "run".into(),
                    "--no-tests=pass".into(),
                    "-E".into(),
                    expr.clone(),
                ],
            });
        }
        (None, AffectedScope::Packages(packages)) if packages.is_empty() => {
            // No affected crates — skip nextest entirely.
        }
        (None, AffectedScope::Packages(packages)) => {
            let pkg_display = packages.join(" -p ");
            steps.push(VerifyStep {
                label: format!("cargo nextest run -p {pkg_display}"),
                args: {
                    let mut args = vec![
                        "cargo".into(),
                        "nextest".into(),
                        "run".into(),
                        "--no-tests=pass".into(),
                    ];
                    for pkg in packages {
                        args.push("-p".into());
                        args.push(pkg.clone());
                    }
                    args
                },
            });
        }
        (None, AffectedScope::None) => {
            steps.push(VerifyStep {
                label: "cargo nextest run".to_string(),
                args: vec![
                    "cargo".into(),
                    "nextest".into(),
                    "run".into(),
                    "--no-tests=pass".into(),
                ],
            });
        }
        // filter + affected already rejected above
        _ => unreachable!(),
    }

    // JS/TS formatting check — catches oxfmt issues the same way cargo fmt
    // catches Rust issues. Runs in the bun parallel group.
    steps.push(VerifyStep {
        label: "bun run format:check".to_string(),
        args: vec!["bun".into(), "run".into(), "format:check".into()],
    });

    // Workspace package checks: build, typecheck, test.
    // Mirrors the CI check-packages job so local verify catches the same issues.
    for action in ["build", "typecheck", "test"] {
        steps.push(VerifyStep {
            label: format!("bun run --filter './packages/*' {action}"),
            args: vec![
                "bun".into(),
                "run".into(),
                "--filter".into(),
                "./packages/*".into(),
                action.into(),
            ],
        });
    }

    if mutants {
        steps.push(VerifyStep {
            label: "cargo mutants --test-tool=nextest".to_string(),
            args: vec![
                "cargo".into(),
                "mutants".into(),
                "--test-tool=nextest".into(),
            ],
        });
    }

    if post_plan {
        let mut args = vec![
            "cargo".into(),
            "nextest".into(),
            "run".into(),
            "-p".into(),
            "integration-tests".into(),
            "--run-ignored=all".into(),
        ];
        let mut label = "cargo nextest run -p integration-tests --run-ignored=all".to_string();
        if let Some(f) = filter {
            let expr = format!("test({f})");
            label = format!("{label} --no-tests=pass -E '{expr}'");
            args.push("--no-tests=pass".into());
            args.push("-E".into());
            args.push(expr);
        }
        steps.push(VerifyStep { label, args });

        // Verify generated files are up-to-date after post-plan runs.
        // Uses --release to match the affected module's soll invocation
        // and benefit from the cached release binary.
        steps.push(VerifyStep {
            label: "soll check generated --strict".to_string(),
            args: vec![
                "cargo".into(),
                "run".into(),
                "--release".into(),
                "--bin".into(),
                "soll".into(),
                "--".into(),
                "check".into(),
                "generated".into(),
                "--strict".into(),
            ],
        });
    }

    Ok(steps)
}

pub fn run(args: VerifyArgs) -> Result<(), String> {
    if args.json {
        return run_json(args);
    }
    let affected = if args.affected {
        match crate::affected::compute_affected_targets() {
            Ok(crate::affected::AffectedTargets::FilterExpression(expr)) => {
                eprintln!("--- soll: file-level filter: {expr} ---");
                AffectedScope::Filter(expr)
            }
            Ok(crate::affected::AffectedTargets::Packages(packages)) => {
                if packages.is_empty() {
                    eprintln!("--- soll: no affected crates, skipping nextest ---");
                } else {
                    eprintln!(
                        "--- soll: {} affected crate(s): {} ---",
                        packages.len(),
                        packages.join(", ")
                    );
                }
                AffectedScope::Packages(packages)
            }
            Err(e) => {
                eprintln!("--- warning: soll affected failed: {e}, falling back to full suite ---");
                AffectedScope::None
            }
        }
    } else {
        AffectedScope::None
    };

    let steps = build_verify_steps(
        args.filter.as_deref(),
        args.mutants,
        args.post_plan,
        &affected,
    )?;

    // Partition into cargo (sequential) and bun (parallel) steps.
    // Bun steps are independent of cargo steps so they run concurrently.
    let (bun_steps, cargo_steps): (Vec<_>, Vec<_>) = steps
        .iter()
        .partition(|s| s.args.first().is_some_and(|a| a == "bun"));

    // Spawn bun steps as a background chain.
    let bun_handle = if !bun_steps.is_empty() {
        Some(std::thread::spawn({
            let bun_steps: Vec<VerifyStep> = bun_steps.into_iter().cloned().collect();
            move || -> Result<(), String> {
                for step in &bun_steps {
                    run_step(&step.label, &step.args)?;
                }
                Ok(())
            }
        }))
    } else {
        None
    };

    // Run cargo steps sequentially on the main thread.
    for step in &cargo_steps {
        run_step(&step.label, &step.args)?;
    }

    // Wait for bun steps to finish.
    if let Some(handle) = bun_handle {
        handle
            .join()
            .map_err(|_| "bun verification thread panicked".to_string())??;
    }

    // Stamp the mutants watermark after a successful mutants run.
    if args.mutants {
        if let Ok(workspace_root) = task_model::find_workspace_root() {
            let ts = task_model::stamp_mutants_watermark(&workspace_root)?;
            eprintln!("--- mutants watermark stamped: {ts} ---");
        }
    }

    Ok(())
}

fn run_step(label: &str, args: &[String]) -> Result<(), String> {
    eprintln!("--- {label} ---");
    let status = Command::new(&args[0])
        .args(&args[1..])
        .status()
        .map_err(|e| format!("failed to run '{label}': {e}"))?;

    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "'{label}' failed with exit code {}",
            status.code().unwrap_or(-1)
        ))
    }
}

/// Execute a step, capturing stdout/stderr instead of streaming them.
///
/// Used by `--json` mode so per-step output is included in the envelope.
/// A short progress note (`--- label ---`) is still written to stderr so
/// long runs show liveness in interactive terminals.
fn run_step_capture(label: &str, args: &[String]) -> StepOutcome {
    eprintln!("--- {label} ---");
    let started = Instant::now();
    let result = Command::new(&args[0])
        .args(&args[1..])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output();
    let duration_ms = started.elapsed().as_millis();

    match result {
        Ok(output) => StepOutcome {
            label: label.to_string(),
            args: args.to_vec(),
            ok: output.status.success(),
            exit_code: output.status.code(),
            duration_ms,
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        },
        Err(e) => StepOutcome {
            label: label.to_string(),
            args: args.to_vec(),
            ok: false,
            exit_code: None,
            duration_ms,
            stdout: String::new(),
            stderr: format!("failed to spawn process: {e}"),
        },
    }
}

/// Run a lane (cargo or bun) of steps with within-lane fail-fast,
/// returning every step's outcome and any steps that were skipped because
/// an earlier step in the lane failed.
fn run_lane_capture(steps: &[VerifyStep]) -> (Vec<StepOutcome>, Vec<SkippedStep>) {
    let mut outcomes: Vec<StepOutcome> = Vec::with_capacity(steps.len());
    let mut skipped: Vec<SkippedStep> = Vec::new();
    let mut bailed = false;
    for step in steps {
        if bailed {
            skipped.push(SkippedStep {
                label: step.label.clone(),
                args: step.args.clone(),
                reason: "previous step in lane failed".to_string(),
            });
            continue;
        }
        let outcome = run_step_capture(&step.label, &step.args);
        if !outcome.ok {
            bailed = true;
        }
        outcomes.push(outcome);
    }
    (outcomes, skipped)
}

/// JSON-mode entry point. Mirrors `run`'s lane partitioning but captures
/// every step's output and emits a single `VerifyEnvelope` to stdout.
/// Returns Err only when arg validation fails; an envelope with `ok:false`
/// is the success signal that *we ran* — the consumer reads `ok` to know
/// whether the verify itself passed.
fn run_json(args: VerifyArgs) -> Result<(), String> {
    let started = Instant::now();

    let affected = if args.affected {
        match crate::affected::compute_affected_targets() {
            Ok(crate::affected::AffectedTargets::FilterExpression(expr)) => {
                eprintln!("--- soll: file-level filter: {expr} ---");
                AffectedScope::Filter(expr)
            }
            Ok(crate::affected::AffectedTargets::Packages(packages)) => {
                if packages.is_empty() {
                    eprintln!("--- soll: no affected crates, skipping nextest ---");
                } else {
                    eprintln!(
                        "--- soll: {} affected crate(s): {} ---",
                        packages.len(),
                        packages.join(", ")
                    );
                }
                AffectedScope::Packages(packages)
            }
            Err(e) => {
                eprintln!("--- warning: soll affected failed: {e}, falling back to full suite ---");
                AffectedScope::None
            }
        }
    } else {
        AffectedScope::None
    };

    let steps = build_verify_steps(
        args.filter.as_deref(),
        args.mutants,
        args.post_plan,
        &affected,
    )?;

    let (bun_steps, cargo_steps): (Vec<_>, Vec<_>) = steps
        .iter()
        .partition(|s| s.args.first().is_some_and(|a| a == "bun"));
    let bun_steps: Vec<VerifyStep> = bun_steps.into_iter().cloned().collect();
    let cargo_steps: Vec<VerifyStep> = cargo_steps.into_iter().cloned().collect();

    let bun_handle = if !bun_steps.is_empty() {
        Some(std::thread::spawn(
            move || -> (Vec<StepOutcome>, Vec<SkippedStep>) { run_lane_capture(&bun_steps) },
        ))
    } else {
        None
    };

    let (cargo_outcomes, cargo_skipped) = run_lane_capture(&cargo_steps);

    let (bun_outcomes, bun_skipped) = match bun_handle {
        Some(h) => h
            .join()
            .map_err(|_| "bun verification thread panicked".to_string())?,
        None => (Vec::new(), Vec::new()),
    };

    let mut all_outcomes = cargo_outcomes;
    all_outcomes.extend(bun_outcomes);
    let mut all_skipped = cargo_skipped;
    all_skipped.extend(bun_skipped);

    if args.mutants && all_outcomes.iter().all(|o| o.ok) && all_skipped.is_empty() {
        if let Ok(workspace_root) = task_model::find_workspace_root() {
            let ts = task_model::stamp_mutants_watermark(&workspace_root)?;
            eprintln!("--- mutants watermark stamped: {ts} ---");
        }
    }

    let envelope =
        VerifyEnvelope::from_parts(all_outcomes, all_skipped, started.elapsed().as_millis());
    let json = soll_core::json::to_string_pretty(&envelope)
        .map_err(|e| format!("failed to serialize verify envelope: {e}"))?;
    println!("{json}");

    if envelope.ok {
        Ok(())
    } else {
        // Non-zero exit even though we successfully *ran*, so callers
        // (CI, agents) can also branch on exit code without parsing JSON.
        Err("one or more verify steps failed (see JSON envelope on stdout)".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none() -> AffectedScope {
        AffectedScope::None
    }
    fn pkgs(names: &[&str]) -> AffectedScope {
        AffectedScope::Packages(names.iter().map(|s| s.to_string()).collect())
    }
    fn filter(expr: &str) -> AffectedScope {
        AffectedScope::Filter(expr.to_string())
    }

    #[test]
    fn verify_steps_without_filter_has_seven_steps() {
        let steps = build_verify_steps(None, false, false, &none()).unwrap();
        assert_eq!(steps.len(), 7);
    }

    #[test]
    fn clippy_step_lints_all_targets_of_the_workspace() {
        let steps = build_verify_steps(None, false, false, &none()).unwrap();
        assert_eq!(
            steps[1].args,
            vec![
                "cargo",
                "clippy",
                "--workspace",
                "--all-targets",
                "--",
                "-D",
                "warnings"
            ]
        );
    }

    #[test]
    fn verify_steps_order_is_fmt_clippy_nextest() {
        let steps = build_verify_steps(None, false, false, &none()).unwrap();
        assert!(steps[0].label.contains("fmt"), "first step should be fmt");
        assert!(
            steps[1].label.contains("clippy"),
            "second step should be clippy"
        );
        assert!(
            steps[2].label.contains("nextest"),
            "third step should be nextest"
        );
    }

    #[test]
    fn verify_steps_without_filter_runs_full_nextest() {
        let steps = build_verify_steps(None, false, false, &none()).unwrap();
        let last = &steps[2];
        assert_eq!(
            last.args,
            vec!["cargo", "nextest", "run", "--no-tests=pass"]
        );
    }

    #[test]
    fn verify_steps_with_filter_produces_test_expression() {
        let steps = build_verify_steps(Some("parser::tests"), false, false, &none()).unwrap();
        let last = &steps[2];
        assert!(last.args.contains(&"-E".to_string()));
        assert!(last.args.contains(&"test(parser::tests)".to_string()));
    }

    #[test]
    fn verify_steps_with_mutants_appends_mutants_step() {
        let steps = build_verify_steps(None, true, false, &none()).unwrap();
        assert_eq!(steps.len(), 8);
        assert!(steps[7].label.contains("mutants"));
        assert!(steps[7].args.contains(&"--test-tool=nextest".to_string()));
    }

    #[test]
    fn verify_steps_without_mutants_has_no_mutants_step() {
        let steps = build_verify_steps(None, false, false, &none()).unwrap();
        assert!(steps.iter().all(|s| !s.label.contains("mutants")));
    }

    #[test]
    fn verify_step_labels_are_human_readable() {
        let steps = build_verify_steps(None, false, false, &none()).unwrap();
        for step in &steps {
            assert!(
                !step.label.is_empty(),
                "each step should have a non-empty label"
            );
            assert!(
                step.label.contains("cargo") || step.label.contains("bun"),
                "labels should describe cargo or bun commands"
            );
        }
    }

    #[test]
    fn verify_steps_post_plan_appends_integration_and_generated_check() {
        let steps = build_verify_steps(None, false, true, &none()).unwrap();
        assert_eq!(
            steps.len(),
            9,
            "post_plan should add integration step and generated check"
        );
        let labels: Vec<&str> = steps.iter().map(|s| s.label.as_str()).collect();
        assert!(labels.iter().any(|l| l.contains("integration-tests")));
        assert!(labels
            .iter()
            .any(|l| l.contains("soll check generated --strict")));
    }

    #[test]
    fn verify_steps_post_plan_integration_step_targets_correct_package() {
        let steps = build_verify_steps(None, false, true, &none()).unwrap();
        let integration_step = steps
            .iter()
            .find(|s| s.label.contains("integration-tests"))
            .unwrap();
        assert!(integration_step.args.contains(&"-p".to_string()));
        assert!(integration_step
            .args
            .contains(&"integration-tests".to_string()));
        assert!(integration_step
            .args
            .contains(&"--run-ignored=all".to_string()));
    }

    #[test]
    fn verify_steps_post_plan_has_no_mutants_step() {
        let steps = build_verify_steps(None, false, true, &none()).unwrap();
        assert!(steps.iter().all(|s| !s.label.contains("mutants")));
    }

    #[test]
    fn verify_steps_post_plan_with_mutants_flag_has_one_mutant_step() {
        let steps = build_verify_steps(None, true, true, &none()).unwrap();
        let mutant_steps: Vec<&VerifyStep> = steps
            .iter()
            .filter(|s| s.label.contains("mutants"))
            .collect();
        assert_eq!(mutant_steps.len(), 1);
    }

    #[test]
    fn verify_steps_post_plan_with_filter_applies_filter_to_integration() {
        let steps = build_verify_steps(Some("resolver::tests"), false, true, &none()).unwrap();
        let integration = steps
            .iter()
            .find(|s| s.label.contains("integration-tests"))
            .expect("should have integration step");
        assert!(integration.args.contains(&"-E".to_string()));
        assert!(
            integration
                .args
                .contains(&"test(resolver::tests)".to_string()),
            "integration step should use the same filter expression"
        );
    }

    #[test]
    fn verify_steps_post_plan_with_filter_allows_zero_matches() {
        let steps = build_verify_steps(Some("resolver::tests"), false, true, &none()).unwrap();
        let integration = steps
            .iter()
            .find(|s| s.label.contains("integration-tests"))
            .expect("should have integration step");
        assert!(
            integration.args.contains(&"--no-tests=pass".to_string()),
            "filtered integration step must tolerate zero matches"
        );
    }

    #[test]
    fn verify_steps_post_plan_without_filter_requires_tests() {
        let steps = build_verify_steps(None, false, true, &none()).unwrap();
        let integration = steps
            .iter()
            .find(|s| s.label.contains("integration-tests"))
            .expect("should have integration step");
        assert!(
            !integration.args.contains(&"--no-tests=pass".to_string()),
            "unfiltered integration step should fail if no tests found"
        );
    }

    #[test]
    fn verify_steps_post_plan_includes_generated_check() {
        let steps = build_verify_steps(None, false, true, &none()).unwrap();
        let integration_idx = steps
            .iter()
            .position(|s| s.label.contains("integration-tests"))
            .expect("should have integration step");
        let generated_idx = steps
            .iter()
            .position(|s| s.label.contains("soll check generated --strict"))
            .expect("should have generated check step");
        assert!(
            generated_idx > integration_idx,
            "generated check should come after integration-tests"
        );
        let generated_step = &steps[generated_idx];
        assert_eq!(
            generated_step.args,
            vec![
                "cargo",
                "run",
                "--release",
                "--bin",
                "soll",
                "--",
                "check",
                "generated",
                "--strict"
            ]
        );
    }

    #[test]
    fn verify_steps_post_plan_with_filter_also_filters_main_nextest() {
        let steps = build_verify_steps(Some("resolver::tests"), false, true, &none()).unwrap();
        let nextest_steps: Vec<&VerifyStep> = steps
            .iter()
            .filter(|s| s.label.contains("nextest"))
            .collect();
        assert_eq!(
            nextest_steps.len(),
            2,
            "should have both main and integration nextest steps"
        );
        assert!(nextest_steps[0]
            .args
            .contains(&"test(resolver::tests)".to_string()));
    }

    #[test]
    fn verify_steps_without_post_plan_has_no_integration_step() {
        let steps = build_verify_steps(None, false, false, &none()).unwrap();
        assert!(steps.iter().all(|s| !s.label.contains("integration-tests")));
        assert!(steps
            .iter()
            .all(|s| !s.label.contains("soll check generated")));
    }

    // --- workspace package steps ---

    #[test]
    fn verify_steps_include_package_build_typecheck_test() {
        let steps = build_verify_steps(None, false, false, &none()).unwrap();
        let bun_steps: Vec<&VerifyStep> =
            steps.iter().filter(|s| s.label.contains("bun")).collect();
        assert_eq!(bun_steps.len(), 4);
        assert!(bun_steps[0].label.contains("format:check"));
        assert!(bun_steps[1].label.contains("build"));
        assert!(bun_steps[2].label.contains("typecheck"));
        assert!(bun_steps[3].label.contains("test"));
    }

    #[test]
    fn verify_steps_package_steps_come_after_nextest() {
        let steps = build_verify_steps(None, false, false, &none()).unwrap();
        let nextest_idx = steps
            .iter()
            .position(|s| s.label.contains("nextest"))
            .unwrap();
        let first_bun_idx = steps.iter().position(|s| s.label.contains("bun")).unwrap();
        assert!(first_bun_idx > nextest_idx);
    }

    // --- affected package tests ---

    #[test]
    fn verify_steps_with_affected_packages_scopes_nextest() {
        let scope = pkgs(&["soll-core", "soll-parser"]);
        let steps = build_verify_steps(None, false, false, &scope).unwrap();
        assert_eq!(steps.len(), 7);
        let nextest = &steps[2];
        assert!(nextest.args.contains(&"-p".to_string()));
        assert!(nextest.args.contains(&"soll-core".to_string()));
        assert!(nextest.args.contains(&"soll-parser".to_string()));
    }

    #[test]
    fn verify_steps_with_empty_affected_packages_skips_nextest() {
        let scope = pkgs(&[]);
        let steps = build_verify_steps(None, false, false, &scope).unwrap();
        assert_eq!(
            steps.len(),
            6,
            "should have fmt, clippy, format:check, and 3 package steps (no nextest)"
        );
        assert!(steps.iter().all(|s| !s.label.contains("nextest")));
    }

    #[test]
    fn verify_steps_with_affected_none_runs_full_nextest() {
        let steps = build_verify_steps(None, false, false, &none()).unwrap();
        assert_eq!(steps.len(), 7);
        let nextest = &steps[2];
        assert!(!nextest.args.contains(&"-p".to_string()));
    }

    #[test]
    fn verify_steps_affected_conflicts_with_filter() {
        let scope = pkgs(&["soll-core"]);
        let result = build_verify_steps(Some("test"), false, false, &scope);
        assert!(result.is_err());
    }

    #[test]
    fn verify_steps_affected_with_post_plan_adds_integration() {
        let scope = pkgs(&["soll-core"]);
        let steps = build_verify_steps(None, false, true, &scope).unwrap();
        assert!(steps.iter().any(|s| s.label.contains("integration-tests")));
        assert!(steps.iter().any(|s| s.args.contains(&"-p".to_string())));
    }

    #[test]
    fn verify_steps_affected_with_mutants_adds_mutants() {
        let scope = pkgs(&["soll-core"]);
        let steps = build_verify_steps(None, true, false, &scope).unwrap();
        assert!(steps.iter().any(|s| s.label.contains("mutants")));
        assert!(steps.iter().any(|s| s.args.contains(&"-p".to_string())));
    }

    #[test]
    fn verify_steps_affected_nextest_has_no_tests_pass_flag() {
        let scope = pkgs(&["soll-core"]);
        let steps = build_verify_steps(None, false, false, &scope).unwrap();
        let nextest = &steps[2];
        assert!(nextest.args.contains(&"--no-tests=pass".to_string()));
    }

    #[test]
    fn verify_steps_affected_nextest_label_shows_packages() {
        let scope = pkgs(&["soll-core", "soll-parser"]);
        let steps = build_verify_steps(None, false, false, &scope).unwrap();
        let nextest = &steps[2];
        assert!(nextest.label.contains("soll-core"));
        assert!(nextest.label.contains("soll-parser"));
    }

    // --- file-level filter tests ---

    #[test]
    fn verify_steps_with_filter_expression_uses_dash_e() {
        let scope = filter("package(soll-parser) & test(/^rust::/)");
        let steps = build_verify_steps(None, false, false, &scope).unwrap();
        assert_eq!(steps.len(), 7);
        let nextest = &steps[2];
        assert!(nextest.args.contains(&"-E".to_string()));
        assert!(nextest
            .args
            .contains(&"package(soll-parser) & test(/^rust::/)".to_string()));
    }

    #[test]
    fn verify_steps_filter_expression_conflicts_with_filter_flag() {
        let scope = filter("package(soll-parser) & test(/^rust::/)");
        let result = build_verify_steps(Some("test"), false, false, &scope);
        assert!(result.is_err());
    }

    #[test]
    fn verify_steps_filter_expression_label_shows_expression() {
        let scope = filter("package(soll-parser) & test(/^rust::/)");
        let steps = build_verify_steps(None, false, false, &scope).unwrap();
        let nextest = &steps[2];
        assert!(nextest.label.contains("rust::"));
    }

    // ── JSON envelope tests ─────────────────────────────────────────────────────────────────

    fn ok_outcome(label: &str) -> StepOutcome {
        StepOutcome {
            label: label.to_string(),
            args: vec!["cargo".into(), "fmt".into()],
            ok: true,
            exit_code: Some(0),
            duration_ms: 100,
            stdout: String::new(),
            stderr: String::new(),
        }
    }

    fn fail_outcome(label: &str) -> StepOutcome {
        StepOutcome {
            label: label.to_string(),
            args: vec!["cargo".into(), "clippy".into()],
            ok: false,
            exit_code: Some(101),
            duration_ms: 200,
            stdout: String::new(),
            stderr: "warning: ...".into(),
        }
    }

    fn skipped(label: &str) -> SkippedStep {
        SkippedStep {
            label: label.to_string(),
            args: vec!["cargo".into(), "nextest".into()],
            reason: "previous step in lane failed".into(),
        }
    }

    #[test]
    fn envelope_ok_when_all_steps_passed_and_none_skipped() {
        let env = VerifyEnvelope::from_parts(vec![ok_outcome("a"), ok_outcome("b")], vec![], 1234);
        assert!(env.ok);
        assert_eq!(env.duration_ms, 1234);
        assert_eq!(env.steps.len(), 2);
        assert!(env.skipped.is_empty());
    }

    #[test]
    fn envelope_not_ok_when_any_step_failed() {
        let env = VerifyEnvelope::from_parts(vec![ok_outcome("a"), fail_outcome("b")], vec![], 0);
        assert!(!env.ok);
    }

    #[test]
    fn envelope_not_ok_when_steps_were_skipped_even_if_completed_steps_passed() {
        let env = VerifyEnvelope::from_parts(vec![ok_outcome("a")], vec![skipped("b")], 0);
        assert!(!env.ok);
    }

    #[test]
    fn envelope_serializes_to_stable_shape() {
        let env = VerifyEnvelope::from_parts(
            vec![fail_outcome("cargo clippy")],
            vec![skipped("cargo nextest")],
            500,
        );
        let json: serde_json::Value = serde_json::to_value(&env).unwrap();
        assert_eq!(json["ok"], false);
        assert_eq!(json["duration_ms"], 500);
        assert_eq!(json["steps"][0]["label"], "cargo clippy");
        assert_eq!(json["steps"][0]["ok"], false);
        assert_eq!(json["steps"][0]["exit_code"], 101);
        assert_eq!(json["steps"][0]["stderr"], "warning: ...");
        assert_eq!(json["skipped"][0]["label"], "cargo nextest");
        assert_eq!(json["skipped"][0]["reason"], "previous step in lane failed");
    }

    #[test]
    fn envelope_serializes_null_exit_code_when_signal_killed() {
        let outcome = StepOutcome {
            label: "signal-killed".into(),
            args: vec!["cargo".into()],
            ok: false,
            exit_code: None,
            duration_ms: 0,
            stdout: String::new(),
            stderr: String::new(),
        };
        let env = VerifyEnvelope::from_parts(vec![outcome], vec![], 0);
        let json: serde_json::Value = serde_json::to_value(&env).unwrap();
        assert!(json["steps"][0]["exit_code"].is_null());
    }

    /// `sh -c 'exit N'` is portable across Linux and macOS (where `true`
    /// and `false` live in different prefixes). `Command::new("sh")` uses
    /// PATH lookup which resolves on every supported platform.
    fn shell_step(label: &str, exit_code: u8) -> VerifyStep {
        VerifyStep {
            label: label.into(),
            args: vec!["sh".into(), "-c".into(), format!("exit {exit_code}")],
        }
    }

    #[test]
    fn run_lane_capture_skips_steps_after_failure() {
        let steps = vec![shell_step("first", 1), shell_step("second", 0)];
        let (outcomes, skipped) = run_lane_capture(&steps);
        assert_eq!(outcomes.len(), 1);
        assert_eq!(outcomes[0].label, "first");
        assert!(!outcomes[0].ok);
        assert_eq!(outcomes[0].exit_code, Some(1));
        assert_eq!(skipped.len(), 1);
        assert_eq!(skipped[0].label, "second");
        assert_eq!(skipped[0].reason, "previous step in lane failed");
    }

    #[test]
    fn run_lane_capture_runs_all_steps_when_all_pass() {
        let steps = vec![shell_step("first", 0), shell_step("second", 0)];
        let (outcomes, skipped) = run_lane_capture(&steps);
        assert_eq!(outcomes.len(), 2);
        assert!(outcomes.iter().all(|o| o.ok));
        assert_eq!(outcomes[0].exit_code, Some(0));
        assert!(skipped.is_empty());
    }

    #[test]
    fn run_step_capture_records_stdout_and_stderr() {
        let outcome = run_step_capture(
            "echo-and-err",
            &[
                "sh".into(),
                "-c".into(),
                "printf hello; printf world 1>&2; exit 0".into(),
            ],
        );
        assert!(outcome.ok);
        assert_eq!(outcome.exit_code, Some(0));
        assert_eq!(outcome.stdout, "hello");
        assert_eq!(outcome.stderr, "world");
        assert_eq!(outcome.label, "echo-and-err");
    }

    #[test]
    fn run_step_capture_handles_spawn_failure_gracefully() {
        let outcome =
            run_step_capture("missing-binary", &["this-binary-does-not-exist-xyz".into()]);
        assert!(!outcome.ok);
        assert_eq!(outcome.exit_code, None);
        assert!(outcome.stderr.contains("failed to spawn"));
    }
}
