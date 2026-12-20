//! Bounded exhaustive soundness check of the barrel (symbol-level) filter.
//!
//! The check enumerates every small TypeScript project within a stated bound,
//! builds the import graph with soll's pipeline, computes the affected set for
//! each single changed file, and compares it with a reference oracle. Soll is
//! sound when it selects every file that the oracle selects. Over-selection is
//! reported as a precision metric.
//!
//! The oracle assumes that a named re-export does not run the top-level side
//! effects of the source module for the importer. This matches soll's design
//! and the check cannot cover it. The oracle also lets `export *` re-export
//! the default export, which is conservative.
//!
//! The check skips projects that TypeScript rejects: duplicate declarations in
//! one file, and imports or re-exports of a name that the target does not
//! export. Soll runs with an empty fact collector registry. The facts map is a
//! hash map, so the order of edges in each reverse list varies between soll
//! runs, and the check runs every such order. Soll treats file names and the
//! names a and b alike, so only one project of each set of renamings runs.
//!
//! The statements have one name each, except `import { a, b }` and
//! `export { a, b }`. Type-only statements, dynamic imports and projects
//! outside the bound are not covered.

mod model;
mod oracle;
mod search;
mod soll_run;

use model::{Form, ALL_FORMS, DEFAULT};
use search::Bound;

const TWO_NAMES: [u8; 2] = [0, 1];
const THREE_NAMES: [u8; 3] = [0, 1, DEFAULT];

const PLAIN_FORMS: [Form; 4] = [
    Form::LocalExport,
    Form::Import,
    Form::ReExport,
    Form::ReExportStar,
];

const RE_EXPORT_FORMS: [Form; 5] = [
    Form::LocalExport,
    Form::Import,
    Form::ReExport,
    Form::ReExportAs,
    Form::ReExportStar,
];

const MIXED_BARREL_FORMS: [Form; 6] = [
    Form::LocalExport,
    Form::Import,
    Form::ImportAs,
    Form::ReExport,
    Form::ReExportAs,
    Form::ReExportStar,
];

const DEFAULT_BOUNDS: [Bound; 5] = [
    Bound {
        name: "A",
        files: 3,
        forms: &ALL_FORMS,
        names: &THREE_NAMES,
        max_per_file: 2,
        max_total: 4,
        self_targets: true,
    },
    Bound {
        name: "B",
        files: 4,
        forms: &PLAIN_FORMS,
        names: &TWO_NAMES,
        max_per_file: 2,
        max_total: 6,
        self_targets: false,
    },
    Bound {
        name: "C",
        files: 3,
        forms: &PLAIN_FORMS,
        names: &TWO_NAMES,
        max_per_file: 3,
        max_total: 6,
        self_targets: false,
    },
    Bound {
        name: "D",
        files: 4,
        forms: &ALL_FORMS,
        names: &TWO_NAMES,
        max_per_file: 2,
        max_total: 4,
        self_targets: false,
    },
    Bound {
        name: "E",
        files: 3,
        forms: &MIXED_BARREL_FORMS,
        names: &TWO_NAMES,
        max_per_file: 3,
        max_total: 6,
        self_targets: false,
    },
];

const EXTENDED_BOUNDS: [Bound; 3] = [
    Bound {
        name: "A",
        files: 3,
        forms: &ALL_FORMS,
        names: &THREE_NAMES,
        max_per_file: 2,
        max_total: 5,
        self_targets: true,
    },
    Bound {
        name: "B",
        files: 4,
        forms: &RE_EXPORT_FORMS,
        names: &TWO_NAMES,
        max_per_file: 2,
        max_total: 6,
        self_targets: false,
    },
    Bound {
        name: "D",
        files: 4,
        forms: &ALL_FORMS,
        names: &TWO_NAMES,
        max_per_file: 2,
        max_total: 5,
        self_targets: false,
    },
];

fn assert_sound_within(bounds: &[Bound]) {
    let mut failures = Vec::new();
    for bound in bounds {
        let report = search::run(bound);
        println!("{}", report.summary());
        if !report.violations.is_empty() {
            failures.push(report);
        }
    }
    if failures.is_empty() {
        return;
    }
    let mut message = String::from("soll misses files that the oracle selects\n");
    for report in &failures {
        message.push_str(&format!("{}\n", report.summary()));
        for violation in report.violations.iter().take(12) {
            message.push_str(&format!("counterexample:\n{}", violation.render()));
        }
    }
    panic!("{message}");
}

#[test]
fn barrel_filter_is_sound_within_bound() {
    assert_sound_within(&DEFAULT_BOUNDS);
}

#[test]
#[ignore = "takes minutes; run with --ignored"]
fn barrel_filter_is_sound_within_extended_bound() {
    assert_sound_within(&EXTENDED_BOUNDS);
}
