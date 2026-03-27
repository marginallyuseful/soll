extern crate napi_build;

fn main() {
    napi_build::setup();
    // Allow undefined napi FFI symbols when linking test binaries on macOS.
    // The _napi_* symbols are provided by the Node.js runtime at runtime,
    // so they're legitimately absent during cargo test linking.
    #[cfg(target_os = "macos")]
    {
        println!("cargo:rustc-link-arg-tests=-undefined");
        println!("cargo:rustc-link-arg-tests=dynamic_lookup");
    }
}
