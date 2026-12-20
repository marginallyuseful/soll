//! A name that is bound again from its own value must parse in linear time.

mod python_support;

use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use python_support::parse;

const REBINDINGS: usize = 12;
const TIME_LIMIT: Duration = Duration::from_secs(10);

#[derive(Debug, PartialEq, Eq)]
struct Records {
    path_refs: String,
    sites: String,
}

fn records_within_limit(source: String) -> Option<Records> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let parsed = parse(&source);
        let records = Records {
            path_refs: format!("{:?}", parsed.path_refs()),
            sites: format!("{:?}", parsed.sites()),
        };
        let _ = sender.send(records);
    });
    receiver.recv_timeout(TIME_LIMIT).ok()
}

fn rebound_source(header: &str, first: &str, rebinding: &str, count: usize) -> String {
    let rebindings: String = (0..count)
        .map(|_| format!("    url = {rebinding}\n"))
        .collect();
    format!("{header}\n    url = {first}\n{rebindings}    open(url)\n")
}

fn assert_parses_within_limit(rebinding: &str) {
    let source = rebound_source("def test_url():", "make(\"a\")", rebinding, REBINDINGS);
    assert!(
        records_within_limit(source).is_some(),
        "parse of {REBINDINGS} rebindings `url = {rebinding}` took more than {TIME_LIMIT:?}"
    );
}

mod python_rebinding_time {
    use super::*;

    #[test]
    fn method_call_on_the_same_name() {
        assert_parses_within_limit("url.copy_with(path=\"/x\")");
    }

    #[test]
    fn value_method_on_the_same_name() {
        assert_parses_within_limit("url.joinpath(\"x\")");
    }

    #[test]
    fn string_concatenation_with_the_same_name() {
        assert_parses_within_limit("url + \"x\"");
    }

    #[test]
    fn path_division_with_the_same_name() {
        assert_parses_within_limit("url / \"x\"");
    }

    #[test]
    fn value_function_of_the_same_name() {
        assert_parses_within_limit("str(url)");
    }
}

mod python_rebinding_records {
    use super::*;

    fn records(header: &str, first: &str, rebinding: &str) -> Records {
        records_within_limit(rebound_source(header, first, rebinding, 1))
            .expect("one rebinding parses within the limit")
    }

    #[test]
    fn parameter_value_keeps_the_unbounded_site() {
        let records = records("def load(base):", "base", "url.joinpath(\"x\")");
        assert_eq!(records.path_refs, "[]");
        assert_eq!(records.sites, "[(ReaderUnresolved, Some(Unbounded))]");
    }

    #[test]
    fn temporary_directory_joined_with_an_unknown_value_keeps_the_unbounded_site() {
        let records = records("def test_url(tmp_path):", "tmp_path", "tmp_path / url");
        assert_eq!(records.path_refs, "[]");
        assert_eq!(records.sites, "[(ReaderUnresolved, Some(Unbounded))]");
    }

    #[test]
    fn repository_value_stays_unknown() {
        let records = records("def test_url():", "\"data\"", "url / \"x\"");
        assert_eq!(records.path_refs, "[]");
        assert_eq!(records.sites, "[(ReaderUnresolved, Some(Unbounded))]");
    }
}
