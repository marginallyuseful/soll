//! Exhaustive enumeration of small projects and comparison of soll with the oracle.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use crate::model::{
    has_duplicate_declaration, is_canonical, render_file, render_project, statements, Form,
    Project, Stmt, DEFAULT,
};
use crate::{oracle, soll_run};

pub struct Bound {
    pub name: &'static str,
    pub files: usize,
    pub forms: &'static [Form],
    pub names: &'static [u8],
    pub max_per_file: usize,
    pub max_total: usize,
    pub self_targets: bool,
}

impl Bound {
    fn describe(&self) -> String {
        let names: Vec<&str> = self.names.iter().map(|&n| crate::model::name(n)).collect();
        format!(
            "{}: {} files, {} forms, names {}, <={} statements per file, <={} in total, self imports {}",
            self.name,
            self.files,
            self.forms.len(),
            names.join(" "),
            self.max_per_file,
            self.max_total,
            if self.self_targets { "allowed" } else { "not allowed" }
        )
    }
}

#[derive(Default)]
pub struct Stats {
    pub raw_projects: u64,
    pub duplicate_declarations: u64,
    pub unresolved_names: u64,
    pub renamings: u64,
    pub projects: u64,
    pub cases: u64,
    pub edge_orders: u64,
    pub oracle_selected: u64,
    pub soll_selected: u64,
    pub over_selected: u64,
    pub violating_cases: u64,
}

impl Stats {
    fn add(&mut self, other: &Stats) {
        self.renamings += other.renamings;
        self.projects += other.projects;
        self.cases += other.cases;
        self.edge_orders += other.edge_orders;
        self.oracle_selected += other.oracle_selected;
        self.soll_selected += other.soll_selected;
        self.over_selected += other.over_selected;
        self.violating_cases += other.violating_cases;
    }
}

pub struct Violation {
    pub project: Project,
    pub changed: usize,
    pub oracle: Vec<bool>,
    pub soll: Vec<bool>,
}

impl Violation {
    fn statement_count(&self) -> usize {
        self.project.iter().map(Vec::len).sum()
    }

    fn sort_key(&self) -> (usize, usize, Vec<String>) {
        (
            self.statement_count(),
            self.project.len(),
            render_project(&self.project),
        )
    }

    fn signature(&self) -> Vec<Form> {
        let mut forms: Vec<Form> = self.project.iter().flatten().map(Stmt::form).collect();
        forms.sort();
        forms
    }

    pub fn render(&self) -> String {
        let names = |flags: &[bool]| -> String {
            flags
                .iter()
                .enumerate()
                .filter(|(_, &on)| on)
                .map(|(file, _)| format!("f{file}"))
                .collect::<Vec<_>>()
                .join(" ")
        };
        let missing: Vec<bool> = self
            .oracle
            .iter()
            .zip(&self.soll)
            .map(|(&want, &got)| want && !got)
            .collect();
        let mut out = format!(
            "change f{}: oracle selects [{}], soll selects [{}], soll misses [{}]\n",
            self.changed,
            names(&self.oracle),
            names(&self.soll),
            names(&missing)
        );
        for (file, stmts) in self.project.iter().enumerate() {
            out.push_str(&format!("  f{file}.ts:\n"));
            for line in render_file(stmts).lines() {
                out.push_str(&format!("    {line}\n"));
            }
        }
        out
    }
}

pub struct Report {
    pub label: String,
    pub threads: usize,
    pub stats: Stats,
    pub seconds: f64,
    pub violations: Vec<Violation>,
}

impl Report {
    pub fn summary(&self) -> String {
        let s = &self.stats;
        format!(
            "[{}] {} threads, raw projects {}, skipped for duplicate declarations {}, \
             skipped for unresolved names {}, skipped as renamings of a checked project {}, \
             projects checked {}, cases (project x changed file) {}, edge orders run {}, \
             violating cases {}, oracle selects {} files, soll selects {} files, over-selected {} files, {:.1}s",
            self.label,
            self.threads,
            s.raw_projects,
            s.duplicate_declarations,
            s.unresolved_names,
            s.renamings,
            s.projects,
            s.cases,
            s.edge_orders,
            s.violating_cases,
            s.oracle_selected,
            s.soll_selected,
            s.over_selected,
            self.seconds
        )
    }
}

fn subsets(universe: &[Stmt], max_size: usize) -> Vec<Vec<Stmt>> {
    fn extend(
        universe: &[Stmt],
        start: usize,
        max_size: usize,
        current: &mut Vec<Stmt>,
        out: &mut Vec<Vec<Stmt>>,
    ) {
        out.push(current.clone());
        if current.len() == max_size {
            return;
        }
        for index in start..universe.len() {
            current.push(universe[index]);
            extend(universe, index + 1, max_size, current, out);
            current.pop();
        }
    }
    let mut out = Vec::new();
    extend(universe, 0, max_size, &mut Vec::new(), &mut out);
    out.sort_by_key(Vec::len);
    out
}

fn combinations(counts_per_file: &[Vec<u64>], max_total: usize) -> u64 {
    let mut ways = vec![0u64; max_total + 1];
    ways[0] = 1;
    for counts in counts_per_file {
        let mut next = vec![0u64; max_total + 1];
        for (used, &have) in ways.iter().enumerate() {
            for (size, &count) in counts.iter().enumerate() {
                if used + size <= max_total {
                    next[used + size] += have * count;
                }
            }
        }
        ways = next;
    }
    ways.iter().sum()
}

/// The statements of one file, with the names they need from other files and
/// the names the file can export. Used to reject most unresolved projects
/// before the exact export computation.
struct FileOption {
    stmts: Vec<Stmt>,
    requires: Vec<(usize, u8)>,
    may_export: u8,
}

impl FileOption {
    fn new(stmts: Vec<Stmt>) -> Self {
        let mut requires = Vec::new();
        let mut may_export = 0u8;
        for stmt in &stmts {
            match *stmt {
                Stmt::LocalExport(n) => may_export |= 1 << n,
                Stmt::Import { from, name } | Stmt::ImportAs { from, name } => {
                    requires.push((from as usize, 1 << name))
                }
                Stmt::ImportDefault { from } => requires.push((from as usize, 1 << DEFAULT)),
                Stmt::ImportDefaultAndNamed { from, name } => {
                    requires.push((from as usize, 1 << DEFAULT | 1 << name))
                }
                Stmt::ImportBoth { from } => requires.push((from as usize, 0b011)),
                Stmt::ReExport { from, name } => {
                    requires.push((from as usize, 1 << name));
                    may_export |= 1 << name;
                }
                Stmt::ReExportAs {
                    from,
                    name,
                    exported,
                } => {
                    requires.push((from as usize, 1 << name));
                    may_export |= 1 << exported;
                }
                Stmt::ReExportBoth { from } => {
                    requires.push((from as usize, 0b011));
                    may_export |= 0b011;
                }
                Stmt::ReExportStar { .. } => may_export |= 0b111,
                Stmt::ReExportNamespace { exported, .. } => may_export |= 1 << exported,
                Stmt::ImportNamespace { .. } | Stmt::ImportSideEffect { .. } => {}
            }
        }
        Self {
            stmts,
            requires,
            may_export,
        }
    }
}

/// Visits each choice of one option per file within the budget. A prefix of
/// choices is dropped as soon as a chosen file needs a name that another chosen
/// file cannot export.
fn walk(
    options: &[Vec<FileOption>],
    file: usize,
    budget: usize,
    chosen: &mut Vec<usize>,
    stats: &mut Stats,
    visit: &mut dyn FnMut(&[usize], &mut Stats),
) {
    if file == options.len() {
        visit(chosen, stats);
        return;
    }
    for (index, option) in options[file].iter().enumerate() {
        if option.stmts.len() > budget {
            break;
        }
        chosen.push(index);
        if may_resolve(options, chosen) {
            walk(
                options,
                file + 1,
                budget - option.stmts.len(),
                chosen,
                stats,
                visit,
            );
        }
        chosen.pop();
    }
}

const MAX_FILES: usize = 8;

fn may_resolve(options: &[Vec<FileOption>], chosen: &[usize]) -> bool {
    let mut may_export = [0u8; MAX_FILES];
    for (file, &index) in chosen.iter().enumerate() {
        may_export[file] = options[file][index].may_export;
    }
    chosen.iter().enumerate().all(|(file, &index)| {
        options[file][index]
            .requires
            .iter()
            .all(|&(from, names)| from >= chosen.len() || names & !may_export[from] == 0)
    })
}

fn check_project(
    project: &Project,
    exports: &[u8],
    stats: &mut Stats,
    found: &mut BTreeMap<Vec<Form>, Violation>,
) {
    let sources = render_project(project);
    let built = soll_run::build(&sources);
    soll_run::assert_edges_match_model(&built, project, &sources);
    let orders = soll_run::edge_orders(&built.graph);
    stats.projects += 1;
    stats.edge_orders += orders.len() as u64;
    for changed in 0..project.len() {
        let want = oracle::affected(project, exports, changed);
        stats.cases += 1;
        stats.oracle_selected += want.iter().filter(|&&on| on).count() as u64;
        let mut violation: Option<Violation> = None;
        for (index, graph) in orders.iter().enumerate() {
            let got = soll_run::affected(graph, &built.ids, changed);
            if index == 0 {
                stats.soll_selected += got.iter().filter(|&&on| on).count() as u64;
                stats.over_selected += got
                    .iter()
                    .zip(&want)
                    .filter(|(&got, &want)| got && !want)
                    .count() as u64;
            }
            let misses = want.iter().zip(&got).any(|(&want, &got)| want && !got);
            if misses && violation.is_none() {
                violation = Some(Violation {
                    project: project.clone(),
                    changed,
                    oracle: want.clone(),
                    soll: got,
                });
            }
        }
        if let Some(violation) = violation {
            stats.violating_cases += 1;
            let signature = violation.signature();
            match found.get(&signature) {
                Some(best) if best.sort_key() <= violation.sort_key() => {}
                _ => {
                    found.insert(signature, violation);
                }
            }
        }
    }
}

pub fn run(bound: &Bound) -> Report {
    assert!(
        (2..=MAX_FILES).contains(&bound.files),
        "bound needs 2 to {MAX_FILES} files"
    );
    let started = Instant::now();
    let mut options: Vec<Vec<FileOption>> = Vec::new();
    let mut raw_counts: Vec<Vec<u64>> = Vec::new();
    let mut valid_counts: Vec<Vec<u64>> = Vec::new();
    for file in 0..bound.files {
        let universe = statements(
            bound.forms,
            bound.names,
            bound.files,
            file,
            bound.self_targets,
        );
        let all = subsets(&universe, bound.max_per_file);
        let mut raw = vec![0u64; bound.max_per_file + 1];
        let mut valid = vec![0u64; bound.max_per_file + 1];
        let mut kept = Vec::new();
        for option in all {
            raw[option.len()] += 1;
            if !has_duplicate_declaration(&option) {
                valid[option.len()] += 1;
                kept.push(FileOption::new(option));
            }
        }
        raw_counts.push(raw);
        valid_counts.push(valid);
        options.push(kept);
    }

    let mut units: Vec<(usize, usize)> = Vec::new();
    for (i0, first) in options[0].iter().enumerate() {
        for (i1, second) in options[1].iter().enumerate() {
            if first.stmts.len() + second.stmts.len() <= bound.max_total
                && may_resolve(&options, &[i0, i1])
            {
                units.push((i0, i1));
            }
        }
    }

    let next_unit = AtomicUsize::new(0);
    let merged = Mutex::new((Stats::default(), BTreeMap::<Vec<Form>, Violation>::new()));
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    const CHUNK: usize = 8;
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                let mut stats = Stats::default();
                let mut found = BTreeMap::new();
                loop {
                    let start = next_unit.fetch_add(CHUNK, Ordering::Relaxed);
                    if start >= units.len() {
                        break;
                    }
                    for &(i0, i1) in &units[start..(start + CHUNK).min(units.len())] {
                        let budget = bound.max_total
                            - options[0][i0].stmts.len()
                            - options[1][i1].stmts.len();
                        let mut chosen = vec![i0, i1];
                        walk(
                            &options,
                            2,
                            budget,
                            &mut chosen,
                            &mut stats,
                            &mut |chosen, stats| {
                                let project: Project = chosen
                                    .iter()
                                    .enumerate()
                                    .map(|(file, &index)| options[file][index].stmts.clone())
                                    .collect();
                                let exports = oracle::exports(&project);
                                if !oracle::names_resolve(&project, &exports) {
                                    return;
                                }
                                if !is_canonical(&project) {
                                    stats.renamings += 1;
                                    return;
                                }
                                check_project(&project, &exports, stats, &mut found);
                            },
                        );
                    }
                }
                let mut guard = merged.lock().expect("merge lock");
                guard.0.add(&stats);
                for (signature, violation) in found {
                    match guard.1.get(&signature) {
                        Some(best) if best.sort_key() <= violation.sort_key() => {}
                        _ => {
                            guard.1.insert(signature, violation);
                        }
                    }
                }
            });
        }
    });

    let (mut stats, found) = merged.into_inner().expect("merge lock");
    stats.raw_projects = combinations(&raw_counts, bound.max_total);
    let valid_combinations = combinations(&valid_counts, bound.max_total);
    stats.duplicate_declarations = stats.raw_projects - valid_combinations;
    stats.unresolved_names = valid_combinations - stats.renamings - stats.projects;
    let mut violations: Vec<Violation> = found.into_values().collect();
    violations.sort_by_key(Violation::sort_key);
    Report {
        label: bound.describe(),
        threads,
        stats,
        seconds: started.elapsed().as_secs_f64(),
        violations,
    }
}
