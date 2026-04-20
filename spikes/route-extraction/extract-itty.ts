/**
 * itty-router route extraction prototype.
 *
 * Scans itty-router project source files for statically-extractable route
 * definitions using regex-based heuristics. Measures extractability,
 * not production quality.
 *
 * Usage: deno run --allow-read --allow-write extract-itty.ts
 */

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

interface Route {
  method: string;
  path: string;
  file: string;
  line: number;
  level: 1 | 2 | 3;
  mechanism: "direct" | "child-router" | "catch-all" | "dynamic";
}

interface RouterDef {
  varName: string;
  kind: "Router" | "AutoRouter" | "IttyRouter";
  base?: string;
  file: string;
  line: number;
}

interface ExtractionResult {
  routes: Route[];
  routers: RouterDef[];
  dynamicCandidates: { file: string; line: number; text: string }[];
}

// ---------------------------------------------------------------------------
// Corpus — inline source text fetched from GitHub during research
// ---------------------------------------------------------------------------

interface ProjectSource {
  name: string;
  repo: string;
  files: { path: string; content: string }[];
  groundTruth: { method: string; path: string; level: 1 | 2 | 3 }[];
}

const projects: ProjectSource[] = [
  // -----------------------------------------------------------------------
  // 1. cloudflare/worker-template-router
  // -----------------------------------------------------------------------
  {
    name: "cf-worker-template-router",
    repo: "https://github.com/cloudflare/worker-template-router",
    files: [
      {
        path: "index.js",
        content: `
import { Router } from 'itty-router'

const router = Router()

router.get("/", () => {
  return new Response("Hello, world! This is the root page of your Worker template.")
})

router.get("/example/:text", ({ params }) => {
  let input = decodeURIComponent(params.text)
  let buffer = Buffer.from(input, "utf8")
  let base64 = buffer.toString("base64")
  return new Response(\`<p>Base64 encoding: <code>\${base64}</code></p>\`, {
    headers: { "Content-Type": "text/html" }
  })
})

router.post("/post", async request => {
  let fields = { "asn": request.cf.asn, "colo": request.cf.colo }
  if (request.headers.get("Content-Type") === "application/json") {
    fields["json"] = await request.json()
  }
  const returnData = JSON.stringify(fields, null, 2);
  return new Response(returnData, {
    headers: { "Content-Type": "application/json" }
  })
})

router.all("*", () => new Response("404, not found!", { status: 404 }))

addEventListener('fetch', (e) => {
  e.respondWith(router.handle(e.request))
})
`,
      },
    ],
    groundTruth: [
      { method: "GET", path: "/", level: 1 },
      { method: "GET", path: "/example/:text", level: 1 },
      { method: "POST", path: "/post", level: 1 },
      { method: "ALL", path: "*", level: 1 },
    ],
  },

  // -----------------------------------------------------------------------
  // 2. itty-router advanced example (AutoRouter with child router)
  // -----------------------------------------------------------------------
  {
    name: "itty-autorouter-advanced",
    repo: "https://github.com/kwhitley/itty-router (examples/bun-autorouter-advanced.ts)",
    files: [
      {
        path: "examples/bun-autorouter-advanced.ts",
        content: `
import { text } from 'text'
import { json } from 'json'
import { AutoRouter } from '../src/AutoRouter'
import { error } from 'error'
import { IRequest } from 'IttyRouter'
import { withParams } from 'withParams'

const router = AutoRouter({
  port: 3001,
  missing: () => error(404, 'Are you sure about that?'),
  format: () => {},
  before: [
    (r) => { r.date = new Date },
  ],
  finally: [
    (r, request) =>
      console.log(r.status, request.method, request.url, 'delivered in', Date.now() - request.date, 'ms from', request.date.toLocaleString()),
  ]
})

const childRouter = AutoRouter({
  base: '/child',
  missing: () => {},
})
  .get('/:id', ({ id }) => [ Number(id), Number(id) / 2 ])

router
  .get('/basic', () => new Response('Success!'))
  .get('/text', () => 'Success!')
  .get('/params/:foo', ({ foo }) => foo)
  .get('/json', () => ({ foo: 'bar' }))
  .get('/throw', (a) => a.b.c)
  .get('/child/*', childRouter.fetch)

export default router
`,
      },
    ],
    groundTruth: [
      { method: "GET", path: "/basic", level: 1 },
      { method: "GET", path: "/text", level: 1 },
      { method: "GET", path: "/params/:foo", level: 1 },
      { method: "GET", path: "/json", level: 1 },
      { method: "GET", path: "/throw", level: 1 },
      // Child router mount
      { method: "GET", path: "/child/*", level: 2 },
      // Child router's own route (needs base resolution)
      { method: "GET", path: "/child/:id", level: 2 },
    ],
  },

  // -----------------------------------------------------------------------
  // 3. itty-router basic Router example
  // -----------------------------------------------------------------------
  {
    name: "itty-router-basic",
    repo: "https://github.com/kwhitley/itty-router (examples/bun-router.ts)",
    files: [
      {
        path: "examples/bun-router.ts",
        content: `
import { IRequest, IRequestStrict } from 'IttyRouter'
import { Router } from '../src/Router'
import { error } from '../src/error'
import { json } from '../src/json'
import { withParams } from '../src/withParams'

const logger = (response, request) => {
  console.log(response.status, request.url, '@', new Date().toLocaleString())
}

const router = Router({
  port: 3001,
  before: [withParams],
  finally: [json, logger],
  catch: error,
})

router
  .get('/basic', () => new Response('Success!'))
  .get('/text', () => 'Success!')
  .get('/params/:foo', ({ foo }) => foo)
  .get('/json', () => ({ foo: 'bar' }))
  .get('/throw', a => a.b.c)
  .all('*', () => error(404))

export default router
`,
      },
    ],
    groundTruth: [
      { method: "GET", path: "/basic", level: 1 },
      { method: "GET", path: "/text", level: 1 },
      { method: "GET", path: "/params/:foo", level: 1 },
      { method: "GET", path: "/json", level: 1 },
      { method: "GET", path: "/throw", level: 1 },
      { method: "ALL", path: "*", level: 1 },
    ],
  },
];

// ---------------------------------------------------------------------------
// Extraction engine
// ---------------------------------------------------------------------------

const HTTP_METHODS = [
  "get",
  "post",
  "put",
  "patch",
  "delete",
  "all",
  "options",
  "head",
];

function extractFromFile(
  filePath: string,
  content: string,
): ExtractionResult {
  const result: ExtractionResult = {
    routes: [],
    routers: [],
    dynamicCandidates: [],
  };

  const lines = content.split("\n");

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    const lineNum = i + 1;
    const trimmed = line.trim();

    // Detect Router() / AutoRouter() / IttyRouter() definitions
    const routerDefMatch = trimmed.match(
      /(?:const|let|var)\s+(\w+)\s*=\s*(Router|AutoRouter|IttyRouter)\s*\(\s*(\{[^}]*\})?\s*\)/,
    );
    if (routerDefMatch) {
      const def: RouterDef = {
        varName: routerDefMatch[1],
        kind: routerDefMatch[2] as RouterDef["kind"],
        file: filePath,
        line: lineNum,
      };
      // Extract base path from options if present
      if (routerDefMatch[3]) {
        const baseMatch = routerDefMatch[3].match(
          /base:\s*['"`]([^'"`]+)['"`]/,
        );
        if (baseMatch) {
          def.base = baseMatch[1];
        }
      }
      result.routers.push(def);
    }

    // Also detect multi-line Router definitions
    if (!routerDefMatch) {
      const multiLineRouterMatch = trimmed.match(
        /(?:const|let|var)\s+(\w+)\s*=\s*(Router|AutoRouter|IttyRouter)\s*\(/,
      );
      if (
        multiLineRouterMatch &&
        !trimmed.includes(")") &&
        !trimmed.includes("=>")
      ) {
        // Multi-line definition — look ahead for base and closing
        const block = lines.slice(i, Math.min(i + 10, lines.length)).join(" ");
        const def: RouterDef = {
          varName: multiLineRouterMatch[1],
          kind: multiLineRouterMatch[2] as RouterDef["kind"],
          file: filePath,
          line: lineNum,
        };
        const baseMatch = block.match(/base:\s*['"`]([^'"`]+)['"`]/);
        if (baseMatch) {
          def.base = baseMatch[1];
        }
        result.routers.push(def);
      }
    }

    // Detect direct route definitions: router.get('/path', ...) or chained .get('/path', ...)
    for (const method of HTTP_METHODS) {
      // Standard: varName.method('/path', ...)
      const routeRegex = new RegExp(
        `(?:^|\\s)(\\w+)\\.(${method})\\s*\\(\\s*['"\`]([^'"\`]+)['"\`]`,
        "i",
      );
      const routeMatch = trimmed.match(routeRegex);
      if (routeMatch) {
        result.routes.push({
          method: method.toUpperCase(),
          path: routeMatch[3],
          file: filePath,
          line: lineNum,
          level: 1,
          mechanism: "direct",
        });
        continue;
      }

      // Chained: .method('/path', ...)  (no variable prefix, starting with dot)
      const chainedRegex = new RegExp(
        `^\\.(${method})\\s*\\(\\s*['"\`]([^'"\`]+)['"\`]`,
        "i",
      );
      const chainedMatch = trimmed.match(chainedRegex);
      if (chainedMatch) {
        result.routes.push({
          method: method.toUpperCase(),
          path: chainedMatch[2],
          file: filePath,
          line: lineNum,
          level: 1,
          mechanism: "direct",
        });
      }
    }

    // Detect child router forwarding: .all('*', childRouter.handle) or .get('/prefix/*', childRouter.fetch)
    const childForwardMatch = trimmed.match(
      /\.(?:all|get|post)\s*\(\s*['"`]([^'"`]+)['"`]\s*,\s*(\w+)\.(handle|fetch)\s*\)/,
    );
    if (childForwardMatch) {
      result.routes.push({
        method: "ALL",
        path: childForwardMatch[1],
        file: filePath,
        line: lineNum,
        level: 2,
        mechanism: "child-router",
      });
    }
  }

  return result;
}

// ---------------------------------------------------------------------------
// Composition — resolve child routers
// ---------------------------------------------------------------------------

interface ResolvedRoute {
  method: string;
  fullPath: string;
  level: 1 | 2;
  file: string;
  line: number;
}

function resolveRoutes(
  projectFiles: { path: string; content: string }[],
): {
  resolved: ResolvedRoute[];
  dynamicCandidates: { file: string; line: number; text: string }[];
} {
  const perFile = projectFiles.map((f) => ({
    path: f.path,
    extraction: extractFromFile(f.path, f.content),
  }));

  const allRoutes: Route[] = [];
  const allRouters: RouterDef[] = [];
  const allDynamic: { file: string; line: number; text: string }[] = [];

  for (const { extraction } of perFile) {
    allRoutes.push(...extraction.routes);
    allRouters.push(...extraction.routers);
    allDynamic.push(...extraction.dynamicCandidates);
  }

  const resolved: ResolvedRoute[] = [];

  // For child routers with a base path, resolve their routes
  for (const route of allRoutes) {
    // Find which router this route belongs to (by file proximity)
    const router = allRouters.find((r) => r.file === route.file);

    if (router?.base && route.mechanism !== "child-router") {
      // This route belongs to a child router with a base path
      const fullPath = normalizePath(router.base + route.path);
      resolved.push({
        method: route.method,
        fullPath,
        level: 2,
        file: route.file,
        line: route.line,
      });
    } else {
      resolved.push({
        method: route.method,
        fullPath: normalizePath(route.path),
        level: route.level as 1 | 2,
        file: route.file,
        line: route.line,
      });
    }
  }

  return { resolved, dynamicCandidates: allDynamic };
}

function normalizePath(p: string): string {
  let normalized = p.replace(/\/+/g, "/");
  if (!normalized.startsWith("/") && p !== "*") normalized = "/" + normalized;
  return normalized;
}

// ---------------------------------------------------------------------------
// Comparison
// ---------------------------------------------------------------------------

interface ComparisonResult {
  project: string;
  repo: string;
  totalGroundTruth: number;
  found: number;
  missed: { method: string; path: string; level: 1 | 2 | 3 }[];
  falsePositives: { method: string; fullPath: string }[];
  dynamicCandidates: number;
  level1: { total: number; found: number; rate: number };
  level2: { total: number; found: number; rate: number };
  level3: { total: number; found: number; rate: number };
}

function pathMatch(a: string, b: string): boolean {
  // Normalize both and compare
  const na = a === "*" ? "*" : normalizePath(a);
  const nb = b === "*" ? "*" : normalizePath(b);
  return na === nb;
}

function compareResults(
  project: ProjectSource,
  resolved: ResolvedRoute[],
  dynamicCount: number,
): ComparisonResult {
  const found: { method: string; path: string; level: 1 | 2 | 3 }[] = [];
  const missed: { method: string; path: string; level: 1 | 2 | 3 }[] = [];

  for (const gt of project.groundTruth) {
    const match = resolved.find(
      (r) => r.method === gt.method && pathMatch(r.fullPath, gt.path),
    );
    if (match) {
      found.push(gt);
    } else {
      missed.push(gt);
    }
  }

  const falsePositives = resolved.filter(
    (r) =>
      !project.groundTruth.some(
        (gt) => gt.method === r.method && pathMatch(gt.path, r.fullPath),
      ),
  );

  const level1GT = project.groundTruth.filter((gt) => gt.level === 1);
  const level2GT = project.groundTruth.filter((gt) => gt.level === 2);
  const level3GT = project.groundTruth.filter((gt) => gt.level === 3);

  const level1Found = found.filter((f) => f.level === 1);
  const level2Found = found.filter((f) => f.level === 2);
  const level3Found = found.filter((f) => f.level === 3);

  return {
    project: project.name,
    repo: project.repo,
    totalGroundTruth: project.groundTruth.length,
    found: found.length,
    missed,
    falsePositives: falsePositives.map((fp) => ({
      method: fp.method,
      fullPath: fp.fullPath,
    })),
    dynamicCandidates: dynamicCount,
    level1: {
      total: level1GT.length,
      found: level1Found.length,
      rate: level1GT.length > 0 ? level1Found.length / level1GT.length : 1,
    },
    level2: {
      total: level2GT.length,
      found: level2Found.length,
      rate: level2GT.length > 0 ? level2Found.length / level2GT.length : 1,
    },
    level3: {
      total: level3GT.length,
      found: level3Found.length,
      rate: level3GT.length > 0 ? level3Found.length / level3GT.length : 1,
    },
  };
}

// ---------------------------------------------------------------------------
// Main
// ---------------------------------------------------------------------------

function main() {
  const allResults: ComparisonResult[] = [];

  for (const project of projects) {
    console.log(`\n=== Extracting: ${project.name} ===`);
    const { resolved, dynamicCandidates } = resolveRoutes(project.files);

    console.log(`  Extracted ${resolved.length} routes:`);
    for (const r of resolved) {
      console.log(`    ${r.method.padEnd(8)} ${r.fullPath}`);
    }

    if (dynamicCandidates.length > 0) {
      console.log(
        `  Dynamic candidates (unextractable): ${dynamicCandidates.length}`,
      );
      for (const d of dynamicCandidates) {
        console.log(`    ${d.file}:${d.line} — ${d.text}`);
      }
    }

    const comparison = compareResults(
      project,
      resolved,
      dynamicCandidates.length,
    );
    allResults.push(comparison);

    console.log(
      `  Ground truth: ${comparison.totalGroundTruth}, Found: ${comparison.found}, Missed: ${comparison.missed.length}`,
    );
    if (comparison.missed.length > 0) {
      console.log(`  Missed routes:`);
      for (const m of comparison.missed) {
        console.log(`    [L${m.level}] ${m.method} ${m.path}`);
      }
    }
    if (comparison.falsePositives.length > 0) {
      console.log(`  False positives: ${comparison.falsePositives.length}`);
      for (const fp of comparison.falsePositives) {
        console.log(`    ${fp.method} ${fp.fullPath}`);
      }
    }
  }

  // Write results
  const output = {
    framework: "itty-router",
    timestamp: new Date().toISOString(),
    projects: allResults,
    summary: {
      level1: aggregateLevel(allResults, "level1"),
      level2: aggregateLevel(allResults, "level2"),
      level3: aggregateLevel(allResults, "level3"),
      overallExtractionRate:
        allResults.reduce((s, r) => s + r.found, 0) /
        allResults.reduce((s, r) => s + r.totalGroundTruth, 0),
      falsePositiveRate:
        allResults.reduce((s, r) => s + r.falsePositives.length, 0) /
        (allResults.reduce((s, r) => s + r.found, 0) +
          allResults.reduce((s, r) => s + r.falsePositives.length, 0)),
    },
  };

  Deno.writeTextFileSync(
    new URL("./result-itty.json", import.meta.url),
    JSON.stringify(output, null, 2),
  );
  console.log("\n--- itty-router results written to result-itty.json ---");
}

function aggregateLevel(
  results: ComparisonResult[],
  level: "level1" | "level2" | "level3",
) {
  const total = results.reduce((s, r) => s + r[level].total, 0);
  const found = results.reduce((s, r) => s + r[level].found, 0);
  return { total, found, rate: total > 0 ? found / total : 1 };
}

main();
