use std::collections::HashSet;

use soll_core::error::ErrorCode;

/// All six Cloudflare Workers error code variants can be debug-formatted.
#[test]
fn error_code_cloudflare_debug_format() {
    let variants = [
        ErrorCode::MiniflareNoConfig,
        ErrorCode::WranglerConfigMissing,
        ErrorCode::WranglerMainMissing,
        ErrorCode::WranglerEntryUnresolved,
        ErrorCode::WranglerServiceTargetMissing,
        ErrorCode::WranglerServiceCycle,
    ];
    let debug_strings: Vec<String> = variants.iter().map(|v| format!("{:?}", v)).collect();
    assert_eq!(debug_strings[0], "MiniflareNoConfig");
    assert_eq!(debug_strings[1], "WranglerConfigMissing");
    assert_eq!(debug_strings[2], "WranglerMainMissing");
    assert_eq!(debug_strings[3], "WranglerEntryUnresolved");
    assert_eq!(debug_strings[4], "WranglerServiceTargetMissing");
    assert_eq!(debug_strings[5], "WranglerServiceCycle");
}

/// Each Cloudflare Workers variant can be cloned via the Clone derive.
#[test]
fn error_code_cloudflare_clone() {
    let original = ErrorCode::MiniflareNoConfig;
    let cloned = original.clone();
    assert_eq!(original, cloned);

    let original = ErrorCode::WranglerConfigMissing;
    let cloned = original.clone();
    assert_eq!(original, cloned);

    let original = ErrorCode::WranglerMainMissing;
    let cloned = original.clone();
    assert_eq!(original, cloned);

    let original = ErrorCode::WranglerEntryUnresolved;
    let cloned = original.clone();
    assert_eq!(original, cloned);

    let original = ErrorCode::WranglerServiceTargetMissing;
    let cloned = original.clone();
    assert_eq!(original, cloned);

    let original = ErrorCode::WranglerServiceCycle;
    let cloned = original.clone();
    assert_eq!(original, cloned);
}

/// Each Cloudflare Workers variant supports Copy semantics.
#[test]
fn error_code_cloudflare_copy() {
    let a = ErrorCode::MiniflareNoConfig;
    let b = a; // Copy, not move
    assert_eq!(a, b); // `a` is still usable

    let a = ErrorCode::WranglerServiceCycle;
    let b = a;
    assert_eq!(a, b);
}

/// Each Cloudflare Workers variant supports PartialEq and Eq comparisons.
#[test]
fn error_code_cloudflare_equality() {
    assert_eq!(ErrorCode::MiniflareNoConfig, ErrorCode::MiniflareNoConfig);
    assert_eq!(
        ErrorCode::WranglerConfigMissing,
        ErrorCode::WranglerConfigMissing
    );
    assert_eq!(
        ErrorCode::WranglerMainMissing,
        ErrorCode::WranglerMainMissing
    );
    assert_eq!(
        ErrorCode::WranglerEntryUnresolved,
        ErrorCode::WranglerEntryUnresolved
    );
    assert_eq!(
        ErrorCode::WranglerServiceTargetMissing,
        ErrorCode::WranglerServiceTargetMissing
    );
    assert_eq!(
        ErrorCode::WranglerServiceCycle,
        ErrorCode::WranglerServiceCycle
    );
}

/// All six Cloudflare Workers variants can be inserted into a HashSet (Hash derive).
#[test]
fn error_code_cloudflare_hash() {
    let mut set = HashSet::new();
    set.insert(ErrorCode::MiniflareNoConfig);
    set.insert(ErrorCode::WranglerConfigMissing);
    set.insert(ErrorCode::WranglerMainMissing);
    set.insert(ErrorCode::WranglerEntryUnresolved);
    set.insert(ErrorCode::WranglerServiceTargetMissing);
    set.insert(ErrorCode::WranglerServiceCycle);
    assert_eq!(set.len(), 6);
}

/// All six Cloudflare Workers variants are distinct from each other.
#[test]
fn error_code_cloudflare_variants_distinct() {
    let variants = [
        ErrorCode::MiniflareNoConfig,
        ErrorCode::WranglerConfigMissing,
        ErrorCode::WranglerMainMissing,
        ErrorCode::WranglerEntryUnresolved,
        ErrorCode::WranglerServiceTargetMissing,
        ErrorCode::WranglerServiceCycle,
    ];
    for (i, a) in variants.iter().enumerate() {
        for (j, b) in variants.iter().enumerate() {
            if i == j {
                assert_eq!(a, b);
            } else {
                assert_ne!(a, b, "variants at index {} and {} should differ", i, j);
            }
        }
    }
}

/// Cloudflare Workers variants are distinct from existing error codes.
#[test]
fn error_code_cloudflare_distinct_from_existing() {
    let cfw_variants = [
        ErrorCode::MiniflareNoConfig,
        ErrorCode::WranglerConfigMissing,
        ErrorCode::WranglerMainMissing,
        ErrorCode::WranglerEntryUnresolved,
        ErrorCode::WranglerServiceTargetMissing,
        ErrorCode::WranglerServiceCycle,
    ];
    let existing_variants = [
        ErrorCode::ParseError,
        ErrorCode::OversizedFile,
        ErrorCode::UnresolvedImport,
        ErrorCode::CycleDetected,
        ErrorCode::MalformedPackageJson,
        ErrorCode::MalformedTsconfig,
        ErrorCode::WorkspaceDiscoveryFailed,
        ErrorCode::IoError,
        ErrorCode::StarExportInBarrel,
        ErrorCode::ProvisionAvailable,
    ];
    for cfw in &cfw_variants {
        for existing in &existing_variants {
            assert_ne!(cfw, existing);
        }
    }
}
