//! Reference oracle: symbol-level dependency closure over a project model.
//!
//! Nodes are the body of a file and each exported name of a file. A named
//! re-export does not make the importer depend on the body of the source
//! module. This matches soll's design and the check cannot cover it.

use crate::model::{Project, Stmt, DEFAULT};

const NODES_PER_FILE: usize = 4;

fn body(file: usize) -> u64 {
    1 << (file * NODES_PER_FILE)
}

fn name_node(file: usize, name: u8) -> u64 {
    1 << (file * NODES_PER_FILE + 1 + name as usize)
}

fn all_nodes(file: usize, exports: &[u8]) -> u64 {
    body(file) | ((exports[file] as u64) << (file * NODES_PER_FILE + 1))
}

fn target(file: usize, name: u8, exports: &[u8]) -> u64 {
    if exports[file] & (1 << name) != 0 {
        name_node(file, name)
    } else {
        all_nodes(file, exports)
    }
}

/// Names each file exports, as a bit mask per file. Re-exports count only when
/// the source module exports the name, so cyclic re-exports do not resolve.
pub fn exports(project: &Project) -> Vec<u8> {
    let mut exports = vec![0u8; project.len()];
    loop {
        let mut grew = false;
        for (file, stmts) in project.iter().enumerate() {
            let mut bits = exports[file];
            for stmt in stmts {
                match *stmt {
                    Stmt::LocalExport(n) => bits |= 1 << n,
                    Stmt::ReExport { from, name } => {
                        if exports[from as usize] & (1 << name) != 0 {
                            bits |= 1 << name;
                        }
                    }
                    Stmt::ReExportAs {
                        from,
                        name,
                        exported,
                    } => {
                        if exports[from as usize] & (1 << name) != 0 {
                            bits |= 1 << exported;
                        }
                    }
                    Stmt::ReExportBoth { from } => bits |= exports[from as usize] & 0b011,
                    Stmt::ReExportStar { from } => bits |= exports[from as usize],
                    Stmt::ReExportNamespace { exported, .. } => bits |= 1 << exported,
                    _ => {}
                }
            }
            if bits != exports[file] {
                exports[file] = bits;
                grew = true;
            }
        }
        if !grew {
            return exports;
        }
    }
}

/// A project type-checks when each imported or re-exported name resolves.
pub fn names_resolve(project: &Project, exports: &[u8]) -> bool {
    let exported = |from: u8, name: u8| exports[from as usize] & (1 << name) != 0;
    project.iter().flatten().all(|stmt| match *stmt {
        Stmt::Import { from, name }
        | Stmt::ImportAs { from, name }
        | Stmt::ReExport { from, name }
        | Stmt::ReExportAs { from, name, .. } => exported(from, name),
        Stmt::ImportDefault { from } => exported(from, DEFAULT),
        Stmt::ImportDefaultAndNamed { from, name } => {
            exported(from, DEFAULT) && exported(from, name)
        }
        Stmt::ImportBoth { from } | Stmt::ReExportBoth { from } => {
            exported(from, 0) && exported(from, 1)
        }
        _ => true,
    })
}

/// Files that depend, transitively, on a node of the changed file.
pub fn affected(project: &Project, exports: &[u8], changed: usize) -> Vec<bool> {
    let files = project.len();
    let mut depends_on = vec![0u64; files * NODES_PER_FILE];
    for (file, stmts) in project.iter().enumerate() {
        for stmt in stmts {
            match *stmt {
                Stmt::LocalExport(n) => {
                    depends_on[file * NODES_PER_FILE + 1 + n as usize] |= body(file)
                }
                Stmt::Import { from, name } | Stmt::ImportAs { from, name } => {
                    depends_on[file * NODES_PER_FILE] |= target(from as usize, name, exports)
                }
                Stmt::ImportDefault { from } => {
                    depends_on[file * NODES_PER_FILE] |= target(from as usize, DEFAULT, exports)
                }
                Stmt::ImportDefaultAndNamed { from, name } => {
                    depends_on[file * NODES_PER_FILE] |= target(from as usize, DEFAULT, exports)
                        | target(from as usize, name, exports)
                }
                Stmt::ImportBoth { from } => {
                    depends_on[file * NODES_PER_FILE] |=
                        target(from as usize, 0, exports) | target(from as usize, 1, exports)
                }
                Stmt::ReExportBoth { from } => {
                    for n in 0..=1 {
                        depends_on[file * NODES_PER_FILE + 1 + n as usize] |=
                            target(from as usize, n, exports)
                    }
                }
                Stmt::ImportNamespace { from } | Stmt::ImportSideEffect { from } => {
                    depends_on[file * NODES_PER_FILE] |= all_nodes(from as usize, exports)
                }
                Stmt::ReExport { from, name } => {
                    depends_on[file * NODES_PER_FILE + 1 + name as usize] |=
                        target(from as usize, name, exports)
                }
                Stmt::ReExportAs {
                    from,
                    name,
                    exported,
                } => {
                    depends_on[file * NODES_PER_FILE + 1 + exported as usize] |=
                        target(from as usize, name, exports)
                }
                Stmt::ReExportNamespace { from, exported } => {
                    depends_on[file * NODES_PER_FILE + 1 + exported as usize] |=
                        all_nodes(from as usize, exports)
                }
                Stmt::ReExportStar { from } => {
                    for n in 0..=DEFAULT {
                        if exports[from as usize] & (1 << n) != 0 {
                            depends_on[file * NODES_PER_FILE + 1 + n as usize] |=
                                name_node(from as usize, n)
                        }
                    }
                }
            }
        }
    }

    let mut changed_nodes = all_nodes(changed, exports);
    loop {
        let before = changed_nodes;
        for (node, deps) in depends_on.iter().enumerate() {
            if deps & changed_nodes != 0 {
                changed_nodes |= 1 << node;
            }
        }
        if changed_nodes == before {
            break;
        }
    }
    (0..files)
        .map(|file| changed_nodes & (0xF << (file * NODES_PER_FILE)) != 0)
        .collect()
}
