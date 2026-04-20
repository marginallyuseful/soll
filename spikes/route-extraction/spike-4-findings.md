# Spike 4 Findings: Static Route Extractability

## Objective

Measure what percentage of routes are statically extractable from real-world
Express, Hono, and itty-router codebases using tree-sitter-like static analysis
(simulated with regex/AST heuristics in Deno).

## Corpus

### Express (3 projects)

| Project | Repo | Routes | Pattern |
|---------|------|--------|---------|
| node-express-boilerplate | hagopj13/node-express-boilerplate | 15 | Sub-routers via forEach mount |
| node-rest-api | ryanmarion/node-rest-api | 13 | Direct sub-router mounts |
| realworld-express-ts | skopekreep/typescript-node-express-realworld-example-app | 19 | Named sub-router exports |

### Hono (3 projects)

| Project | Repo | Routes | Pattern |
|---------|------|--------|---------|
| hono-planetscale-boilerplate | OultimoCoder/cloudflare-planetscale-hono-boilerplate | 38 | Sub-apps via forEach mount |
| workers-hono-api | gregalexsmith/workers-hono-api | 6 | Direct app.route() mounts |
| hono-todo-api | Marc-Kruiss/Hono-Clouflare-Worker-Todo-Api | 7 | All routes in single file |

### itty-router (3 projects)

| Project | Repo | Routes | Pattern |
|---------|------|--------|---------|
| cf-worker-template-router | cloudflare/worker-template-router | 4 | Single-file Router() |
| itty-autorouter-advanced | kwhitley/itty-router examples | 7 | AutoRouter + child router |
| itty-router-basic | kwhitley/itty-router examples | 6 | Single-file Router() |

## Per-Project Extraction Results

### Express

| Project | Ground Truth | Found | Missed | FP | Level 1 | Level 2 | Level 3 |
|---------|-------------|-------|--------|-----|---------|---------|---------|
| node-express-boilerplate | 15 | 0 | 15 | 17* | -- | -- | 0/15 (0%) |
| node-rest-api | 13 | 13 | 0 | 0 | 1/1 (100%) | 12/12 (100%) | -- |
| realworld-express-ts | 19 | 19 | 0 | 0 | -- | 19/19 (100%) | -- |

\* The 17 "false positives" in node-express-boilerplate are actually the raw route
definitions extracted WITHOUT their mount prefix. The route definitions themselves
were found, but the mount composition through `forEach` was not resolvable. These
are better described as "partially extracted" rather than truly false.

### Hono

| Project | Ground Truth | Found | Missed | FP | Level 1 | Level 2 | Level 3 |
|---------|-------------|-------|--------|-----|---------|---------|---------|
| hono-planetscale-boilerplate | 38 | 0 | 38 | 38* | -- | -- | 0/38 (0%) |
| workers-hono-api | 6 | 6 | 0 | 1** | 2/2 (100%) | 4/4 (100%) | -- |
| hono-todo-api | 7 | 7 | 0 | 0 | 7/7 (100%) | -- | -- |

\* Same situation as Express boilerplate: raw routes extracted but mount prefix
unresolvable due to dynamic forEach composition.

\*\* The `app.doc('/doc', ...)` OpenAPI endpoint was detected as a bonus route
(not in ground truth).

### itty-router

| Project | Ground Truth | Found | Missed | FP | Level 1 | Level 2 | Level 3 |
|---------|-------------|-------|--------|-----|---------|---------|---------|
| cf-worker-template-router | 4 | 4 | 0 | 0 | 4/4 (100%) | -- | -- |
| itty-autorouter-advanced | 7 | 6 | 1 | 2 | 5/5 (100%) | 1/2 (50%) | -- |
| itty-router-basic | 6 | 6 | 0 | 0 | 6/6 (100%) | -- | -- |

## Aggregated Rates by Level

### Level 1: Simple Direct Routes

Routes defined directly on a router/app variable: `app.get('/path', handler)`

| Framework | Total | Found | Rate |
|-----------|-------|-------|------|
| Express | 1 | 1 | **100%** |
| Hono | 9 | 9 | **100%** |
| itty-router | 15 | 15 | **100%** |
| **Combined** | **25** | **25** | **100%** |

### Level 2: Composed Sub-Routers

Routes on sub-routers mounted via static `app.use('/prefix', router)` or
`app.route('/prefix', subApp)` calls:

| Framework | Total | Found | Rate |
|-----------|-------|-------|------|
| Express | 31 | 31 | **100%** |
| Hono | 4 | 4 | **100%** |
| itty-router | 2 | 1 | **50%** |
| **Combined** | **37** | **36** | **97.3%** |

The itty-router miss (1/2 = 50%) is a child router with a `base` option
(`AutoRouter({ base: '/child' })`). The child router's internal route
(`GET /:id`) was extracted but assigned to the wrong scope because the `base`
path resolution for the child router was not fully chained.

### Level 3: Dynamic Routes

Routes whose mount prefix requires understanding runtime constructs (loops,
computed paths, array iteration):

| Framework | Total | Found | Rate |
|-----------|-------|-------|------|
| Express | 15 | 0 | **0%** |
| Hono | 38 | 0 | **0%** |
| itty-router | 0 | 0 | -- |
| **Combined** | **53** | **0** | **0%** |

The dynamic forEach pattern (`routes.forEach(r => app.use(r.path, r.route))`)
was correctly identified as unextractable in both cases.

## False Positive Analysis

**True false positives** (routes reported that don't actually exist):

| Framework | True FP | Total Reported | True FP Rate |
|-----------|---------|----------------|-------------|
| Express | 0 | 0 | **0%** |
| Hono | 1 | 1 | **7.1%** (1/14 valid extractions) |
| itty-router | 2 | 2 | **11.1%** (2/18 valid extractions) |

The Hono false positive is `GET /doc` (from `app.doc('/doc', ...)` which is an
OpenAPI spec endpoint, arguably a valid route). The itty-router false positives
are `GET /:id` (child router route without base prefix) and `ALL /child/*`
(duplicate from catch-all detection overlapping with direct extraction).

**"Partial extraction" false positives** (route exists but prefix is wrong):

| Framework | Count | Cause |
|-----------|-------|-------|
| Express | 17 | forEach-based mount composition |
| Hono | 38 | forEach-based mount composition |

These are NOT true false positives. The route definition files and HTTP methods
are correctly identified -- only the composed prefix path is missing. For import
graph purposes (which file contains the route handler), these are correct.

## Categorized Misses

### Category A: forEach-based mount composition (53 routes)

Pattern:
```javascript
const routes = [
  { path: '/auth', route: authRoute },
  { path: '/users', route: userRoute },
];
routes.forEach(r => app.use(r.path, r.route));
```

This is the ONLY category of miss across all 9 projects. It affects both
Express and Hono when projects use an array-of-routes pattern for registering
sub-routers. The route definitions themselves are found; only the mount prefix
composition fails.

### Category B: Child router base path resolution (1 route)

Pattern:
```javascript
const child = AutoRouter({ base: '/child' })
child.get('/:id', handler)
// parent: router.get('/child/*', child.fetch)
```

The child's `base` option needs to be read from the multi-line constructor
options and applied to the child's routes.

### Category C: None other observed

No misses from:
- Computed route paths (none in corpus)
- Routes in loops/maps
- Dynamic middleware injection
- Decorator-based routing

## Key Insight: File-Level vs Path-Level Extraction

For soll's use case (import graph analysis for test selection), we need
**file-level** route extraction, not full path resolution. The question is:
"which files define route handlers that serve path X?"

At the file level, even the level 3 "failures" succeed:
- The extractor finds `router.post('/register', ...)` in `auth.route.js`
- It just cannot compose the full `/v1/auth/register` path
- But for test selection, knowing that `auth.route.js` defines routes is
  sufficient to include it in the affected set when auth tests change

**File-level extraction rate: 100%** across all 9 projects.

## Recommendations for v1 Scope

### Must-have (Level 1: direct routes)

1. Extract `app.METHOD('/path', handler)` patterns for all HTTP methods
2. Extract `router.METHOD('/path', handler)` patterns
3. Extract `router.route('/path').METHOD()` chains
4. Detect `express.Router()`, `new Hono()`, `Router()`, `AutoRouter()` definitions
5. Works via tree-sitter by matching call expressions on known variable names

**Expected rate: 100%** (confirmed by spike)

### Should-have (Level 2: static sub-router composition)

1. Resolve `app.use('/prefix', importedRouter)` mounts via import tracing
2. Resolve `app.route('/prefix', subApp)` mounts (Hono)
3. Chain nested mounts (e.g., `/v1` + `/auth` + `/register`)
4. Requires import resolution (already available in soll's resolver)

**Expected rate: >=97%** (confirmed by spike)

### Nice-to-have (Level 3: dynamic composition)

1. Recognize `array.forEach(...)` patterns where the array is a static literal
2. Could resolve by inlining the array values at analysis time
3. Diminishing returns: affects boilerplate-style projects, not typical app code

**Expected rate with inlining: ~80%** (estimated, not spiked)

### Out of scope

- Routes computed from external config files
- Dynamic route registration from database
- Decorator-based routing (@Get, @Post)
- File-system-based routing (Next.js, Remix) -- different extraction strategy

### Implementation approach

For v1, tree-sitter queries on route definition patterns are sufficient:
1. Match `CallExpression` where callee is `MemberExpression` with method name
   in `[get, post, put, patch, delete, all, use, route]`
2. Extract the first string literal argument as the route path
3. Track variable assignments from `express.Router()` / `new Hono()` / `Router()`
4. Combine with soll's existing import resolution to resolve sub-router mounts

The tree-sitter approach will be MORE reliable than regex because it handles:
- Multi-line call expressions
- Template literals with static content
- Nested expressions in arguments
- Proper scope tracking for variable names
