//! Shell-syntax handling may only add scans: each shell string keeps the records of its plain words.

mod python_support;

use python_support::parse;
use soll_parser::python::{PythonPathAnchor, PythonPathKind};

type PathRef = (PythonPathKind, PythonPathAnchor, String);

const SETUP: &str = "import os, subprocess\nfrom pathlib import Path\nHERE = os.path.dirname(os.path.abspath(__file__))\nDATA = os.path.join(HERE, \"golden.txt\")\nSCRIPT = os.path.join(HERE, \"scripts\", \"x.py\")\nROOT = Path(__file__).parent\n";

const SHELL_INPUTS: &[&str] = &[
    "python run.py",
    "python helper.py",
    "PYTHONPATH=. python scripts/x.py",
    "exec python scripts/x.py",
    "stdbuf -oL python scripts/x.py",
    "git status; make",
    "python -m a && python tool.py",
    "python -m a; python -m b && python -m c | tee x",
    "cd examples && python run.py",
    "(cd examples && python run.py)",
    "cd examples && (python run.py)",
    "cd scripts && ./build.sh",
    "cd x && python3 -m a.b.c",
    "cd $TMP && ./scripts/build.sh",
    "cd build || cd other && python run.py",
    "cd build 2>/dev/null || cd other; python run.py",
    "cd build || true; cd sub && python run.py",
    "cd a && cd b || python run.py",
    "cd a || cd b || cd c; python run.py",
    "cd a; cd b; cd c; cd d; cd e; python run.py",
    "true && cd examples || exit 1; python run.py",
    "cd a/b && cd .. && python run.py",
    "cd 2>/dev/null examples && python run.py",
    "cd >/dev/null 2>&1 examples && python run.py",
    "cd <in.txt examples && python run.py",
    "cd >&2 examples && python run.py",
    "cd > /dev/null examples && python run.py",
    "cd 2> /dev/null examples && python run.py",
    "cd examples>/dev/null && python run.py",
    "cd examples &>/dev/null && python run.py",
    "cd examples 2>&1 && python run.py",
    "cd examples >&2 && python run.py",
    "cd examples >/dev/null 2>&1 && python run.py",
    "python run.py>out",
    "python scripts/x.py < in.txt",
    "python scripts/x.py 0< in.txt",
    "python scripts/x.py <<< in.txt",
    "python scripts/x.py > out.txt",
    "python scripts/x.py 2> err.txt",
    "python - < scripts/x.py",
    "{ cd examples; } && python run.py",
    "if cd examples; then python run.py; fi",
    "! cd examples || python run.py; python run.py",
    "while true; do cd examples; python run.py; done",
    "until false; do cd examples; python run.py; done",
    "builtin cd examples && python run.py",
    "command cd examples && python run.py",
    "echo $(python scripts/x.py)",
    "echo `python scripts/x.py`",
    "cd examples && echo $(python run.py)",
    "cd examples && X=`python run.py`",
    "cd examples && echo \"$(python run.py)\"",
    "echo \"it's $(python scripts/x.py)\"",
    "echo '$(python scripts/x.py)'",
    "x=$(cd examples && python run.py)",
    "python $(echo run.py)",
    "cd examples && python $(echo run.py)",
    "python scripts/x.py {DATA}",
    "python scripts/x.py < {DATA}",
    "python scripts/x.py 0< {DATA}",
    "python scripts/x.py <<< {DATA}",
    "python scripts/x.py > {DATA}",
    "python scripts/x.py 2> {DATA}",
    "cd examples && python run.py < {DATA}",
    "python {SCRIPT} < {DATA}",
    "python - < {SCRIPT}",
    "python {SCRIPT}",
    "cd examples && python {SCRIPT}",
    "python scripts/x.py {ROOT}/golden.txt",
    "python scripts/x.py < {ROOT}/golden.txt",
    "diff {ROOT}/golden.txt out",
    "{ python {SCRIPT}; } < {DATA}",
    "if python {SCRIPT} < {DATA}; then echo ok; fi",
];

const NAMES: &[&str] = &["DATA", "SCRIPT", "ROOT"];

fn python_string(text: &str) -> String {
    let escaped = NAMES.iter().fold(
        text.replace('"', "\\\"")
            .replace('{', "{{")
            .replace('}', "}}"),
        |text, name| text.replace(&format!("{{{{{name}}}}}"), &format!("{{{name}}}")),
    );
    format!("f\"{escaped}\"")
}

fn shell_records(command: &str) -> Vec<PathRef> {
    parse(&format!(
        "{SETUP}subprocess.run({}, shell=True)\n",
        python_string(command)
    ))
    .path_refs()
}

fn plain_segments(command: &str) -> Vec<Vec<String>> {
    command
        .replace(['(', ')'], "")
        .replace(['<', '>'], " ")
        .split([';', '&', '|', '\n'])
        .map(|segment| segment.split_whitespace().map(str::to_string).collect())
        .filter(|words: &Vec<String>| !words.is_empty())
        .collect()
}

fn argv_element(word: &str) -> String {
    match NAMES
        .iter()
        .find(|name| word == format!("{{{name}}}").as_str())
    {
        Some(name) => name.to_string(),
        None => python_string(word),
    }
}

fn is_data_read_of_a_quoted_word(command: &str, kind: &PythonPathKind) -> bool {
    *kind == PythonPathKind::FileRead && command.contains(['"', '\''])
}

fn plain_records(command: &str) -> Vec<PathRef> {
    plain_segments(command)
        .into_iter()
        .flat_map(|words| {
            let argv: Vec<String> = words.iter().map(|word| argv_element(word)).collect();
            parse(&format!("{SETUP}subprocess.run([{}])\n", argv.join(", "))).path_refs()
        })
        .filter(|(_, _, file)| !file.contains(['$', '`']))
        .filter(|(kind, _, _)| !is_data_read_of_a_quoted_word(command, kind))
        .collect()
}

#[test]
fn each_shell_input_keeps_the_records_of_its_plain_words() {
    let mut lost = Vec::new();
    for command in SHELL_INPUTS {
        let records = shell_records(command);
        for record in plain_records(command) {
            if !records.contains(&record) {
                lost.push(format!("{command}: {record:?} not in {records:?}"));
            }
        }
    }
    assert!(lost.is_empty(), "{}", lost.join("\n"));
}

#[test]
fn the_plain_tokenizer_finds_records() {
    let found = SHELL_INPUTS
        .iter()
        .filter(|command| !plain_records(command).is_empty())
        .count();
    assert!(found > SHELL_INPUTS.len() / 2, "{found}");
}
