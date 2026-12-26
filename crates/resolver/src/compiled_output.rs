use rustc_hash::FxHashMap;
use soll_core::jsonc::strip_jsonc;

const MAX_EXTENDS_DEPTH: usize = 10;

const SOURCE_EXTENSIONS: [(&str, &[&str]); 3] = [
    (".js", &[".ts", ".tsx", ".mts"]),
    (".mjs", &[".mts"]),
    (".cjs", &[".cts"]),
];

pub fn is_compiled_script(path: &str) -> bool {
    SOURCE_EXTENSIONS
        .iter()
        .any(|(extension, _)| path.ends_with(extension))
}

pub fn is_tsconfig_name(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name == "tsconfig.json" || (name.starts_with("tsconfig.") && name.ends_with(".json"))
}

#[derive(Debug, Default)]
pub struct CompiledOutputMap {
    source_roots: FxHashMap<String, Vec<String>>,
}

#[derive(Default)]
struct OutputOptions {
    out_dir: Option<String>,
    root_dir: Option<String>,
    include: Option<Vec<String>>,
}

impl CompiledOutputMap {
    pub fn build<'a>(
        tsconfigs: impl Iterator<Item = &'a str>,
        read: impl Fn(&str) -> Option<String>,
    ) -> Self {
        let mut source_roots: FxHashMap<String, Vec<String>> = FxHashMap::default();
        for tsconfig in tsconfigs {
            let options = options_of(tsconfig, &read, 0);
            let Some(out_dir) = options.out_dir else {
                continue;
            };
            let roots = source_roots.entry(out_dir).or_default();
            let candidates = match options.root_dir {
                Some(root_dir) => vec![root_dir],
                None => {
                    let mut candidates = vec![parent_of(tsconfig).to_string()];
                    candidates.extend(common_folder(options.include.as_deref().unwrap_or(&[])));
                    candidates
                }
            };
            for candidate in candidates {
                if !roots.contains(&candidate) {
                    roots.push(candidate);
                }
            }
        }
        for roots in source_roots.values_mut() {
            roots.sort_unstable();
        }
        Self { source_roots }
    }

    pub fn is_empty(&self) -> bool {
        self.source_roots.is_empty()
    }

    pub fn sources_of(&self, compiled: &str) -> Vec<String> {
        let Some((stem, extensions)) = split_compiled(compiled) else {
            return Vec::new();
        };
        let mut sources = Vec::new();
        push_with_extensions(&mut sources, stem, extensions);
        let mut folder = parent_of(compiled);
        loop {
            if let Some(roots) = self.source_roots.get(folder) {
                let relative = stem
                    .strip_prefix(folder)
                    .map_or(stem, |rest| rest.trim_start_matches('/'));
                for root in roots {
                    push_with_extensions(&mut sources, &join(root, relative), extensions);
                }
            }
            if folder.is_empty() {
                break;
            }
            folder = parent_of(folder);
        }
        sources
    }
}

fn split_compiled(path: &str) -> Option<(&str, &'static [&'static str])> {
    SOURCE_EXTENSIONS
        .iter()
        .find_map(|(extension, sources)| path.strip_suffix(extension).map(|stem| (stem, *sources)))
}

fn push_with_extensions(sources: &mut Vec<String>, stem: &str, extensions: &[&str]) {
    for extension in extensions {
        let source = format!("{stem}{extension}");
        if !sources.contains(&source) {
            sources.push(source);
        }
    }
}

fn parent_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

fn join(directory: &str, relative: &str) -> String {
    if directory.is_empty() {
        relative.to_string()
    } else {
        format!("{directory}/{relative}")
    }
}

fn resolve_in(config: &str, value: &str) -> Option<String> {
    let mut segments: Vec<&str> = parent_of(config)
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    for part in value.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            part => segments.push(part),
        }
    }
    Some(segments.join("/"))
}

fn options_of(config: &str, read: &impl Fn(&str) -> Option<String>, depth: usize) -> OutputOptions {
    let Some(raw) = read(config)
        .and_then(|content| serde_json::from_str::<serde_json::Value>(&strip_jsonc(&content)).ok())
    else {
        return OutputOptions::default();
    };
    let mut inherited = match raw.get("extends").and_then(|value| value.as_str()) {
        Some(extends) if depth < MAX_EXTENDS_DEPTH && extends.starts_with('.') => {
            let with_extension = if extends.ends_with(".json") {
                extends.to_string()
            } else {
                format!("{extends}.json")
            };
            resolve_in(config, &with_extension)
                .map(|parent| options_of(&parent, read, depth + 1))
                .unwrap_or_default()
        }
        _ => OutputOptions::default(),
    };
    let directory = |name: &str| {
        raw.get("compilerOptions")
            .and_then(|options| options.get(name))
            .and_then(|value| value.as_str())
            .and_then(|value| resolve_in(config, value))
    };
    if let Some(out_dir) = directory("outDir") {
        inherited.out_dir = Some(out_dir);
    }
    if let Some(root_dir) = directory("rootDir") {
        inherited.root_dir = Some(root_dir);
    }
    if let Some(include) = raw.get("include").and_then(|value| value.as_array()) {
        inherited.include = Some(
            include
                .iter()
                .filter_map(|entry| entry.as_str())
                .filter_map(|entry| include_folder(config, entry))
                .collect(),
        );
    }
    inherited
}

fn include_folder(config: &str, entry: &str) -> Option<String> {
    let mut segments: Vec<&str> = entry
        .split('/')
        .take_while(|segment| !segment.contains(['*', '?']))
        .collect();
    if segments
        .last()
        .is_some_and(|last| last.contains('.') && *last != "." && *last != "..")
    {
        segments.pop();
    }
    resolve_in(config, &segments.join("/"))
}

fn common_folder(folders: &[String]) -> Option<String> {
    let mut common: Option<Vec<&str>> = None;
    for folder in folders {
        let segments: Vec<&str> = folder.split('/').filter(|part| !part.is_empty()).collect();
        common = Some(match common {
            None => segments,
            Some(known) => known
                .iter()
                .zip(&segments)
                .take_while(|(left, right)| left == right)
                .map(|(left, _)| *left)
                .collect(),
        });
    }
    common.map(|segments| segments.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(files: &[(&str, &str)]) -> CompiledOutputMap {
        let read = |path: &str| {
            files
                .iter()
                .find(|(name, _)| *name == path)
                .map(|(_, content)| content.to_string())
        };
        CompiledOutputMap::build(files.iter().map(|(name, _)| *name), read)
    }

    #[test]
    fn sibling_sources_come_for_each_compiled_extension() {
        let map = CompiledOutputMap::default();
        assert_eq!(
            map.sources_of("a/b.js"),
            ["a/b.ts", "a/b.tsx", "a/b.mts"].map(String::from)
        );
        assert_eq!(map.sources_of("a/b.mjs"), ["a/b.mts"].map(String::from));
        assert_eq!(map.sources_of("a/b.cjs"), ["a/b.cts"].map(String::from));
        assert!(map.sources_of("a/b.json").is_empty());
    }

    #[test]
    fn root_dir_maps_the_output_folder() {
        let map = map(&[(
            "pkg/tsconfig.json",
            r#"{ "compilerOptions": { "outDir": "dist", "rootDir": "src" } }"#,
        )]);
        assert!(map
            .sources_of("pkg/dist/deep/x.js")
            .contains(&"pkg/src/deep/x.ts".to_string()));
    }

    #[test]
    fn include_folder_maps_the_output_folder_without_a_root_dir() {
        let map = map(&[(
            "tsconfig.json",
            r#"{ "compilerOptions": { "outDir": "build" }, "include": ["app/**/*", "app/extra"] }"#,
        )]);
        let sources = map.sources_of("build/x.js");
        assert!(sources.contains(&"app/x.ts".to_string()));
        assert!(sources.contains(&"x.ts".to_string()));
    }

    #[test]
    fn extended_options_resolve_against_the_config_that_sets_them() {
        let map = map(&[
            ("pkg/tsconfig.json", r#"{ "extends": "./base" }"#),
            (
                "pkg/base.json",
                r#"{ "compilerOptions": { "outDir": "lib", "rootDir": "source" } }"#,
            ),
        ]);
        assert!(map
            .sources_of("pkg/lib/x.js")
            .contains(&"pkg/source/x.ts".to_string()));
    }

    #[test]
    fn output_folder_outside_the_repository_maps_nothing() {
        let map = map(&[(
            "pkg/tsconfig.json",
            r#"{ "compilerOptions": { "outDir": "../../out" } }"#,
        )]);
        assert!(map.is_empty());
    }
}
