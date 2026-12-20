use soll_core::Span;
use soll_facts::custom::traits::ImportAction;

fn adds_an_edge(action: &ImportAction) -> bool {
    match action {
        ImportAction::Add { .. } => true,
    }
}

#[test]
fn every_import_action_of_a_collector_adds_an_edge() {
    let action = ImportAction::Add {
        span: Span { start: 0, end: 0 },
    };
    assert!(adds_an_edge(&action));
}
