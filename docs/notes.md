## Next steps

* Manual test drive for jest integration
* Code health sprint
* improve jest by adding a jest reducer

## Done
* move `./native` to dedicated package with proper types
* remove test vs. non-test split?
* Ensure napi allows instantiation of n graphs
* remove symbol granularity from jest
* remove contenthashreducer
* split core from legacy
    * core only considers "ideal" sources
      * no tsconfig overrides
      * no workspaces
      * no barrels 
      * no star exports
      * no star imports
      * only root-relative specifiers
    * by default don't save the entire ast, just import/exports
    * reducers that need ast need to request it and return results, which then participates in per-file cache
    * goal: keep core as tight as possibly re complexity and workload, allow adding legacy provisions 
    * need a way to configure (toml) reducers/mechanisms per repo / per use case (e.g. enable barrel files, enable jest mock handling (bot need ast))
* Add means to add edges, e.g. for implicit dependencies such as jest config
* handle nodejs imports vs. unresolved other imports
* simplify FactsPipelineBuilder.build
* Simplify APIs - root? changes?
* add persistent process mode for watching

## Nope
* move reducer construction closer to callers
* should we track symbols for all edges?
