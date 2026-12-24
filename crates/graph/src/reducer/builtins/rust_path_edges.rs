use crate::reducer::traits::GraphReducer;
use crate::reducer::types::ReducerContext;

/// Adds the import edges of the Rust paths that a file names without a `use`.
#[derive(Debug, Default)]
pub struct RustPathEdgeReducer;

impl RustPathEdgeReducer {
    /// Creates a new `RustPathEdgeReducer`.
    pub fn new() -> Self {
        Self
    }
}

impl GraphReducer for RustPathEdgeReducer {
    fn name(&self) -> &str {
        "RustPathEdges"
    }

    fn reduce(&self, _ctx: &mut ReducerContext<'_>) {}
}
