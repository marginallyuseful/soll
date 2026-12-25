import pathlib

path = pathlib.Path("crates/graph/src/input_digest.rs")
text = path.read_text()


def swap(old, new):
    global text
    assert text.count(old) == 1, old
    text = text.replace(old, new)


def stamp(label, extra=""):
    return f'eprintln!("T {label} {{:.2?}} {extra}", clock.elapsed()); let clock = std::time::Instant::now();\n    '


swap(
    "    let mut configs = BTreeSet::new();\n",
    "    let total = std::time::Instant::now();\n    let clock = std::time::Instant::now();\n"
    "    let mut extends = std::time::Duration::ZERO;\n    let mut beyond = std::time::Duration::ZERO;\n"
    "    let mut names = 0;\n    let mut configs = BTreeSet::new();\n",
)
swap(
    "            configs.extend(extends_targets(path, inputs.vfs));\n            if reads_beyond_extends_targets(path, inputs.vfs) {\n",
    "            names += 1;\n            let step = std::time::Instant::now();\n"
    "            configs.extend(extends_targets(path, inputs.vfs));\n            extends += step.elapsed();\n"
    "            let step = std::time::Instant::now();\n"
    "            let far = reads_beyond_extends_targets(path, inputs.vfs);\n            beyond += step.elapsed();\n"
    "            if far {\n                eprintln!(\"T beyond-config {}\", path.display());\n",
)
swap(
    "    configs.extend(replayed_config_inputs(inputs, &tsconfigs));\n",
    "    eprintln!(\"T extends_targets {extends:.2?} reads_beyond {beyond:.2?} configs-by-name {names} beyond {} files {}\", tsconfigs.len(), inputs.files.len());\n    "
    + stamp("name-scan")
    + "configs.extend(replayed_config_inputs(inputs, &tsconfigs));\n    "
    + stamp("replay")
    + "\n",
)
swap(
    "    let unindexed: Vec<&PathBuf> = match inputs.index {\n",
    "    " + stamp("digest-configs") + "let unindexed: Vec<&PathBuf> = match inputs.index {\n",
)
swap(
    "    let graph = resolution\n",
    "    " + stamp("unindexed") + "eprintln!(\"T unindexed-count {}\", unindexed.len());\n    let graph = resolution\n",
)
swap(
    "    InputDigest { resolution, graph }\n",
    "    " + stamp("unindexed-and-packages") + "eprintln!(\"T input_digest-total {:.2?}\", total.elapsed());\n"
    "    let _ = clock;\n    InputDigest { resolution, graph }\n",
)
swap(
    "    let snapshot = RepoSnapshot::new(\n",
    "    let clock = std::time::Instant::now();\n    let snapshot = RepoSnapshot::new(\n",
)
swap(
    "    let Some(replay) = TsReplay::new(",
    "    " + stamp("replay-snapshot") + "let Some(replay) = TsReplay::new(",
)
swap(
    "    tsconfigs\n        .iter()\n        .flat_map(",
    "    " + stamp("replay-resolver-new") + "let found: Vec<PathBuf> = tsconfigs\n        .iter()\n        .flat_map(",
)
swap(
    "            Err(_) => path,\n        })\n        .collect()\n",
    "            Err(_) => path,\n        })\n        .collect();\n    "
    + 'eprintln!("T replay-tsconfig_inputs {:.2?} found {}", clock.elapsed(), found.len());\n    found\n',
)
path.write_text(text)
