//! Maven workspace discovery.
//!
//! Parses `pom.xml` files to discover Maven workspace modules and builds a
//! [`WorkspaceTopology`]. Implements the [`WorkspaceDiscovery`] trait from
//! `filescope-core`.
//!
//! # Why pure XML parsing
//!
//! Maven workspace structure is fully described by static `pom.xml` files, so
//! no JVM invocation is needed. `quick-xml` provides a low-overhead streaming
//! XML reader that handles real-world Maven POMs, including those with
//! `xmlns` namespace declarations.

use std::path::{Path, PathBuf};

use filescope_core::{
    error::DiagnosticBag,
    vfs::Vfs,
    workspace::{WorkspaceDiscovery, WorkspacePackage, WorkspaceTopology},
};
use quick_xml::events::Event;
use quick_xml::Reader;

/// Maven workspace discovery implementation.
///
/// Reads `pom.xml` from the workspace root, extracts the `<modules>` list,
/// and reads each module's `pom.xml` to build a [`WorkspaceTopology`].
///
/// When the root `pom.xml` has no `<modules>`, the project is treated as a
/// single-module project and a single [`WorkspacePackage`] is returned with
/// path `"."`.
///
/// Returns an empty topology (not an error) when no `pom.xml` exists at the
/// root, enabling language auto-detection to safely probe for Maven projects.
#[derive(Debug)]
pub struct MavenWorkspaceDiscovery;

impl WorkspaceDiscovery for MavenWorkspaceDiscovery {
    /// Discovers all Maven modules under `root` and returns the workspace topology.
    ///
    /// Reads `root/pom.xml` to determine whether this is a single-module or
    /// multi-module (reactor) project. For multi-module projects, each module
    /// directory is visited and its `pom.xml` is parsed. Missing module POMs are
    /// silently skipped so that partial projects remain usable.
    ///
    /// All file access goes through `vfs` — no `std::fs` calls are made.
    fn discover(&self, root: &Path, vfs: &dyn Vfs) -> Result<WorkspaceTopology, DiagnosticBag> {
        let root_pom = root.join("pom.xml");

        // Return empty topology when no pom.xml exists (safe probe for Maven projects).
        if !vfs.is_file(&root_pom) {
            return Ok(WorkspaceTopology::empty());
        }

        let root_pom_content = match vfs.read_to_string(&root_pom) {
            Ok(c) => c,
            Err(_) => return Ok(WorkspaceTopology::empty()),
        };

        let root_parsed = parse_pom(&root_pom_content);

        // Single-module project: no <modules> list.
        if root_parsed.modules.is_empty() {
            let group_id = root_parsed.group_id.unwrap_or_default();
            let artifact_id = root_parsed.artifact_id.unwrap_or_default();
            let name = format!("{}:{}", group_id, artifact_id);
            let pkg = WorkspacePackage {
                name,
                path: PathBuf::from("."),
                main_entry: None,
                source_entry: None,
            };
            return Ok(WorkspaceTopology::new(root.to_path_buf(), vec![pkg]));
        }

        // Multi-module project: parse each module pom.xml.
        let mut packages = Vec::new();
        for module_path in &root_parsed.modules {
            let module_dir = root.join(module_path);
            let module_pom = module_dir.join("pom.xml");

            let module_content = match vfs.read_to_string(&module_pom) {
                Ok(c) => c,
                // Missing module pom.xml: skip silently rather than failing.
                Err(_) => continue,
            };

            let module_parsed = parse_pom(&module_content);

            // groupId inherits from <parent><groupId> when not explicitly set.
            let group_id = module_parsed
                .group_id
                .or(module_parsed.parent_group_id)
                .unwrap_or_default();
            let artifact_id = module_parsed.artifact_id.unwrap_or_default();
            let name = format!("{}:{}", group_id, artifact_id);

            packages.push(WorkspacePackage {
                name,
                path: PathBuf::from(module_path),
                main_entry: None,
                source_entry: None,
            });
        }

        Ok(WorkspaceTopology::new(root.to_path_buf(), packages))
    }
}

/// Parsed representation of a single pom.xml file.
///
/// Only the fields needed for workspace topology are extracted.
/// Full Maven POM semantics (dependency management, plugins, etc.) are out
/// of scope for the workspace provider.
#[derive(Debug, Default)]
struct ParsedPom {
    /// Value of the top-level `<groupId>` element.
    group_id: Option<String>,
    /// Value of the `<parent><groupId>` element, used for inheritance.
    parent_group_id: Option<String>,
    /// Value of the `<artifactId>` element.
    artifact_id: Option<String>,
    /// Values of `<modules><module>` elements.
    modules: Vec<String>,
}

/// Parses a pom.xml string and extracts workspace-relevant fields.
///
/// Uses quick-xml's streaming reader to avoid loading the full XML DOM into
/// memory. Handles Maven POMs with `xmlns` namespace declarations by stripping
/// the namespace prefix from local tag names before matching.
fn parse_pom(content: &str) -> ParsedPom {
    let mut result = ParsedPom::default();
    let mut reader = Reader::from_str(content);
    reader.config_mut().trim_text(true);

    // Depth tracking for scoped element recognition.
    // Depth 0 = outside <project>.
    // Depth 1 = <project> itself.
    // Depth 2 = direct children of <project> (groupId, artifactId, modules, parent).
    // Depth 3 = children of <parent> or <modules>.
    let mut depth: u32 = 0;
    let mut in_parent = false;
    let mut in_modules = false;
    // The tag name whose text content we are currently capturing.
    let mut capture_tag: Option<CaptureTarget> = None;

    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                depth += 1;
                let local_name = local_name_of(&e);
                match (depth, local_name.as_str()) {
                    // Depth 2: direct children of <project>
                    (2, "parent") => in_parent = true,
                    (2, "modules") => in_modules = true,
                    (2, "groupId") => {
                        capture_tag = Some(CaptureTarget::GroupId);
                    }
                    (2, "artifactId") => {
                        capture_tag = Some(CaptureTarget::ArtifactId);
                    }
                    // Depth 3 inside <parent>
                    (3, "groupId") if in_parent => {
                        capture_tag = Some(CaptureTarget::ParentGroupId);
                    }
                    // Depth 3 inside <modules>
                    (3, "module") if in_modules => {
                        capture_tag = Some(CaptureTarget::Module);
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(e)) => {
                if let Some(target) = &capture_tag {
                    if let Ok(text) = e.decode() {
                        let value = text.trim().to_string();
                        if !value.is_empty() {
                            match target {
                                CaptureTarget::GroupId => result.group_id = Some(value),
                                CaptureTarget::ParentGroupId => {
                                    result.parent_group_id = Some(value)
                                }
                                CaptureTarget::ArtifactId => result.artifact_id = Some(value),
                                CaptureTarget::Module => result.modules.push(value),
                            }
                        }
                    }
                }
            }
            Ok(Event::End(e)) => {
                let local_name = local_name_str(e.name().as_ref());
                match (depth, local_name.as_str()) {
                    (2, "parent") => {
                        in_parent = false;
                    }
                    (2, "modules") => {
                        in_modules = false;
                    }
                    _ => {}
                }
                capture_tag = None;
                depth = depth.saturating_sub(1);
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    result
}

/// Which pom.xml field is currently being captured from text content.
#[derive(Debug, Clone, Copy)]
enum CaptureTarget {
    GroupId,
    ParentGroupId,
    ArtifactId,
    Module,
}

/// Returns the local name of a start element, stripping any namespace prefix.
///
/// Maven POMs may carry `xmlns="http://maven.apache.org/POM/4.0.0"`, which
/// causes quick-xml to report tag names with namespace prefixes in some
/// configurations. We strip the prefix to keep matching simple.
fn local_name_of(e: &quick_xml::events::BytesStart<'_>) -> String {
    local_name_str(e.name().as_ref())
}

/// Converts a raw XML name byte slice to a local name string, stripping any
/// namespace prefix (the part before the first `:`).
fn local_name_str(raw: &[u8]) -> String {
    let s = std::str::from_utf8(raw).unwrap_or("");
    // Strip namespace prefix if present (e.g. "ns:groupId" → "groupId").
    if let Some(pos) = s.find(':') {
        s[pos + 1..].to_string()
    } else {
        s.to_string()
    }
}
