use soll_core::{DiagnosticBag, Interner};
use soll_facts::custom::traits::{CollectorContext, CollectorOutput, FactCollector};

/// Runs one collector without the pass file filter, as a collector unit test needs.
#[allow(clippy::disallowed_methods)]
pub fn collect_for_test(
    collector: &dyn FactCollector,
    ctx: &CollectorContext<'_>,
    interner: &mut Interner,
    diagnostics: &mut DiagnosticBag,
) -> CollectorOutput {
    collector.collect(ctx, interner, diagnostics)
}
