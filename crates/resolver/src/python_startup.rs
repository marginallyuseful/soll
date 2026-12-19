//! The module names that Python loads from no directory of the repository.

const STARTUP_MODULES: [&str; 33] = [
    "__main__",
    "_abc",
    "_ast",
    "_codecs",
    "_collections",
    "_frozen_importlib",
    "_frozen_importlib_external",
    "_functools",
    "_imp",
    "_io",
    "_locale",
    "_operator",
    "_signal",
    "_sre",
    "_stat",
    "_string",
    "_symtable",
    "_thread",
    "_tracemalloc",
    "_warnings",
    "_weakref",
    "atexit",
    "builtins",
    "errno",
    "faulthandler",
    "gc",
    "itertools",
    "marshal",
    "posix",
    "pwd",
    "sys",
    "time",
    "zipimport",
];

/// Tells if `import name` gives the same module when a directory on `sys.path` has `name`.
/// Python builds in or loads each name before it reads `sys.path`. Pytest runs and startup lists
/// showed this on macOS (3.9 to 3.15). Startup lists showed it on Linux (3.9, 3.10, 3.12 to 3.14).
pub(crate) fn is_startup_module(name: &str) -> bool {
    STARTUP_MODULES.contains(&name)
}
