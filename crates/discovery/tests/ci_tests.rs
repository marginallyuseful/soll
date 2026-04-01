use filescope_discovery::ci::is_ci;

#[test]
fn is_ci_returns_bool_without_panicking() {
    // The function should always return a bool without panicking,
    // regardless of which environment variables are set.
    let result: bool = is_ci();
    // We cannot assert a specific value because the test runner itself
    // may or may not be running in CI. We just verify the function works.
    let _ = result;
}
