//! Tests for the include_untracked field on DiscoveryOptions.

use filescope_discovery::DiscoveryOptions;

#[test]
fn include_untracked_defaults_to_false() {
    let opts = DiscoveryOptions::default();
    assert!(
        !opts.include_untracked,
        "include_untracked should default to false"
    );
}

#[test]
fn include_untracked_can_be_set_to_true() {
    let opts = DiscoveryOptions {
        include_untracked: true,
        ..Default::default()
    };
    assert!(
        opts.include_untracked,
        "include_untracked should be settable to true"
    );
}
