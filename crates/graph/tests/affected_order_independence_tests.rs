use std::collections::BTreeSet;

use soll_core::annotations::Annotations;
use soll_core::path::RootRelativePath;
use soll_core::symbol_flow::SymbolFlow;
use soll_core::{FileId, Interner, SymbolId};
use soll_graph::affected::AffectedSet;
use soll_graph::reducer::builtins::barrel_classifier::{BarrelInfo, BARREL};
use soll_graph::types::{EdgeKind, FileEdge, FileNode, ImportGraph};
use soll_graph::SelectionTask;

const SHUFFLED_ORDER_COUNT: usize = 500;

struct Import {
    importer: &'static str,
    target: &'static str,
    names: &'static [&'static str],
}

const fn import(
    importer: &'static str,
    target: &'static str,
    names: &'static [&'static str],
) -> Import {
    Import {
        importer,
        target,
        names,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Barrels {
    Classified,
    Ignored,
}

struct Scenario {
    barrels: &'static [&'static str],
    imports: &'static [Import],
}

impl Scenario {
    fn affected(
        &self,
        import_order: &[usize],
        changed: &[&'static str],
        barrels: Barrels,
    ) -> BTreeSet<&'static str> {
        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let paths: BTreeSet<&'static str> = self
            .imports
            .iter()
            .flat_map(|import| [import.importer, import.target])
            .collect();
        for path in &paths {
            let mut annotations = Annotations::new();
            if barrels == Barrels::Classified && self.barrels.contains(path) {
                annotations.set(
                    &BARREL,
                    &BarrelInfo {
                        has_star_export: false,
                    },
                );
            }
            graph.add_node(FileNode {
                file_id: FileId::new(interner.intern(path)),
                path: RootRelativePath::new(*path),
                annotations,
            });
        }
        for &index in import_order {
            let import = &self.imports[index];
            let names: Vec<SymbolId> = import
                .names
                .iter()
                .map(|name| SymbolId::new(interner.intern(name)))
                .collect();
            graph.add_edge(FileEdge {
                from: FileId::new(interner.intern(import.importer)),
                to: FileId::new(interner.intern(import.target)),
                kind: EdgeKind::Resolved,
                is_type_only: false,
                symbol_flow: (!names.is_empty()).then(|| SymbolFlow::named(names)),
                raw_specifier: None,
            });
        }
        let changed_ids: Vec<FileId> = changed
            .iter()
            .map(|path| FileId::new(interner.intern(path)))
            .collect();
        let affected = AffectedSet::compute(&changed_ids, &graph, SelectionTask::default());
        paths
            .into_iter()
            .filter(|path| affected.is_affected(FileId::new(interner.intern(path))))
            .collect()
    }

    fn assert_selection_in_every_import_order(
        &self,
        changed: &[&'static str],
        unaffected_symbol_consumers: &[&'static str],
        expected: &[&'static str],
    ) {
        let orders = import_orders(self.imports.len());
        let outcomes: BTreeSet<BTreeSet<&'static str>> = orders
            .iter()
            .map(|order| self.affected(order, changed, Barrels::Classified))
            .collect();
        assert_eq!(
            outcomes,
            BTreeSet::from([set(expected)]),
            "{} distinct affected sets over {} import orders",
            outcomes.len(),
            orders.len()
        );

        let without_barrels = self.affected(&orders[0], changed, Barrels::Ignored);
        let pruned: BTreeSet<&'static str> = without_barrels
            .difference(&set(expected))
            .copied()
            .collect();
        assert_eq!(pruned, set(unaffected_symbol_consumers));
    }
}

fn import_orders(import_count: usize) -> Vec<Vec<usize>> {
    let declared: Vec<usize> = (0..import_count).collect();
    let reversed: Vec<usize> = declared.iter().rev().copied().collect();
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut orders = vec![declared.clone(), reversed];
    for _ in 0..SHUFFLED_ORDER_COUNT {
        let mut order = declared.clone();
        for upper in (1..order.len()).rev() {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            order.swap(upper, (state % (upper as u64 + 1)) as usize);
        }
        orders.push(order);
    }
    orders
}

fn set(paths: &[&'static str]) -> BTreeSet<&'static str> {
    paths.iter().copied().collect()
}

const LATE_TARGET: Scenario = Scenario {
    barrels: &["late/b.ts", "late/index.ts"],
    imports: &[
        import("late/b.ts", "late/a.ts", &["x"]),
        import("late/c.ts", "late/b.ts", &["x"]),
        import("late/index.ts", "late/a.ts", &["x"]),
        import("late/index.ts", "late/c.ts", &["y"]),
        import("late/index.ts", "late/d.ts", &["w"]),
        import("late/use_x.test.ts", "late/index.ts", &["x"]),
        import("late/use_y.test.ts", "late/index.ts", &["y"]),
        import("late/use_w.test.ts", "late/index.ts", &["w"]),
    ],
};

const TWO_PATHS: Scenario = Scenario {
    barrels: &["two/b1.ts", "two/b2.ts"],
    imports: &[
        import("two/k.ts", "two/a.ts", &["x"]),
        import("two/n.ts", "two/a.ts", &["x"]),
        import("two/n2.ts", "two/n.ts", &["n"]),
        import("two/b1.ts", "two/k.ts", &["k"]),
        import("two/b2.ts", "two/b1.ts", &["k"]),
        import("two/b2.ts", "two/n2.ts", &["z"]),
        import("two/b2.ts", "two/e.ts", &["v"]),
        import("two/use_k.test.ts", "two/b2.ts", &["k"]),
        import("two/use_z.test.ts", "two/b2.ts", &["z"]),
        import("two/use_v.test.ts", "two/b2.ts", &["v"]),
    ],
};

const STAR_AFTER_IMPORTER: Scenario = Scenario {
    barrels: &["star/star.ts", "star/top.ts"],
    imports: &[
        import("star/m.ts", "star/a.ts", &["x"]),
        import("star/m2.ts", "star/m.ts", &["q"]),
        import("star/star.ts", "star/m2.ts", &[]),
        import("star/top.ts", "star/a.ts", &["x"]),
        import("star/top.ts", "star/star.ts", &["q2"]),
        import("star/use_q2.test.ts", "star/top.ts", &["q2"]),
    ],
};

const TWO_SEEDS: Scenario = Scenario {
    barrels: &["seeds/index.ts"],
    imports: &[
        import("seeds/index.ts", "seeds/a.ts", &["x"]),
        import("seeds/index.ts", "seeds/c.ts", &["y"]),
        import("seeds/c.ts", "seeds/m.ts", &["m"]),
        import("seeds/m.ts", "seeds/p.ts", &["p"]),
        import("seeds/use_y.test.ts", "seeds/index.ts", &["y"]),
    ],
};

const NAMED_TWICE: Scenario = Scenario {
    barrels: &["twice/inner.ts", "twice/outer.ts"],
    imports: &[
        import("twice/inner.ts", "twice/x.ts", &["a"]),
        import("twice/inner.ts", "twice/y.ts", &["b"]),
        import("twice/inner.ts", "twice/z.ts", &["c"]),
        import("twice/y1.ts", "twice/x.ts", &["a"]),
        import("twice/y.ts", "twice/y1.ts", &["y1"]),
        import("twice/outer.ts", "twice/inner.ts", &["a"]),
        import("twice/outer.ts", "twice/inner.ts", &["b"]),
        import("twice/outer.ts", "twice/inner.ts", &["c"]),
        import("twice/use_a.test.ts", "twice/outer.ts", &["a"]),
        import("twice/use_b.test.ts", "twice/outer.ts", &["b"]),
        import("twice/use_c.test.ts", "twice/outer.ts", &["c"]),
    ],
};

#[test]
fn order_independent_affected_set_when_barrel_target_is_reached_late() {
    LATE_TARGET.assert_selection_in_every_import_order(
        &["late/a.ts"],
        &["late/use_w.test.ts"],
        &[
            "late/a.ts",
            "late/b.ts",
            "late/c.ts",
            "late/index.ts",
            "late/use_x.test.ts",
            "late/use_y.test.ts",
        ],
    );
}

#[test]
fn order_independent_affected_set_when_barrel_is_reached_by_two_paths() {
    TWO_PATHS.assert_selection_in_every_import_order(
        &["two/a.ts"],
        &["two/use_v.test.ts"],
        &[
            "two/a.ts",
            "two/b1.ts",
            "two/b2.ts",
            "two/k.ts",
            "two/n.ts",
            "two/n2.ts",
            "two/use_k.test.ts",
            "two/use_z.test.ts",
        ],
    );
}

#[test]
fn order_independent_affected_set_when_barrel_is_reached_through_two_symbols() {
    NAMED_TWICE.assert_selection_in_every_import_order(
        &["twice/x.ts"],
        &["twice/use_c.test.ts"],
        &[
            "twice/inner.ts",
            "twice/outer.ts",
            "twice/use_a.test.ts",
            "twice/use_b.test.ts",
            "twice/x.ts",
            "twice/y.ts",
            "twice/y1.ts",
        ],
    );
}

#[test]
fn order_independent_affected_set_when_star_barrel_is_reached_after_its_importer() {
    STAR_AFTER_IMPORTER.assert_selection_in_every_import_order(
        &["star/a.ts"],
        &[],
        &[
            "star/a.ts",
            "star/m.ts",
            "star/m2.ts",
            "star/star.ts",
            "star/top.ts",
            "star/use_q2.test.ts",
        ],
    );
}

#[test]
fn order_independent_affected_set_for_seed_order() {
    let declared: Vec<usize> = (0..TWO_SEEDS.imports.len()).collect();

    let near_seed_first = TWO_SEEDS.affected(
        &declared,
        &["seeds/a.ts", "seeds/p.ts"],
        Barrels::Classified,
    );
    let far_seed_first = TWO_SEEDS.affected(
        &declared,
        &["seeds/p.ts", "seeds/a.ts"],
        Barrels::Classified,
    );

    let expected = set(&[
        "seeds/a.ts",
        "seeds/c.ts",
        "seeds/index.ts",
        "seeds/m.ts",
        "seeds/p.ts",
        "seeds/use_y.test.ts",
    ]);
    assert_eq!(near_seed_first, expected);
    assert_eq!(far_seed_first, expected);
}
