# Out-of-Band Config Tracking Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add static discovery of config files (vite.config, tsconfig, postcss, tailwind, playwright.config) that affect chunk output and test behavior, wiring them into the import graph so `soll affected` correctly reports affected files when configs change.

**Architecture:** Four collector/reducer pairs following the existing jest/bun config pattern. Collectors discover config files by well-known filename convention and set marker annotations. Reducers read those annotations and add edges: chunk→config (for bundler configs), source→tsconfig (scoped), test→config (for playwright). All reducers run after the graph nodes they depend on exist (BundlerReducer for chunks, BrowserTestReducer for tests).

**Tech Stack:** Rust (soll-facts, soll-graph, soll-plugin, soll-resolver, soll-core crates)

**Xtask plan:** `docs/plans/todo/out-of-band-config-tracking.json`

**Brief:** `docs/briefs/out-of-band-config-tracking.md`

---

## Dependency Graph

```
OOB-001 (ViteConfigCollector) ──→ OOB-002 (ViteConfigReducer) ──→ OOB-006 (CssPipelineReducer)
                                                                      ↑
OOB-005 (CssPipelineCollector) ──────────────────────────────────────┘

OOB-003 (TsconfigDepCollector) ──→ OOB-004 (TsconfigDepReducer)

OOB-007 (PlaywrightConfigCollector) ──→ OOB-008 (PlaywrightConfigReducer)
```

Four independent entry points. Phases 1-4 can be parallelized across agents (one per family). Within each family, collector must complete before reducer.

## PR Split

- **PR A** (stacked on PR #67): OOB-001 through OOB-006 (Vite + Tsconfig + CSS)
- **PR B** (stacked on PR A): OOB-007 and OOB-008 (Playwright)

## Task Summary

| ID | Title | Phase | Depends On |
|----|-------|-------|------------|
| OOB-001 | ViteConfigCollector + ViteConfigPlugin | 1 | — |
| OOB-002 | ViteConfigReducer + pipeline wiring | 1 | OOB-001 |
| OOB-003 | TsconfigStore extension + TsconfigDepCollector | 2 | — |
| OOB-004 | TsconfigDepReducer + pipeline wiring | 2 | OOB-003 |
| OOB-005 | CssPipelineCollector + CssPipelinePlugin | 3 | — |
| OOB-006 | CssPipelineReducer + pipeline wiring | 3 | OOB-002, OOB-005 |
| OOB-007 | PlaywrightConfigCollector + PlaywrightConfigPlugin | 4 | — |
| OOB-008 | PlaywrightConfigReducer + pipeline wiring | 4 | OOB-007 |
