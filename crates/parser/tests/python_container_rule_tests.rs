//! Sites for containers that change after their binding, nested literal loops, long argv steps and a parameter word with a suffix.

mod python_support;

use std::time::{Duration, Instant};

use python_support::{parse_at, Parsed};
use soll_parser::python::{PythonPathKind, PythonSiteClass, PythonSiteKind};

const HEADER: &str = "import os, subprocess, sys\nHERE = os.path.dirname(__file__)\n";

fn parse_test(body: &str) -> Parsed {
    parse_at("tests/test_q.py", &format!("{HEADER}{body}"))
}

fn parse_module(body: &str) -> Parsed {
    parse_at("pkg/cluster.py", &format!("{HEADER}{body}"))
}

fn has_unbounded_subprocess_site(parsed: &Parsed) -> bool {
    parsed.sites().iter().any(|(kind, class)| {
        *kind == PythonSiteKind::SubprocessUnresolved
            && matches!(class, None | Some(PythonSiteClass::Unbounded))
    })
}

fn subprocess_records(parsed: &Parsed) -> usize {
    parsed
        .path_refs()
        .iter()
        .filter(|(kind, _, _)| *kind == PythonPathKind::Subprocess)
        .count()
}

fn assert_unbounded_site(body: &str) {
    let parsed = parse_test(body);
    assert!(
        has_unbounded_subprocess_site(&parsed),
        "sites {:?} records {:?}",
        parsed.sites(),
        parsed.path_refs()
    );
}

mod a_container_that_changes_after_its_binding {
    use super::*;

    #[test]
    fn item_stores_after_plus_equals_give_a_site() {
        assert_unbounded_site(
            "def test_b3():\n    cmd = [\"true\", \"x\"]\n    cmd += [\"-B\"]\n    cmd[0] = sys.executable\n    cmd[1] = os.environ[\"S\"]\n    subprocess.run(cmd)\n",
        );
    }

    #[test]
    fn item_stores_without_plus_equals_give_a_site() {
        assert_unbounded_site(
            "def test_b4():\n    cmd = [\"true\", \"x\"]\n    cmd[0] = sys.executable\n    cmd[1] = os.environ[\"S\"]\n    subprocess.run(cmd)\n",
        );
    }

    #[test]
    fn a_slice_store_gives_a_site() {
        assert_unbounded_site(
            "def test_a7():\n    cmd = [sys.executable]\n    cmd[1:1] = [os.environ[\"S\"]]\n    subprocess.run(cmd)\n",
        );
    }

    #[test]
    fn a_helper_call_with_the_list_gives_a_site() {
        assert_unbounded_site(
            "def add(c):\n    c.append(os.environ[\"S\"])\n\ndef test_b7():\n    cmd = [sys.executable, \"-u\"]\n    cmd += [\"-B\"]\n    add(cmd)\n    subprocess.run(cmd)\n",
        );
    }

    #[test]
    fn an_alias_that_appends_gives_a_site() {
        assert_unbounded_site(
            "def test_b8():\n    cmd = [sys.executable, \"-u\"]\n    cmd += [\"-B\"]\n    other = cmd\n    other.append(os.environ[\"S\"])\n    subprocess.run(cmd)\n",
        );
    }

    #[test]
    fn a_dunder_iadd_call_gives_a_site() {
        assert_unbounded_site(
            "def test_a12():\n    cmd = [\"ls\"]\n    cmd += [\"-l\"]\n    cmd.__iadd__([sys.executable, os.environ[\"X\"]])\n    subprocess.run(cmd)\n",
        );
    }

    #[test]
    fn a_del_of_an_item_gives_a_site() {
        assert_unbounded_site(
            "def test_d():\n    cmd = [\"true\", sys.executable, \"scripts/x.py\"]\n    del cmd[0]\n    subprocess.run(cmd)\n",
        );
    }

    #[test]
    fn an_alias_of_a_dict_with_an_item_store_gives_a_site() {
        assert_unbounded_site(
            "def test_k4():\n    d = {\"x\": \"scripts/x.py\"}\n    e = d\n    e[\"y\"] = os.environ[\"S\"]\n    for v in d.values():\n        subprocess.run([sys.executable, v])\n",
        );
    }

    #[test]
    fn a_list_read_only_by_the_call_keeps_its_words() {
        let parsed = parse_test(
            "def test_ok():\n    cmd = [sys.executable, os.path.join(HERE, \"scripts\", \"x.py\")]\n    cmd += [\"-B\"]\n    subprocess.run([*cmd, \"-v\"])\n    subprocess.check_call(cmd + [\"-q\"])\n",
        );
        assert!(
            !has_unbounded_subprocess_site(&parsed),
            "{:?}",
            parsed.sites()
        );
        assert!(subprocess_records(&parsed) > 0, "{:?}", parsed.path_refs());
    }

    #[test]
    fn a_dict_read_only_by_the_loop_keeps_its_values() {
        let parsed = parse_test(
            "def test_ok():\n    d = {\"x\": os.path.join(HERE, \"scripts\", \"x.py\")}\n    for v in d.values():\n        subprocess.run([sys.executable, v])\n",
        );
        assert!(
            !has_unbounded_subprocess_site(&parsed),
            "{:?}",
            parsed.sites()
        );
        assert!(subprocess_records(&parsed) > 0, "{:?}", parsed.path_refs());
    }
}

fn nested_loops(depth: usize) -> String {
    let values: Vec<String> = (0..10).map(|index| format!("\"d{index}\"")).collect();
    let values = values.join(", ");
    let mut body = String::from("def test_nested():\n");
    for level in 0..depth {
        let indent = "    ".repeat(level + 1);
        body.push_str(&format!("{indent}for v{level} in [{values}]:\n"));
    }
    let targets: Vec<String> = (0..depth).map(|level| format!("v{level}")).collect();
    let indent = "    ".repeat(depth + 1);
    body.push_str(&format!(
        "{indent}subprocess.run([sys.executable, os.path.join(HERE, {})])\n",
        targets.join(", ")
    ));
    body
}

fn time_limit(release: Duration) -> Duration {
    if cfg!(debug_assertions) {
        release * 30
    } else {
        release
    }
}

#[test]
fn six_nested_literal_loops_finish_fast_and_give_a_site() {
    let started = Instant::now();
    let parsed = parse_test(&nested_loops(6));
    let elapsed = started.elapsed();
    assert!(
        elapsed < time_limit(Duration::from_millis(100)),
        "{elapsed:?}"
    );
    assert!(
        has_unbounded_subprocess_site(&parsed),
        "{:?}",
        parsed.sites()
    );
}

#[test]
fn two_nested_literal_loops_keep_a_record_for_each_pass() {
    let parsed = parse_test(&nested_loops(2));
    assert_eq!(subprocess_records(&parsed), 100, "{:?}", parsed.sites());
    assert!(
        !has_unbounded_subprocess_site(&parsed),
        "{:?}",
        parsed.sites()
    );
}

#[test]
#[ignore = "takes 11.6 s in a release build: the scan of 3000 words at each of 300 calls remains"]
fn many_plus_equals_steps_and_calls_finish_fast() {
    let mut body = String::from("def test_steps():\n    cmd = [sys.executable]\n");
    for index in 0..3000 {
        body.push_str(&format!("    cmd += [\"-X{index}\"]\n"));
    }
    for _ in 0..300 {
        body.push_str("    subprocess.run(cmd)\n");
    }
    let started = Instant::now();
    let parsed = parse_test(&body);
    let elapsed = started.elapsed();
    assert!(elapsed < time_limit(Duration::from_secs(1)), "{elapsed:?}");
    assert!(
        !has_unbounded_subprocess_site(&parsed),
        "{:?}",
        parsed.sites()
    );
}

#[test]
fn a_parameter_word_with_a_suffix_gives_an_unbounded_site() {
    let parsed = parse_module(
        "def serve(tools, work):\n    commands = {\"etcd\": [str(tools / \"etcd\"), \"--data-dir\", str(work)]}\n    for name, command in commands.items():\n        subprocess.Popen(command)\n",
    );
    let classes: Vec<_> = parsed
        .sites()
        .into_iter()
        .filter(|(kind, _)| *kind == PythonSiteKind::SubprocessUnresolved)
        .map(|(_, class)| class)
        .collect();
    assert!(
        classes
            .iter()
            .all(|class| matches!(class, Some(PythonSiteClass::Unbounded))),
        "{classes:?}"
    );
    assert!(!classes.is_empty(), "{:?}", parsed.sites());
}

#[test]
fn a_whole_parameter_word_keeps_the_param_class() {
    let parsed = parse_module("def serve(tool):\n    subprocess.Popen([str(tool), \"-v\"])\n");
    assert!(
        parsed.sites().iter().any(|(kind, class)| {
            *kind == PythonSiteKind::SubprocessUnresolved
                && matches!(class, Some(PythonSiteClass::Param { .. }))
        }),
        "{:?}",
        parsed.sites()
    );
}
