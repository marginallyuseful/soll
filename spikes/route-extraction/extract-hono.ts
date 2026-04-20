/**
 * Hono route extraction prototype.
 *
 * Scans Hono project source files for statically-extractable route
 * definitions using regex-based heuristics. Measures extractability,
 * not production quality.
 *
 * Usage: deno run --allow-read --allow-write extract-hono.ts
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
  mechanism: "direct" | "subroute" | "basePath" | "dynamic";
}

interface HonoAppDef {
  varName: string;
  file: string;
  line: number;
  basePath?: string;
}

interface RouteMountDef {
  prefix: string;
  subAppVar: string;
  file: string;
  line: number;
}

interface ExtractionResult {
  routes: Route[];
  apps: HonoAppDef[];
  mounts: RouteMountDef[];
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
  // 1. OultimoCoder/cloudflare-planetscale-hono-boilerplate
  // -----------------------------------------------------------------------
  {
    name: "hono-planetscale-boilerplate",
    repo: "https://github.com/OultimoCoder/cloudflare-planetscale-hono-boilerplate",
    files: [
      {
        path: "src/index.ts",
        content: `
import { Hono } from 'hono';
import { cors } from 'hono/cors';
import { defaultRoutes } from './routes';

const app = new Hono<Environment>();

app.use('*', cors());
app.notFound(() => { throw new ApiError(404, 'Not found'); });

defaultRoutes.forEach((route) => {
  app.route(route.path, route.route);
});

export default app;
`,
      },
      {
        path: "src/routes/index.ts",
        content: `
import { route as authRoute } from './auth.route';
import { route as userRoute } from './user.route';

const base_path = 'v1';

export const defaultRoutes = [
  { path: \`/\${base_path}/auth\`, route: authRoute },
  { path: \`/\${base_path}/users\`, route: userRoute },
];
`,
      },
      {
        path: "src/routes/user.route.ts",
        content: `
import { Hono } from 'hono';
import { Environment } from '../../bindings';
import * as userController from '../controllers/user.controller';
import { auth } from '../middlewares/auth';

export const route = new Hono<Environment>();

route.post('/', auth('manageUsers'), userController.createUser);
route.get('/', auth('getUsers'), userController.getUsers);
route.get('/:userId', auth('getUsers'), userController.getUser);
route.patch('/:userId', auth('manageUsers'), userController.updateUser);
route.delete('/:userId', auth('manageUsers'), userController.deleteUser);
`,
      },
      {
        path: "src/routes/auth.route.ts",
        content: `
import { Hono } from 'hono';
import { Environment } from '../../bindings';
import * as authController from '../controllers/auth/auth.controller';
import * as githubController from '../controllers/auth/oauth/github.controller';
import * as googleController from '../controllers/auth/oauth/google.controller';
import * as spotifyController from '../controllers/auth/oauth/spotify.controller';
import * as discordController from '../controllers/auth/oauth/discord.controller';
import * as facebookController from '../controllers/auth/oauth/facebook.controller';
import * as appleController from '../controllers/auth/oauth/apple.controller';
import * as oauthController from '../controllers/auth/oauth/oauth.controller';
import { auth } from '../middlewares/auth';
import { rateLimit } from '../middlewares/rate-limiter';

export const route = new Hono<Environment>();

const twoMinutes = 120;
const oneRequest = 1;

route.post('/register', authController.register);
route.post('/login', authController.login);
route.post('/refresh-tokens', authController.refreshTokens);
route.post('/forgot-password', authController.forgotPassword);
route.post('/reset-password', authController.resetPassword);
route.post('/send-verification-email', auth(), rateLimit(twoMinutes, oneRequest), authController.sendVerificationEmail);
route.post('/verify-email', authController.verifyEmail);
route.get('/authorisations', auth(), authController.getAuthorisations);

route.get('/github/redirect', githubController.githubRedirect);
route.get('/google/redirect', googleController.googleRedirect);
route.get('/spotify/redirect', spotifyController.spotifyRedirect);
route.get('/discord/redirect', discordController.discordRedirect);
route.get('/facebook/redirect', facebookController.facebookRedirect);
route.get('/apple/redirect', appleController.appleRedirect);

route.post('/github/callback', githubController.githubCallback);
route.post('/spotify/callback', spotifyController.spotifyCallback);
route.post('/discord/callback', discordController.discordCallback);
route.post('/google/callback', googleController.googleCallback);
route.post('/facebook/callback', facebookController.facebookCallback);
route.post('/apple/callback', appleController.appleCallback);

route.post('/github/:userId', auth('manageUsers'), githubController.linkGithub);
route.post('/spotify/:userId', auth('manageUsers'), spotifyController.linkSpotify);
route.post('/discord/:userId', auth('manageUsers'), discordController.linkDiscord);
route.post('/google/:userId', auth('manageUsers'), googleController.linkGoogle);
route.post('/facebook/:userId', auth('manageUsers'), facebookController.linkFacebook);
route.post('/apple/:userId', auth('manageUsers'), appleController.linkApple);

route.delete('/github/:userId', auth('manageUsers'), githubController.deleteGithubLink);
route.delete('/spotify/:userId', auth('manageUsers'), spotifyController.deleteSpotifyLink);
route.delete('/discord/:userId', auth('manageUsers'), discordController.deleteDiscordLink);
route.delete('/google/:userId', auth('manageUsers'), googleController.deleteGoogleLink);
route.delete('/facebook/:userId', auth('manageUsers'), facebookController.deleteFacebookLink);
route.delete('/apple/:userId', auth('manageUsers'), appleController.deleteAppleLink);

route.post('/validate', oauthController.validateOauthOneTimeCode);
`,
      },
    ],
    groundTruth: [
      // User routes (mounted at /v1/users via dynamic forEach — level 3)
      { method: "POST", path: "/v1/users/", level: 3 },
      { method: "GET", path: "/v1/users/", level: 3 },
      { method: "GET", path: "/v1/users/:userId", level: 3 },
      { method: "PATCH", path: "/v1/users/:userId", level: 3 },
      { method: "DELETE", path: "/v1/users/:userId", level: 3 },
      // Auth routes (mounted at /v1/auth via dynamic forEach — level 3)
      { method: "POST", path: "/v1/auth/register", level: 3 },
      { method: "POST", path: "/v1/auth/login", level: 3 },
      { method: "POST", path: "/v1/auth/refresh-tokens", level: 3 },
      { method: "POST", path: "/v1/auth/forgot-password", level: 3 },
      { method: "POST", path: "/v1/auth/reset-password", level: 3 },
      { method: "POST", path: "/v1/auth/send-verification-email", level: 3 },
      { method: "POST", path: "/v1/auth/verify-email", level: 3 },
      { method: "GET", path: "/v1/auth/authorisations", level: 3 },
      { method: "GET", path: "/v1/auth/github/redirect", level: 3 },
      { method: "GET", path: "/v1/auth/google/redirect", level: 3 },
      { method: "GET", path: "/v1/auth/spotify/redirect", level: 3 },
      { method: "GET", path: "/v1/auth/discord/redirect", level: 3 },
      { method: "GET", path: "/v1/auth/facebook/redirect", level: 3 },
      { method: "GET", path: "/v1/auth/apple/redirect", level: 3 },
      { method: "POST", path: "/v1/auth/github/callback", level: 3 },
      { method: "POST", path: "/v1/auth/spotify/callback", level: 3 },
      { method: "POST", path: "/v1/auth/discord/callback", level: 3 },
      { method: "POST", path: "/v1/auth/google/callback", level: 3 },
      { method: "POST", path: "/v1/auth/facebook/callback", level: 3 },
      { method: "POST", path: "/v1/auth/apple/callback", level: 3 },
      { method: "POST", path: "/v1/auth/github/:userId", level: 3 },
      { method: "POST", path: "/v1/auth/spotify/:userId", level: 3 },
      { method: "POST", path: "/v1/auth/discord/:userId", level: 3 },
      { method: "POST", path: "/v1/auth/google/:userId", level: 3 },
      { method: "POST", path: "/v1/auth/facebook/:userId", level: 3 },
      { method: "POST", path: "/v1/auth/apple/:userId", level: 3 },
      { method: "DELETE", path: "/v1/auth/github/:userId", level: 3 },
      { method: "DELETE", path: "/v1/auth/spotify/:userId", level: 3 },
      { method: "DELETE", path: "/v1/auth/discord/:userId", level: 3 },
      { method: "DELETE", path: "/v1/auth/google/:userId", level: 3 },
      { method: "DELETE", path: "/v1/auth/facebook/:userId", level: 3 },
      { method: "DELETE", path: "/v1/auth/apple/:userId", level: 3 },
      { method: "POST", path: "/v1/auth/validate", level: 3 },
    ],
  },

  // -----------------------------------------------------------------------
  // 2. gregalexsmith/workers-hono-api
  // -----------------------------------------------------------------------
  {
    name: "workers-hono-api",
    repo: "https://github.com/gregalexsmith/workers-hono-api",
    files: [
      {
        path: "src/index.ts",
        content: `
import { swaggerUI } from '@hono/swagger-ui';
import { csrf, validateRequest } from './middleware';
import { Context } from './types';
import authRoutes from './auth/routes';
import taskRoutes from './task/routes';
import { OpenAPIHono } from '@hono/zod-openapi';

const app = new OpenAPIHono<Context>();

app.use('*', csrf());
app.use('*', validateRequest());

app.get('/', (c) => c.redirect('/ui'));

app.route('/auth', authRoutes);
app.route('/tasks', taskRoutes);

app.doc('/doc', {
  openapi: '3.0.0',
  info: { version: '1.0.0', title: 'Example API' },
});

app.get('/ui', swaggerUI({ url: '/doc' }));

export default app;
`,
      },
      {
        path: "src/task/routes.ts",
        content: `
import { OpenAPIHono } from '@hono/zod-openapi';
import { Context } from '../types';
import { TaskModule } from './modules';

const app = new OpenAPIHono<Context>();

app.get('/', async (c) => {
  const user = c.get('user');
  if (!user) return c.json({ error: 'Unauthorized' }, 401);
  const tasks = await TaskModule.getAll(c.env.DB, user.id);
  return c.json(tasks, 200);
});

app.post('/', async (c) => {
  const user = c.get('user');
  if (!user) return c.json({ error: 'Unauthorized' }, 401);
  const body = await c.req.json();
  const task = await TaskModule.create(c.env.DB, { content: body.content, user_id: user.id });
  return c.json(task, 201);
});

export default app;
`,
      },
      {
        path: "src/auth/routes.ts",
        content: `
import { OpenAPIHono } from '@hono/zod-openapi';
import { Context } from '../types';

const app = new OpenAPIHono<Context>();

app.post('/register', async (c) => { /* ... */ });
app.post('/login', async (c) => { /* ... */ });

export default app;
`,
      },
    ],
    groundTruth: [
      // Direct routes on main app
      { method: "GET", path: "/", level: 1 },
      { method: "GET", path: "/ui", level: 1 },
      // Mounted auth routes
      { method: "POST", path: "/auth/register", level: 2 },
      { method: "POST", path: "/auth/login", level: 2 },
      // Mounted task routes
      { method: "GET", path: "/tasks/", level: 2 },
      { method: "POST", path: "/tasks/", level: 2 },
    ],
  },

  // -----------------------------------------------------------------------
  // 3. Marc-Kruiss/Hono-Clouflare-Worker-Todo-Api
  // -----------------------------------------------------------------------
  {
    name: "hono-todo-api",
    repo: "https://github.com/Marc-Kruiss/Hono-Clouflare-Worker-Todo-Api",
    files: [
      {
        path: "src/index.ts",
        content: `
import { Hono } from 'hono';
import { cors } from 'hono/cors';
import { jwt } from 'hono/jwt';

type Bindings = { MY_KV: KVNamespace; JWT_SECRET: string; };
type Variables = { user: any; myVar: string; };

const app = new Hono<{ Bindings: Bindings; Variables: Variables }>();

app.use('*', cors());

const hello = async (c, next) => { c.set('myVar', 'hello middleware'); await next(); };
const contextSetter = async (c, next) => { c.set('myVar', c.get('myVar') + ' context'); await next(); };

app.get('/', hello, contextSetter, (c) => c.text(c.get('myVar')));
app.get('/error', (c) => { /* validate schema */ });
app.get('/ghl', async (c) => { /* log request body */ });

app.use('/api/*', jwt({ secret: 'mySecretKey' }));

app.get('/todos', async (c) => {
  const user = c.get('user');
  const value = await c.env.MY_KV.get(user.sub + ':todos');
  return c.json(JSON.parse(value || '[]'));
});

app.get('/api/todos', async (c) => {
  const payload = c.get('jwtPayload');
  const value = await c.env.MY_KV.get('todos');
  return c.json(JSON.parse(value || '[]'));
});

app.post('/api/todos', async (c) => {
  const body = await c.req.json();
  // validate and store
  return c.json({ message: 'Created' }, 201);
});

app.get('/docs', swaggerUI({ url: '/swagger-spec' }));

export default app;
`,
      },
    ],
    groundTruth: [
      { method: "GET", path: "/", level: 1 },
      { method: "GET", path: "/error", level: 1 },
      { method: "GET", path: "/ghl", level: 1 },
      { method: "GET", path: "/todos", level: 1 },
      { method: "GET", path: "/api/todos", level: 1 },
      { method: "POST", path: "/api/todos", level: 1 },
      { method: "GET", path: "/docs", level: 1 },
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
    apps: [],
    mounts: [],
    dynamicCandidates: [],
  };

  const lines = content.split("\n");

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    const lineNum = i + 1;
    const trimmed = line.trim();

    // Detect new Hono() / new OpenAPIHono() definitions
    const honoDefMatch = trimmed.match(
      /(?:const|let|var)\s+(\w+)\s*=\s*new\s+(?:OpenAPI)?Hono/,
    );
    if (honoDefMatch) {
      result.apps.push({
        varName: honoDefMatch[1],
        file: filePath,
        line: lineNum,
      });
    }

    // Detect app.route('/prefix', subApp) mounts
    const routeMountMatch = trimmed.match(
      /(\w+)\.route\s*\(\s*['"`]([^'"`]+)['"`]\s*,\s*(\w+)\s*\)/,
    );
    if (routeMountMatch) {
      result.mounts.push({
        prefix: routeMountMatch[2],
        subAppVar: routeMountMatch[3],
        file: filePath,
        line: lineNum,
      });
    }

    // Detect app.basePath('/prefix') — modifies the app's base path
    const basePathMatch = trimmed.match(
      /(\w+)\.basePath\s*\(\s*['"`]([^'"`]+)['"`]\s*\)/,
    );
    if (basePathMatch) {
      // Update or annotate the app definition
      const app = result.apps.find((a) => a.varName === basePathMatch[1]);
      if (app) {
        app.basePath = basePathMatch[2];
      }
    }

    // Detect direct route definitions: app.get('/path', ...) etc.
    // We need to ensure the calling variable is a known Hono app, not `c` (context).
    const knownAppVars = new Set(result.apps.map((a) => a.varName));
    // Also check for common Hono app variable names that may be defined before
    // we've seen the `new Hono()` line (e.g. in chained exports)
    for (const method of HTTP_METHODS) {
      const routeRegex = new RegExp(
        `(\\w+)\\.(${method})\\s*\\(\\s*['"\`](\\/[^'"\`]*)['"\`]`,
        "i",
      );
      const routeMatch = trimmed.match(routeRegex);
      if (routeMatch) {
        const callerVar = routeMatch[1];
        // Skip context calls like c.get('user'), c.get('jwtPayload')
        // Route paths always start with /
        // Also skip if caller is 'c' or 'ctx' (Hono context variables)
        if (callerVar === "c" || callerVar === "ctx" || callerVar === "req") {
          continue;
        }
        // Make sure this isn't an app.route() mount (already handled)
        if (method === "route" || routeMatch[2].toLowerCase() === "route") {
          continue;
        }
        result.routes.push({
          method: method.toUpperCase(),
          path: routeMatch[3],
          file: filePath,
          line: lineNum,
          level: 1,
          mechanism: "direct",
        });
      }
    }

    // Detect dynamic forEach pattern for mounts
    if (
      /\.forEach\s*\(/.test(trimmed) &&
      /\.route\s*\(/.test(
        lines.slice(i, Math.min(i + 5, lines.length)).join(" "),
      )
    ) {
      result.dynamicCandidates.push({
        file: filePath,
        line: lineNum,
        text: trimmed,
      });
    }

    // Detect app.doc() (OpenAPI doc endpoint)
    const docMatch = trimmed.match(
      /(\w+)\.doc\s*\(\s*['"`]([^'"`]+)['"`]/,
    );
    if (docMatch) {
      result.routes.push({
        method: "GET",
        path: docMatch[2],
        file: filePath,
        line: lineNum,
        level: 1,
        mechanism: "direct",
      });
    }
  }

  return result;
}

// ---------------------------------------------------------------------------
// Composition — resolve mounts to full paths
// ---------------------------------------------------------------------------

interface ResolvedRoute {
  method: string;
  fullPath: string;
  level: 1 | 2;
  file: string;
  line: number;
}

/**
 * Build a map from import variable name to source file path.
 */
function buildImportMap(
  fileContent: string,
  projectFiles: { path: string }[],
): Map<string, string> {
  const map = new Map<string, string>();
  const lines = fileContent.split("\n");

  for (const line of lines) {
    const trimmed = line.trim();

    // ES import default: import X from './foo'
    const defaultImportMatch = trimmed.match(
      /import\s+(\w+)\s+from\s+['"`]([^'"`]+)['"`]/,
    );
    if (defaultImportMatch) {
      const resolved = resolveImportPath(defaultImportMatch[2], projectFiles);
      if (resolved) {
        map.set(defaultImportMatch[1], resolved);
      }
    }

    // ES import named: import { X } from './foo' / import { x as Y } from './foo'
    const namedImportMatch = trimmed.match(
      /import\s+\{([^}]+)\}\s+from\s+['"`]([^'"`]+)['"`]/,
    );
    if (namedImportMatch) {
      const resolved = resolveImportPath(namedImportMatch[2], projectFiles);
      if (resolved) {
        const names = namedImportMatch[1].split(",").map((n) => {
          const parts = n.trim().split(/\s+as\s+/);
          return parts[parts.length - 1].trim();
        });
        for (const name of names) {
          map.set(name, resolved);
        }
      }
    }

    // CommonJS require
    const requireMatch = trimmed.match(
      /(?:const|let|var)\s+(\w+)\s*=\s*require\s*\(\s*['"`]([^'"`]+)['"`]\s*\)/,
    );
    if (requireMatch) {
      const resolved = resolveImportPath(requireMatch[2], projectFiles);
      if (resolved) {
        map.set(requireMatch[1], resolved);
      }
    }
  }

  return map;
}

function resolveImportPath(
  importPath: string,
  projectFiles: { path: string }[],
): string | undefined {
  const baseName = importPath.replace(/^\.\//, "").replace(/\.\.\//g, "");
  const candidates = [
    baseName,
    baseName + ".js",
    baseName + ".ts",
    baseName + ".tsx",
    baseName + "/index.js",
    baseName + "/index.ts",
  ];
  for (const candidate of candidates) {
    const match = projectFiles.find(
      (f) => f.path === candidate || f.path.endsWith("/" + candidate),
    );
    if (match) return match.path;
  }
  return undefined;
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

  const allMounts: RouteMountDef[] = [];
  const allRoutes: Route[] = [];
  const allApps: HonoAppDef[] = [];
  const allDynamic: { file: string; line: number; text: string }[] = [];

  for (const { extraction } of perFile) {
    allRoutes.push(...extraction.routes);
    allApps.push(...extraction.apps);
    allMounts.push(...extraction.mounts);
    allDynamic.push(...extraction.dynamicCandidates);
  }

  // Build import maps for each file
  const importMaps = new Map<string, Map<string, string>>();
  for (const f of projectFiles) {
    importMaps.set(f.path, buildImportMap(f.content, projectFiles));
  }

  // Resolve mounts: mount.subAppVar -> source file via import map
  interface ResolvedMount {
    prefix: string;
    sourceFile: string;
    mountFile: string;
  }

  const resolvedMounts: ResolvedMount[] = [];
  for (const mount of allMounts) {
    const importMap = importMaps.get(mount.file);
    if (importMap) {
      const sourceFile = importMap.get(mount.subAppVar);
      if (sourceFile) {
        resolvedMounts.push({
          prefix: mount.prefix,
          sourceFile,
          mountFile: mount.file,
        });
      }
    }
  }

  // Build prefix chain for each route file
  function getPrefixChain(routeFile: string, visited: Set<string> = new Set()): string {
    if (visited.has(routeFile)) return "";
    visited.add(routeFile);
    const mount = resolvedMounts.find((m) => m.sourceFile === routeFile);
    if (!mount) return "";
    const parentPrefix = getPrefixChain(mount.mountFile, visited);
    return parentPrefix + mount.prefix;
  }

  const resolved: ResolvedRoute[] = [];

  for (const route of allRoutes) {
    const prefix = getPrefixChain(route.file);
    const fullPath = normalizePath(prefix + route.path);
    resolved.push({
      method: route.method,
      fullPath,
      level: prefix ? 2 : 1,
      file: route.file,
      line: route.line,
    });
  }

  return { resolved, dynamicCandidates: allDynamic };
}

function normalizePath(p: string): string {
  let normalized = p.replace(/\/+/g, "/");
  if (!normalized.startsWith("/")) normalized = "/" + normalized;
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

function compareResults(
  project: ProjectSource,
  resolved: ResolvedRoute[],
  dynamicCount: number,
): ComparisonResult {
  const found: { method: string; path: string; level: 1 | 2 | 3 }[] = [];
  const missed: { method: string; path: string; level: 1 | 2 | 3 }[] = [];

  for (const gt of project.groundTruth) {
    const match = resolved.find(
      (r) =>
        r.method === gt.method &&
        normalizePath(r.fullPath) === normalizePath(gt.path),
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
        (gt) =>
          gt.method === r.method &&
          normalizePath(gt.path) === normalizePath(r.fullPath),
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
    framework: "hono",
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
    new URL("./result-hono.json", import.meta.url),
    JSON.stringify(output, null, 2),
  );
  console.log("\n--- Hono results written to result-hono.json ---");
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
