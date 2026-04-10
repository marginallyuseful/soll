# FileScope Cloud — Design Brief

## Product concept & positioning

FileScope Cloud is a hosted signal store for **change-impact intelligence**. It collects structured facts about what changed (static analysis, build output) and what matters at runtime (test coverage, route traffic, asset dependencies), then correlates them to drive workflow decisions: which tests to run, what to deploy, where the risk is.

**Not in scope**: code search, symbol navigation, cross-repo code understanding. Those are Sourcegraph's domain.

**Relationship to FileScope OSS**: The OSS engine is the local-first static analyzer — free, fast, self-contained. Cloud is the complement: it holds signals that only exist across runs, environments, and tools. OSS is the adoption wedge; Cloud is the monetization surface.

**Consumer types**:
- **Humans**: PR risk annotations, coverage gap reports, trend dashboards
- **Automated processes**: CI test selection, merge gates, deploy scoping
- **Agents**: autonomous test prioritization, change-aware code review, incident triage

## Data model

The store holds **facts** and **signals**, keyed by repo + time.

### Facts (derived from static analysis and build output)

- **Import graph snapshots**: FileScope's file-level and symbol-level graph, published per commit/branch. The core data asset.
- **Route manifest**: file → route mappings, produced by framework integrations (Next.js, Express, etc.). Published at build time.
- **Asset manifest**: file → output chunk/asset mappings, produced by bundler integrations (Vite, Webpack, etc.). Published at build time.

### Signals (derived from runtime observation)

- **Test-route map**: per E2E test, which routes were hit. Published by Playwright/Cypress plugin after each run.
- **Test-asset map**: per E2E test, which assets were loaded. Same source.
- **Unit/integration coverage map**: per test, which source files were exercised. Published from Istanbul/V8 coverage output.

### Derived data (computed by the service from facts + signals)

- **Affected test set**: given a change (set of files or commit range), which E2E/unit/integration tests to run. This is the core query.
- **Coverage surface**: which routes/assets/files have test coverage and at what confidence level.
- **Drift markers**: mappings that haven't been confirmed by a recent test run.

### Keying and versioning

- Facts are keyed by `(repo, commit_sha)` — they're deterministic for a given commit.
- Signals are keyed by `(repo, commit_sha, run_id)` — multiple runs at the same commit produce distinct signal entries.
- Derived data is recomputed when either facts or signals change. Cached, not stored as source of truth.

### Retention

Facts are cheap to recompute (re-run FileScope). Signals are the expensive part (require actual test runs). Signal retention window is the main knob for tiered pricing.

## System architecture

Four layers: **ingestion**, **store**, **query**, **emit**.

```
[Reporters/Plugins] → [FileScope Cloud: store + intersection] → [Query API for CI/CLI/agents]
                                                                ↘ [Metrics/Events → Datadog, Grafana, etc.]
```

### Ingestion — how data gets in

- **CI reporters**: lightweight clients that run post-build/post-test and push facts or signals to the Cloud API. These are the framework/bundler integrations (route manifest reporter, asset manifest reporter) and test plugins (Playwright/Cypress reporter).
- **FileScope CLI/napi hook**: after building the local graph, optionally push the graph snapshot to Cloud. A flag like `--publish` or an env var `FILESCOPE_CLOUD=1` triggers it.
- All ingestion is **async, fire-and-forget** from the CI perspective — publishing to Cloud never blocks the build or test run.

### Store — how data is held

- Append-only signal log per repo (immutable entries, keyed by commit + run).
- Latest-fact index per repo+branch (mutable, overwritten on each build — you only need the current graph for a branch).
- Derived data cache (invalidated when facts or signals change for a given commit range).

### Query — how data comes out

- **REST API**: `POST /v1/affected-tests` — takes repo, changed files or commit range, returns test list. This is the hot path for CI and local dev.
- **REST API**: `GET /v1/coverage-surface` — returns coverage gaps, drift markers, confidence scores. For PR annotations and observability emitters.
- **GitHub/GitLab integration**: PR check that annotates with affected test count, coverage surface, risk score. Webhook-driven.
- **Local CLI query**: `filescope affected --cloud` augments the local static result with Cloud signal data. Same interface, richer answer.

### Emit — observability platform integration

FileScope Cloud does **not** build its own dashboard or alerting UI. Instead, it emits structured data into the customer's existing observability stack.

**Metrics** (time-series, suitable for dashboards and monitors):
- Affected test count per PR/commit
- Coverage surface % (routes, assets, files with test coverage)
- Test selection hit rate (% of selected tests that actually fail — measures selection quality)
- Signal freshness (age of the oldest test-route mapping still in use)
- CI minutes saved (estimated, based on skipped tests)

**Events** (discrete occurrences, suitable for correlation and alerting):
- Coverage gap detected: "route `/checkout` has no E2E test coverage"
- Mapping drift: "test `checkout.spec.ts` stopped hitting `/api/orders` — mapping may be stale"
- New route uncovered: "route `/api/v2/users` appeared in the route manifest with no test coverage"

**Logs** (structured records, suitable for audit and debugging):
- Ingestion records (what was published, by whom, at which commit)
- Query records (what was asked, what was returned, how fresh the data was)

**Supported targets** (Phase 1: Datadog; expand based on demand):
- Datadog: metrics via DogStatsD or API, events via Events API, logs via Log Management API
- Grafana/Prometheus: metrics via OpenTelemetry or Prometheus exposition format
- Generic webhook: for custom integrations

Teams use their existing observability platform to build dashboards, set monitors/alerts, and correlate FileScope signals with other operational data. This avoids building a bespoke UI and meets teams where they already look.

### Auth model

API key per repo (or org-scoped). The CLI/plugins send the key via env var. No repo source code is transmitted — only graph structure (file paths + edges), route/asset identifiers, and test names.

**Key constraint**: no source code leaves the customer's environment. The store holds structural metadata only.

## Integration surface & SDK

The value of the store scales with the number of data sources feeding it.

### Static fact producers (publish at build time)

| Integration | Produces | How |
|---|---|---|
| FileScope CLI/napi | Import graph snapshot | `--publish` flag or `FILESCOPE_CLOUD=1` |
| Next.js plugin | Route manifest (file → route) | Reads `.next/routes-manifest.json` post-build |
| Express/Fastify plugin | Route manifest | Static analysis of route registration patterns |
| Vite plugin | Asset manifest (file → chunk) | Reads Vite's `manifest.json` post-build |
| Webpack plugin | Asset manifest | Reads `stats.json` or asset manifest post-build |

### Runtime signal producers (publish after test runs)

| Integration | Produces | How |
|---|---|---|
| Playwright reporter | Test → routes, test → assets | Hooks `page.route` / network events per test |
| Cypress plugin | Test → routes, test → assets | Same, via `cy.intercept` / network events |
| Istanbul/V8 coverage reporter | Test → source files | Post-processes coverage JSON, publishes file-level map |

### Consumers (query at decision time)

| Consumer | Query | When |
|---|---|---|
| CI test selector | `POST /v1/affected-tests` | Before E2E test step in pipeline |
| Local dev CLI | `filescope affected --cloud` | Developer running tests locally |
| GitHub PR check | Coverage surface + risk | On PR open/update (webhook) |
| AI agent | Affected tests + risk score | During autonomous code review or planning |
| Merge queue gate | Coverage threshold check | Before merge |

### SDK strategy

A single `@filescope/cloud` npm package with:
- `publish(type, data)` — used by all reporters/plugins to push facts and signals
- `query(type, params)` — used by all consumers to pull derived data
- Thin wrappers per tool (Playwright reporter, Vite plugin, etc.) that call the SDK

The individual tool integrations stay lightweight — they extract data in the tool's native format and hand it to the SDK. The SDK handles auth, batching, retry, and the API contract.

## Monetization model

**Free tier**: FileScope OSS. Local static analysis, no cloud dependency. This is the adoption funnel — teams get value from scoped unit/integration tests immediately, for free.

**Team tier** (per-repo/month): The signal store + test selection API.
- Ingestion: unlimited fact and signal publishing
- Query: `affected-tests` API for CI and local dev
- Signal retention: 30 days
- GitHub/GitLab PR check (affected test count, basic coverage indicator)
- Up to N repos

**Enterprise tier** (org/month):
- Everything in Team
- Signal retention: 90+ days
- Observability emitters: metrics, events, and logs to Datadog, Grafana, or custom webhook
- Risk scoring on PRs (route criticality, coverage confidence)
- Merge queue integration (coverage gates)
- Agent API access (structured queries for LLM-driven workflows)
- SSO, audit log, dedicated support
- Unlimited repos

**Pricing anchor**: The core value proposition is **CI minutes saved**. If a team spends $X/month on E2E CI and the store lets them skip 40-60% of test runs, the product pays for itself at any price below that savings. This makes the ROI conversation concrete and self-evident.

**Growth flywheel**: More data sources → richer derived insights → more consumers find value → more teams adopt → more signal data → better correlations. The store gets more valuable the longer a team uses it and the more integrations they connect.

## Go-to-market sequence

### Phase 1 — E2E test selection (the wedge)

- **Build**: Playwright reporter, one framework integration (Next.js route manifest), the signal store, `affected-tests` API
- **Sell**: "Cut your E2E CI time by 40-60%." Quantifiable, immediate ROI
- **Validate**: Are teams willing to install the reporter and pay for the query API?

### Phase 2 — Broader test selection

- **Add**: Cypress reporter, Istanbul/V8 coverage reporter, Vite/Webpack asset manifest integrations
- **Sell**: Full-spectrum test selection (E2E + integration + unit), all from one store
- **Validate**: Does adding more signal sources increase retention and willingness to upgrade?

### Phase 3 — Observability integration

- **Add**: Metrics/events/logs emitters to Datadog (first), Grafana/Prometheus, generic webhook. PR risk scoring.
- **Sell**: Upgrade from Team to Enterprise. "Your existing dashboards, enriched with change-impact signals"
- **Validate**: Do teams set up monitors and dashboards from the emitted data? Does this drive Enterprise upgrades?

### Phase 4 — Platform

- **Add**: Agent API, merge queue gates, webhook-based integrations for third-party consumers
- **Sell**: FileScope Cloud as infrastructure that other tools and agents build on
- **Validate**: Are third-party integrations emerging, or is this still a point solution?

### Key risk

Phase 1 is the make-or-break. If teams won't install a Playwright reporter and push data to a cloud service, the rest doesn't matter. The reporter must be trivially easy to add (one line in Playwright config) and the first `affected-tests` query must return a useful result within minutes of setup.
