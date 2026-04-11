use crate::task_model;
use clap::Args;
use std::process::Command;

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
    /// Uses `filescope affected --base HEAD` to compute the affected set,
    /// maps affected files to their owning Cargo crate, and scopes
    /// `cargo nextest run` to only those packages. Falls back to the full
    /// suite if filescope is unavailable or fails.
    #[arg(long, conflicts_with = "filter")]
    pub affected: bool,
}

#[derive(Debug, PartialEq)]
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
            label: "cargo clippy -- -D warnings".to_string(),
            args: vec![
                "cargo".into(),
                "clippy".into(),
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
    }

    Ok(steps)
}

pub fn run(args: VerifyArgs) -> Result<(), String> {
    let affected = if args.affected {
        match crate::affected::compute_affected_targets() {
            Ok(crate::affected::AffectedTargets::FilterExpression(expr)) => {
                eprintln!("--- filescope: file-level filter: {expr} ---");
                AffectedScope::Filter(expr)
            }
            Ok(crate::affected::AffectedTargets::Packages(packages)) => {
                if packages.is_empty() {
                    eprintln!("--- filescope: no affected crates, skipping nextest ---");
                } else {
                    eprintln!(
                        "--- filescope: {} affected crate(s): {} ---",
                        packages.len(),
                        packages.join(", ")
                    );
                }
                AffectedScope::Packages(packages)
            }
            Err(e) => {
                eprintln!(
                    "--- warning: filescope affected failed: {e}, falling back to full suite ---"
                );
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
    for step in &steps {
        run_step(&step.label, &step.args)?;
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
    fn verify_steps_without_filter_has_three_steps() {
        let steps = build_verify_steps(None, false, false, &none()).unwrap();
        assert_eq!(steps.len(), 3);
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
        assert_eq!(steps.len(), 4);
        assert!(steps[3].label.contains("mutants"));
        assert!(steps[3].args.contains(&"--test-tool=nextest".to_string()));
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
                step.label.contains("cargo"),
                "labels should describe cargo commands"
            );
        }
    }

    #[test]
    fn verify_steps_post_plan_appends_integration_only() {
        let steps = build_verify_steps(None, false, true, &none()).unwrap();
        assert_eq!(steps.len(), 4, "post_plan should add integration step only");
        let labels: Vec<&str> = steps.iter().map(|s| s.label.as_str()).collect();
        assert!(labels.iter().any(|l| l.contains("integration-tests")));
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
    }

    // --- affected package tests ---

    #[test]
    fn verify_steps_with_affected_packages_scopes_nextest() {
        let scope = pkgs(&["filescope-core", "filescope-parser"]);
        let steps = build_verify_steps(None, false, false, &scope).unwrap();
        assert_eq!(steps.len(), 3);
        let nextest = &steps[2];
        assert!(nextest.args.contains(&"-p".to_string()));
        assert!(nextest.args.contains(&"filescope-core".to_string()));
        assert!(nextest.args.contains(&"filescope-parser".to_string()));
    }

    #[test]
    fn verify_steps_with_empty_affected_packages_skips_nextest() {
        let scope = pkgs(&[]);
        let steps = build_verify_steps(None, false, false, &scope).unwrap();
        assert_eq!(steps.len(), 2, "should only have fmt and clippy");
        assert!(steps.iter().all(|s| !s.label.contains("nextest")));
    }

    #[test]
    fn verify_steps_with_affected_none_runs_full_nextest() {
        let steps = build_verify_steps(None, false, false, &none()).unwrap();
        assert_eq!(steps.len(), 3);
        let nextest = &steps[2];
        assert!(!nextest.args.contains(&"-p".to_string()));
    }

    #[test]
    fn verify_steps_affected_conflicts_with_filter() {
        let scope = pkgs(&["filescope-core"]);
        let result = build_verify_steps(Some("test"), false, false, &scope);
        assert!(result.is_err());
    }

    #[test]
    fn verify_steps_affected_with_post_plan_adds_integration() {
        let scope = pkgs(&["filescope-core"]);
        let steps = build_verify_steps(None, false, true, &scope).unwrap();
        assert!(steps.iter().any(|s| s.label.contains("integration-tests")));
        assert!(steps.iter().any(|s| s.args.contains(&"-p".to_string())));
    }

    #[test]
    fn verify_steps_affected_with_mutants_adds_mutants() {
        let scope = pkgs(&["filescope-core"]);
        let steps = build_verify_steps(None, true, false, &scope).unwrap();
        assert!(steps.iter().any(|s| s.label.contains("mutants")));
        assert!(steps.iter().any(|s| s.args.contains(&"-p".to_string())));
    }

    #[test]
    fn verify_steps_affected_nextest_has_no_tests_pass_flag() {
        let scope = pkgs(&["filescope-core"]);
        let steps = build_verify_steps(None, false, false, &scope).unwrap();
        let nextest = &steps[2];
        assert!(nextest.args.contains(&"--no-tests=pass".to_string()));
    }

    #[test]
    fn verify_steps_affected_nextest_label_shows_packages() {
        let scope = pkgs(&["filescope-core", "filescope-parser"]);
        let steps = build_verify_steps(None, false, false, &scope).unwrap();
        let nextest = &steps[2];
        assert!(nextest.label.contains("filescope-core"));
        assert!(nextest.label.contains("filescope-parser"));
    }

    // --- file-level filter tests ---

    #[test]
    fn verify_steps_with_filter_expression_uses_dash_e() {
        let scope = filter("package(filescope-parser) & test(/^rust::/)");
        let steps = build_verify_steps(None, false, false, &scope).unwrap();
        assert_eq!(steps.len(), 3);
        let nextest = &steps[2];
        assert!(nextest.args.contains(&"-E".to_string()));
        assert!(nextest
            .args
            .contains(&"package(filescope-parser) & test(/^rust::/)".to_string()));
    }

    #[test]
    fn verify_steps_filter_expression_conflicts_with_filter_flag() {
        let scope = filter("package(filescope-parser) & test(/^rust::/)");
        let result = build_verify_steps(Some("test"), false, false, &scope);
        assert!(result.is_err());
    }

    #[test]
    fn verify_steps_filter_expression_label_shows_expression() {
        let scope = filter("package(filescope-parser) & test(/^rust::/)");
        let steps = build_verify_steps(None, false, false, &scope).unwrap();
        let nextest = &steps[2];
        assert!(nextest.label.contains("rust::"));
    }
}
