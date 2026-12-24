use crate::reducer::traits::GraphReducer;
use crate::reducer::types::ReducerContext;

#[derive(Debug, Default)]
pub struct RustPathEdgeReducer;

impl RustPathEdgeReducer {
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
