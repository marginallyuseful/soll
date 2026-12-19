//! Statement model of a small TypeScript project and its rendering to source text.

pub const DEFAULT: u8 = 2;

const NAMES: [&str; 3] = ["a", "b", "default"];

pub fn name(n: u8) -> &'static str {
    NAMES[n as usize]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Form {
    LocalExport,
    Import,
    ImportAs,
    ImportDefault,
    ImportDefaultAndNamed,
    ImportBoth,
    ImportNamespace,
    ImportSideEffect,
    ReExport,
    ReExportAs,
    ReExportBoth,
    ReExportStar,
    ReExportNamespace,
}

pub const ALL_FORMS: [Form; 13] = [
    Form::LocalExport,
    Form::Import,
    Form::ImportAs,
    Form::ImportDefault,
    Form::ImportDefaultAndNamed,
    Form::ImportBoth,
    Form::ImportNamespace,
    Form::ImportSideEffect,
    Form::ReExport,
    Form::ReExportAs,
    Form::ReExportBoth,
    Form::ReExportStar,
    Form::ReExportNamespace,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stmt {
    LocalExport(u8),
    Import { from: u8, name: u8 },
    ImportAs { from: u8, name: u8 },
    ImportDefault { from: u8 },
    ImportDefaultAndNamed { from: u8, name: u8 },
    ImportBoth { from: u8 },
    ImportNamespace { from: u8 },
    ImportSideEffect { from: u8 },
    ReExport { from: u8, name: u8 },
    ReExportAs { from: u8, name: u8, exported: u8 },
    ReExportBoth { from: u8 },
    ReExportStar { from: u8 },
    ReExportNamespace { from: u8, exported: u8 },
}

pub type Project = Vec<Vec<Stmt>>;

impl Stmt {
    pub fn form(&self) -> Form {
        match self {
            Stmt::LocalExport(_) => Form::LocalExport,
            Stmt::Import { .. } => Form::Import,
            Stmt::ImportAs { .. } => Form::ImportAs,
            Stmt::ImportDefault { .. } => Form::ImportDefault,
            Stmt::ImportDefaultAndNamed { .. } => Form::ImportDefaultAndNamed,
            Stmt::ImportBoth { .. } => Form::ImportBoth,
            Stmt::ImportNamespace { .. } => Form::ImportNamespace,
            Stmt::ImportSideEffect { .. } => Form::ImportSideEffect,
            Stmt::ReExport { .. } => Form::ReExport,
            Stmt::ReExportAs { .. } => Form::ReExportAs,
            Stmt::ReExportBoth { .. } => Form::ReExportBoth,
            Stmt::ReExportStar { .. } => Form::ReExportStar,
            Stmt::ReExportNamespace { .. } => Form::ReExportNamespace,
        }
    }

    pub fn target(&self) -> Option<usize> {
        match *self {
            Stmt::LocalExport(_) => None,
            Stmt::Import { from, .. }
            | Stmt::ImportAs { from, .. }
            | Stmt::ImportDefault { from }
            | Stmt::ImportDefaultAndNamed { from, .. }
            | Stmt::ImportBoth { from }
            | Stmt::ImportNamespace { from }
            | Stmt::ImportSideEffect { from }
            | Stmt::ReExport { from, .. }
            | Stmt::ReExportAs { from, .. }
            | Stmt::ReExportBoth { from }
            | Stmt::ReExportStar { from }
            | Stmt::ReExportNamespace { from, .. } => Some(from as usize),
        }
    }

    fn exported_names(&self) -> u8 {
        match *self {
            Stmt::LocalExport(n) | Stmt::ReExport { name: n, .. } => 1 << n,
            Stmt::ReExportAs { exported, .. } | Stmt::ReExportNamespace { exported, .. } => {
                1 << exported
            }
            Stmt::ReExportBoth { .. } => 0b011,
            _ => 0,
        }
    }

    fn plain_bindings(&self) -> u8 {
        match *self {
            Stmt::LocalExport(n) if n != DEFAULT => 1 << n,
            Stmt::Import { name, .. } | Stmt::ImportDefaultAndNamed { name, .. } => 1 << name,
            Stmt::ImportBoth { .. } => 0b011,
            _ => 0,
        }
    }

    /// The same statement after renaming files by `files` and swapping the names a and b.
    pub fn relabel(&self, files: &[u8], swap_names: bool) -> Stmt {
        let name = |n: u8| if swap_names && n != DEFAULT { 1 - n } else { n };
        let file = |f: u8| files[f as usize];
        match *self {
            Stmt::LocalExport(n) => Stmt::LocalExport(name(n)),
            Stmt::Import { from, name: n } => Stmt::Import {
                from: file(from),
                name: name(n),
            },
            Stmt::ImportAs { from, name: n } => Stmt::ImportAs {
                from: file(from),
                name: name(n),
            },
            Stmt::ImportDefault { from } => Stmt::ImportDefault { from: file(from) },
            Stmt::ImportDefaultAndNamed { from, name: n } => Stmt::ImportDefaultAndNamed {
                from: file(from),
                name: name(n),
            },
            Stmt::ImportBoth { from } => Stmt::ImportBoth { from: file(from) },
            Stmt::ImportNamespace { from } => Stmt::ImportNamespace { from: file(from) },
            Stmt::ImportSideEffect { from } => Stmt::ImportSideEffect { from: file(from) },
            Stmt::ReExport { from, name: n } => Stmt::ReExport {
                from: file(from),
                name: name(n),
            },
            Stmt::ReExportAs {
                from,
                name: n,
                exported,
            } => Stmt::ReExportAs {
                from: file(from),
                name: name(n),
                exported: name(exported),
            },
            Stmt::ReExportBoth { from } => Stmt::ReExportBoth { from: file(from) },
            Stmt::ReExportStar { from } => Stmt::ReExportStar { from: file(from) },
            Stmt::ReExportNamespace { from, exported } => Stmt::ReExportNamespace {
                from: file(from),
                exported: name(exported),
            },
        }
    }

    pub fn render(&self, position: usize) -> String {
        match *self {
            Stmt::LocalExport(DEFAULT) => "export default 1;".to_owned(),
            Stmt::LocalExport(n) => format!("export const {} = 1;", name(n)),
            Stmt::Import { from, name: n } => format!("import {{ {} }} from './f{from}';", name(n)),
            Stmt::ImportAs { from, name: n } => {
                format!("import {{ {} as l{position} }} from './f{from}';", name(n))
            }
            Stmt::ImportDefault { from } => format!("import D{position} from './f{from}';"),
            Stmt::ImportDefaultAndNamed { from, name: n } => {
                format!("import D{position}, {{ {} }} from './f{from}';", name(n))
            }
            Stmt::ImportBoth { from } => format!("import {{ a, b }} from './f{from}';"),
            Stmt::ImportNamespace { from } => {
                format!("import * as ns{position} from './f{from}';")
            }
            Stmt::ImportSideEffect { from } => format!("import './f{from}';"),
            Stmt::ReExport { from, name: n } => {
                format!("export {{ {} }} from './f{from}';", name(n))
            }
            Stmt::ReExportAs {
                from,
                name: n,
                exported,
            } => format!(
                "export {{ {} as {} }} from './f{from}';",
                name(n),
                name(exported)
            ),
            Stmt::ReExportBoth { from } => format!("export {{ a, b }} from './f{from}';"),
            Stmt::ReExportStar { from } => format!("export * from './f{from}';"),
            Stmt::ReExportNamespace { from, exported } => {
                format!("export * as {} from './f{from}';", name(exported))
            }
        }
    }
}

pub fn render_file(stmts: &[Stmt]) -> String {
    stmts
        .iter()
        .enumerate()
        .map(|(position, stmt)| stmt.render(position))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn render_project(project: &Project) -> Vec<String> {
    project.iter().map(|stmts| render_file(stmts)).collect()
}

pub fn has_duplicate_declaration(stmts: &[Stmt]) -> bool {
    let mut exported = 0u8;
    let mut bound = 0u8;
    for stmt in stmts {
        if exported & stmt.exported_names() != 0 || bound & stmt.plain_bindings() != 0 {
            return true;
        }
        exported |= stmt.exported_names();
        bound |= stmt.plain_bindings();
    }
    false
}

pub fn statements(
    forms: &[Form],
    names: &[u8],
    files: usize,
    file: usize,
    self_targets: bool,
) -> Vec<Stmt> {
    let targets: Vec<u8> = (0..files)
        .filter(|&t| self_targets || t != file)
        .map(|t| t as u8)
        .collect();
    let importable: Vec<u8> = names.iter().copied().filter(|&n| n != DEFAULT).collect();
    let mut out = Vec::new();
    for &form in forms {
        match form {
            Form::LocalExport => out.extend(names.iter().map(|&n| Stmt::LocalExport(n))),
            Form::Import => {
                for &from in &targets {
                    out.extend(importable.iter().map(|&name| Stmt::Import { from, name }));
                }
            }
            Form::ImportAs => {
                for &from in &targets {
                    out.extend(names.iter().map(|&name| Stmt::ImportAs { from, name }));
                }
            }
            Form::ImportDefault => {
                out.extend(targets.iter().map(|&from| Stmt::ImportDefault { from }))
            }
            Form::ImportDefaultAndNamed => {
                for &from in &targets {
                    out.extend(
                        importable
                            .iter()
                            .map(|&name| Stmt::ImportDefaultAndNamed { from, name }),
                    );
                }
            }
            Form::ImportBoth => {
                if names.contains(&0) && names.contains(&1) {
                    out.extend(targets.iter().map(|&from| Stmt::ImportBoth { from }));
                }
            }
            Form::ImportNamespace => {
                out.extend(targets.iter().map(|&from| Stmt::ImportNamespace { from }))
            }
            Form::ImportSideEffect => {
                out.extend(targets.iter().map(|&from| Stmt::ImportSideEffect { from }))
            }
            Form::ReExport => {
                for &from in &targets {
                    out.extend(names.iter().map(|&name| Stmt::ReExport { from, name }));
                }
            }
            Form::ReExportAs => {
                for &from in &targets {
                    for &name in names {
                        for &exported in names.iter().filter(|&&e| e != name) {
                            out.push(Stmt::ReExportAs {
                                from,
                                name,
                                exported,
                            });
                        }
                    }
                }
            }
            Form::ReExportBoth => {
                if names.contains(&0) && names.contains(&1) {
                    out.extend(targets.iter().map(|&from| Stmt::ReExportBoth { from }));
                }
            }
            Form::ReExportStar => {
                out.extend(targets.iter().map(|&from| Stmt::ReExportStar { from }))
            }
            Form::ReExportNamespace => {
                for &from in &targets {
                    out.extend(
                        names
                            .iter()
                            .map(|&exported| Stmt::ReExportNamespace { from, exported }),
                    );
                }
            }
        }
    }
    out
}

/// A project is canonical when no renaming of files, and no swap of the names
/// a and b, gives a smaller project. Soll treats files and these two names
/// alike, so one canonical project stands for all of its renamings.
pub fn is_canonical(project: &Project) -> bool {
    let sorted: Project = project
        .iter()
        .map(|stmts| {
            let mut stmts = stmts.clone();
            stmts.sort();
            stmts
        })
        .collect();
    let mut order: Vec<u8> = (0..project.len() as u8).collect();
    let mut canonical = true;
    permute(&mut order, 0, &mut |files| {
        for swap_names in [false, true] {
            if !canonical {
                return;
            }
            let mut renamed: Project = vec![Vec::new(); sorted.len()];
            for (file, stmts) in sorted.iter().enumerate() {
                let mut moved: Vec<Stmt> = stmts
                    .iter()
                    .map(|stmt| stmt.relabel(files, swap_names))
                    .collect();
                moved.sort();
                renamed[files[file] as usize] = moved;
            }
            if renamed < sorted {
                canonical = false;
            }
        }
    });
    canonical
}

fn permute(items: &mut Vec<u8>, from: usize, visit: &mut dyn FnMut(&[u8])) {
    if from == items.len() {
        visit(items);
        return;
    }
    for index in from..items.len() {
        items.swap(from, index);
        permute(items, from + 1, visit);
        items.swap(from, index);
    }
}
