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

    /// Run post-plan verification: OSS integration tests + full-crate mutation testing
    #[arg(long)]
    pub post_plan: bool,
}

#[derive(Debug, PartialEq)]
struct VerifyStep {
    label: String,
    args: Vec<String>,
}

/// Builds the ordered list of verification steps based on flags.
///
/// Returns `Err` if `--post-plan` and `--filter` are both set, since
/// post-plan verification runs the full suite and filtering contradicts that.
fn build_verify_steps(
    filter: Option<&str>,
    mutants: bool,
    post_plan: bool,
) -> Result<Vec<VerifyStep>, String> {
    if post_plan && filter.is_some() {
        return Err("--post-plan and --filter are incompatible".to_string());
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

    match filter {
        Some(f) => {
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
        None => {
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
        steps.push(VerifyStep {
            label: "cargo nextest run -p integration-tests --run-ignored=all".to_string(),
            args: vec![
                "cargo".into(),
                "nextest".into(),
                "run".into(),
                "-p".into(),
                "integration-tests".into(),
                "--run-ignored=all".into(),
            ],
        });
        steps.push(VerifyStep {
            label: "cargo mutants --test-tool=nextest --file 'crates/*/src/**/*.rs'".to_string(),
            args: vec![
                "cargo".into(),
                "mutants".into(),
                "--test-tool=nextest".into(),
                "--file".into(),
                "crates/*/src/**/*.rs".into(),
            ],
        });
    }

    Ok(steps)
}

pub fn run(args: VerifyArgs) -> Result<(), String> {
    let steps = build_verify_steps(args.filter.as_deref(), args.mutants, args.post_plan)?;
    for step in &steps {
        run_step(&step.label, &step.args)?;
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

    #[test]
    fn verify_steps_without_filter_has_three_steps() {
        let steps = build_verify_steps(None, false, false).unwrap();
        assert_eq!(steps.len(), 3);
    }

    #[test]
    fn verify_steps_order_is_fmt_clippy_nextest() {
        let steps = build_verify_steps(None, false, false).unwrap();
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
        let steps = build_verify_steps(None, false, false).unwrap();
        let last = &steps[2];
        assert_eq!(
            last.args,
            vec!["cargo", "nextest", "run", "--no-tests=pass"]
        );
    }

    #[test]
    fn verify_steps_with_filter_produces_test_expression() {
        let steps = build_verify_steps(Some("parser::tests"), false, false).unwrap();
        let last = &steps[2];
        assert!(last.args.contains(&"-E".to_string()));
        assert!(last.args.contains(&"test(parser::tests)".to_string()));
    }

    #[test]
    fn verify_steps_with_mutants_appends_mutants_step() {
        let steps = build_verify_steps(None, true, false).unwrap();
        assert_eq!(steps.len(), 4);
        assert!(steps[3].label.contains("mutants"));
        assert!(steps[3].args.contains(&"--test-tool=nextest".to_string()));
    }

    #[test]
    fn verify_steps_without_mutants_has_no_mutants_step() {
        let steps = build_verify_steps(None, false, false).unwrap();
        assert!(steps.iter().all(|s| !s.label.contains("mutants")));
    }

    #[test]
    fn verify_step_labels_are_human_readable() {
        let steps = build_verify_steps(None, false, false).unwrap();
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
    fn verify_steps_post_plan_appends_integration_and_mutants() {
        let steps = build_verify_steps(None, false, true).unwrap();
        assert!(
            steps.len() >= 5,
            "post_plan should add at least integration + mutants steps"
        );
        let labels: Vec<&str> = steps.iter().map(|s| s.label.as_str()).collect();
        assert!(labels.iter().any(|l| l.contains("integration-tests")));
        assert!(labels
            .iter()
            .any(|l| l.contains("mutants") && l.contains("--file")));
    }

    #[test]
    fn verify_steps_post_plan_integration_step_targets_correct_package() {
        let steps = build_verify_steps(None, false, true).unwrap();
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
    fn verify_steps_post_plan_mutants_step_uses_file_glob_override() {
        let steps = build_verify_steps(None, false, true).unwrap();
        let mutants_step = steps.iter().find(|s| s.label.contains("--file")).unwrap();
        assert!(mutants_step.args.contains(&"--file".to_string()));
        assert!(mutants_step
            .args
            .contains(&"crates/*/src/**/*.rs".to_string()));
    }

    #[test]
    fn verify_steps_post_plan_with_mutants_flag_has_both_mutant_steps() {
        let steps = build_verify_steps(None, true, true).unwrap();
        let mutant_steps: Vec<&VerifyStep> = steps
            .iter()
            .filter(|s| s.label.contains("mutants"))
            .collect();
        assert_eq!(
            mutant_steps.len(),
            2,
            "should have both scoped mutants and full-crate mutants"
        );
    }

    #[test]
    fn verify_steps_without_post_plan_has_no_integration_step() {
        let steps = build_verify_steps(None, false, false).unwrap();
        assert!(steps.iter().all(|s| !s.label.contains("integration-tests")));
    }
}
