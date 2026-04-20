/**
 * Express route extraction prototype.
 *
 * Scans Express project source files for statically-extractable route
 * definitions using regex-based heuristics. Measures extractability,
 * not production quality.
 *
 * Usage: deno run --allow-read --allow-write extract-express.ts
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
  /** How the route was detected */
  mechanism:
    | "direct"
    | "router-mount"
    | "static-mount"
    | "composed"
    | "dynamic";
}

interface RouterDef {
  varName: string;
  file: string;
  line: number;
}

interface MountDef {
  prefix: string;
  routerVar: string;
  file: string;
  line: number;
}

interface ExtractionResult {
  routes: Route[];
  routers: RouterDef[];
  mounts: MountDef[];
  /** Lines that look route-ish but could not be statically parsed */
  dynamicCandidates: { file: string; line: number; text: string }[];
}

// ---------------------------------------------------------------------------
// Corpus — inline source text fetched from GitHub during research
// ---------------------------------------------------------------------------

/**
 * Each project entry contains the raw source text of route files
 * (copy-pasted from GitHub raw URLs during corpus collection).
 */
interface ProjectSource {
  name: string;
  repo: string;
  files: { path: string; content: string }[];
  /** Manually-enumerated ground truth routes (method + full path) */
  groundTruth: { method: string; path: string; level: 1 | 2 | 3 }[];
}

const projects: ProjectSource[] = [
  // -----------------------------------------------------------------------
  // 1. hagopj13/node-express-boilerplate
  // -----------------------------------------------------------------------
  {
    name: "node-express-boilerplate",
    repo: "https://github.com/hagopj13/node-express-boilerplate",
    files: [
      {
        path: "src/app.js",
        content: `
const express = require('express');
const routes = require('./routes/v1');
const app = express();
if (config.env === 'production') {
  app.use('/v1/auth', authLimiter);
}
app.use('/v1', routes);
module.exports = app;
`,
      },
      {
        path: "src/routes/v1/index.js",
        content: `
const express = require('express');
const authRoute = require('./auth.route');
const userRoute = require('./user.route');
const docsRoute = require('./docs.route');
const config = require('../../config/config');

const router = express.Router();

const defaultRoutes = [
  { path: '/auth', route: authRoute },
  { path: '/users', route: userRoute },
];

const devRoutes = [
  { path: '/docs', route: docsRoute },
];

defaultRoutes.forEach((route) => {
  router.use(route.path, route.route);
});

if (config.env === 'development') {
  devRoutes.forEach((route) => {
    router.use(route.path, route.route);
  });
}

module.exports = router;
`,
      },
      {
        path: "src/routes/v1/auth.route.js",
        content: `
const express = require('express');
const validate = require('../../middlewares/validate');
const authValidation = require('../../validations/auth.validation');
const authController = require('../../controllers/auth.controller');
const auth = require('../../middlewares/auth');

const router = express.Router();

router.post('/register', validate(authValidation.register), authController.register);
router.post('/login', validate(authValidation.login), authController.login);
router.post('/logout', validate(authValidation.logout), authController.logout);
router.post('/refresh-tokens', validate(authValidation.refreshTokens), authController.refreshTokens);
router.post('/forgot-password', validate(authValidation.forgotPassword), authController.forgotPassword);
router.post('/reset-password', validate(authValidation.resetPassword), authController.resetPassword);
router.post('/send-verification-email', auth(), authController.sendVerificationEmail);
router.post('/verify-email', validate(authValidation.verifyEmail), authController.verifyEmail);

module.exports = router;
`,
      },
      {
        path: "src/routes/v1/user.route.js",
        content: `
const express = require('express');
const auth = require('../../middlewares/auth');
const validate = require('../../middlewares/validate');
const userValidation = require('../../validations/user.validation');
const userController = require('../../controllers/user.controller');

const router = express.Router();

router.route('/')
  .post(auth('manageUsers'), validate(userValidation.createUser), userController.createUser)
  .get(auth('getUsers'), validate(userValidation.getUsers), userController.getUsers);

router.route('/:userId')
  .get(auth('getUsers'), validate(userValidation.getUser), userController.getUser)
  .patch(auth('manageUsers'), validate(userValidation.updateUser), userController.updateUser)
  .delete(auth('manageUsers'), validate(userValidation.deleteUser), userController.deleteUser);

module.exports = router;
`,
      },
      {
        path: "src/routes/v1/docs.route.js",
        content: `
const express = require('express');
const swaggerJsdoc = require('swagger-jsdoc');
const swaggerUi = require('swagger-ui-express');

const router = express.Router();

router.use('/', swaggerUi.serve);
router.get('/', swaggerUi.setup(specs, { explorer: true }));

module.exports = router;
`,
      },
    ],
    groundTruth: [
      // auth routes — raw definitions are level 1, but full composed paths
      // require traversing a forEach loop (level 3 composition).
      // We classify these as level 3 because the mount prefix cannot be
      // statically resolved without understanding the forEach array iteration.
      { method: "POST", path: "/v1/auth/register", level: 3 },
      { method: "POST", path: "/v1/auth/login", level: 3 },
      { method: "POST", path: "/v1/auth/logout", level: 3 },
      { method: "POST", path: "/v1/auth/refresh-tokens", level: 3 },
      { method: "POST", path: "/v1/auth/forgot-password", level: 3 },
      { method: "POST", path: "/v1/auth/reset-password", level: 3 },
      { method: "POST", path: "/v1/auth/send-verification-email", level: 3 },
      { method: "POST", path: "/v1/auth/verify-email", level: 3 },
      // user routes (mounted via forEach — level 3)
      { method: "POST", path: "/v1/users/", level: 3 },
      { method: "GET", path: "/v1/users/", level: 3 },
      { method: "GET", path: "/v1/users/:userId", level: 3 },
      { method: "PATCH", path: "/v1/users/:userId", level: 3 },
      { method: "DELETE", path: "/v1/users/:userId", level: 3 },
      // docs routes (mounted via forEach + conditional — level 3)
      { method: "USE", path: "/v1/docs/", level: 3 },
      { method: "GET", path: "/v1/docs/", level: 3 },
    ],
  },

  // -----------------------------------------------------------------------
  // 2. ryanmarion/node-rest-api
  // -----------------------------------------------------------------------
  {
    name: "node-rest-api",
    repo: "https://github.com/ryanmarion/node-rest-api",
    files: [
      {
        path: "app.js",
        content: `
const express = require('express');
const app = express();
const productRoutes = require('./api/routes/products');
const orderRoutes = require('./api/routes/orders');
const userRoutes = require('./api/routes/user');

app.use('/uploads', express.static('uploads'));
app.use('/products', productRoutes);
app.use('/orders', orderRoutes);
app.use('/user', userRoutes);

module.exports = app;
`,
      },
      {
        path: "api/routes/products.js",
        content: `
const express = require('express');
const router = express.Router();
const checkAuth = require('../middleware/check-auth');
const ProductsController = require('../controllers/products');

router.get('/', ProductsController.products_get_all);
router.post('/', checkAuth, upload.single('productImage'), ProductsController.products_create_product);
router.get('/:productId', ProductsController.products_get_product);
router.patch('/:productId', checkAuth, ProductsController.products_update_product);
router.delete('/:productId', checkAuth, ProductsController.products_delete_product);

module.exports = router;
`,
      },
      {
        path: "api/routes/orders.js",
        content: `
const express = require('express');
const router = express.Router();
const checkAuth = require('../middleware/check-auth');
const OrdersController = require('../controllers/orders');

router.get('/', checkAuth, OrdersController.orders_get_all);
router.post('/', checkAuth, OrdersController.orders_create_order);
router.get('/:orderId', checkAuth, OrdersController.orders_get_order);
router.delete('/:orderId', checkAuth, OrdersController.orders_delete_order);

module.exports = router;
`,
      },
      {
        path: "api/routes/user.js",
        content: `
const express = require('express');
const router = express.Router();
const checkAuth = require('../middleware/check-auth');
const UsersController = require('../controllers/users');

router.post('/signup', UsersController.user_signup);
router.post('/login', UsersController.user_login);
router.delete('/:userId', checkAuth, UsersController.user_delete);

module.exports = router;
`,
      },
    ],
    groundTruth: [
      // products (mounted at /products)
      { method: "GET", path: "/products/", level: 2 },
      { method: "POST", path: "/products/", level: 2 },
      { method: "GET", path: "/products/:productId", level: 2 },
      { method: "PATCH", path: "/products/:productId", level: 2 },
      { method: "DELETE", path: "/products/:productId", level: 2 },
      // orders (mounted at /orders)
      { method: "GET", path: "/orders/", level: 2 },
      { method: "POST", path: "/orders/", level: 2 },
      { method: "GET", path: "/orders/:orderId", level: 2 },
      { method: "DELETE", path: "/orders/:orderId", level: 2 },
      // user (mounted at /user)
      { method: "POST", path: "/user/signup", level: 2 },
      { method: "POST", path: "/user/login", level: 2 },
      { method: "DELETE", path: "/user/:userId", level: 2 },
      // static mount
      { method: "STATIC", path: "/uploads", level: 1 },
    ],
  },

  // -----------------------------------------------------------------------
  // 3. skopekreep/typescript-node-express-realworld-example-app
  // -----------------------------------------------------------------------
  {
    name: "realworld-express-ts",
    repo: "https://github.com/skopekreep/typescript-node-express-realworld-example-app",
    files: [
      {
        path: "src/routes/index.ts",
        content: `
import { Router } from 'express';
import { TagRoutes } from './tag-routes';
import { UsersRoutes } from './users-routes';
import { ProfilesRoutes } from './profiles-routes';
import { ArticlesRoutes } from './articles-routes';

const router: Router = Router();

router.use('/tags', TagRoutes);
router.use('/', UsersRoutes);
router.use('/profiles', ProfilesRoutes);
router.use('/articles', ArticlesRoutes);

export const MainRouter: Router = router;
`,
      },
      {
        path: "src/routes/tag-routes.ts",
        content: `
import { Router } from 'express';

const router: Router = Router();

router.get('/', (req, res, next) => {
  Article.find().distinct('tagList').then((tagsArray) => {
    return res.json({tags: tagsArray});
  }).catch(next);
});

export const TagRoutes: Router = router;
`,
      },
      {
        path: "src/routes/users-routes.ts",
        content: `
import { Router } from 'express';

const router: Router = Router();

router.get('/api/user', auth.required, (req, res, next) => { /* ... */ });
router.put('/api/user', auth.required, (req, res, next) => { /* ... */ });
router.post('/api/users', (req, res, next) => { /* ... */ });
router.post('/api/users/login', (req, res, next) => { /* ... */ });

export const UsersRoutes: Router = router;
`,
      },
      {
        path: "src/routes/profiles-routes.ts",
        content: `
import { Router } from 'express';

const router: Router = Router();

router.param('username', (req, res, next, username) => { /* ... */ });
router.get('/:username', auth.optional, (req, res, next) => { /* ... */ });
router.post('/:username/follow', auth.required, (req, res, next) => { /* ... */ });
router.delete('/:username/follow', auth.required, (req, res, next) => { /* ... */ });

export const ProfilesRoutes: Router = router;
`,
      },
      {
        path: "src/routes/articles-routes.ts",
        content: `
import { Router } from 'express';

const router: Router = Router();

router.param('article', (req, res, next, slug) => { /* ... */ });
router.param('comment', (req, res, next, id) => { /* ... */ });

router.get('/', auth.optional, (req, res, next) => { /* list articles */ });
router.get('/feed', auth.required, (req, res, next) => { /* user feed */ });
router.post('/', auth.required, (req, res, next) => { /* create article */ });
router.get('/:article', auth.optional, (req, res, next) => { /* get article */ });
router.put('/:article', auth.required, (req, res, next) => { /* update article */ });
router.delete('/:article', auth.required, (req, res, next) => { /* delete article */ });
router.post('/:article/favorite', auth.required, (req, res, next) => { /* favorite */ });
router.delete('/:article/favorite', auth.required, (req, res, next) => { /* unfavorite */ });
router.get('/:article/comments', auth.optional, (req, res, next) => { /* list comments */ });
router.post('/:article/comments', auth.required, (req, res, next) => { /* add comment */ });
router.delete('/:article/comments/:comment', auth.required, (req, res, next) => { /* delete comment */ });

export const ArticlesRoutes: Router = router;
`,
      },
    ],
    groundTruth: [
      // Tags (mounted at /tags)
      { method: "GET", path: "/tags/", level: 2 },
      // Users (mounted at /) — note: paths include /api/ prefix directly
      { method: "GET", path: "/api/user", level: 2 },
      { method: "PUT", path: "/api/user", level: 2 },
      { method: "POST", path: "/api/users", level: 2 },
      { method: "POST", path: "/api/users/login", level: 2 },
      // Profiles (mounted at /profiles)
      { method: "GET", path: "/profiles/:username", level: 2 },
      { method: "POST", path: "/profiles/:username/follow", level: 2 },
      { method: "DELETE", path: "/profiles/:username/follow", level: 2 },
      // Articles (mounted at /articles)
      { method: "GET", path: "/articles/", level: 2 },
      { method: "GET", path: "/articles/feed", level: 2 },
      { method: "POST", path: "/articles/", level: 2 },
      { method: "GET", path: "/articles/:article", level: 2 },
      { method: "PUT", path: "/articles/:article", level: 2 },
      { method: "DELETE", path: "/articles/:article", level: 2 },
      { method: "POST", path: "/articles/:article/favorite", level: 2 },
      { method: "DELETE", path: "/articles/:article/favorite", level: 2 },
      { method: "GET", path: "/articles/:article/comments", level: 2 },
      { method: "POST", path: "/articles/:article/comments", level: 2 },
      {
        method: "DELETE",
        path: "/articles/:article/comments/:comment",
        level: 2,
      },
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
    mounts: [],
    dynamicCandidates: [],
  };

  const lines = content.split("\n");

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    const lineNum = i + 1;
    const trimmed = line.trim();

    // Detect express.Router() definitions
    // Matches: const router = express.Router(); / Router();
    const routerDefMatch = trimmed.match(
      /(?:const|let|var)\s+(\w+)\s*(?::\s*\w+)?\s*=\s*(?:express\.)?Router\(\)/,
    );
    if (routerDefMatch) {
      result.routers.push({
        varName: routerDefMatch[1],
        file: filePath,
        line: lineNum,
      });
    }

    // Detect app = express() definitions
    const appDefMatch = trimmed.match(
      /(?:const|let|var)\s+(\w+)\s*=\s*express\(\)/,
    );
    if (appDefMatch) {
      result.routers.push({
        varName: appDefMatch[1],
        file: filePath,
        line: lineNum,
      });
    }

    // Detect direct route definitions: router.get('/path', ...) or app.post('/path', ...)
    for (const method of HTTP_METHODS) {
      // Pattern: varName.method('/path', ...)
      const routeRegex = new RegExp(
        `(\\w+)\\.(${method})\\s*\\(\\s*['"\`]([^'"\`]+)['"\`]`,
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
      }
    }

    // Detect router.route('/path').get().post()... chain
    const routeChainMatch = trimmed.match(
      /(\w+)\.route\s*\(\s*['"`]([^'"`]+)['"`]\s*\)/,
    );
    if (routeChainMatch) {
      const routePath = routeChainMatch[2];
      // Look for chained methods on same or subsequent lines
      const chainBlock = lines.slice(i, Math.min(i + 10, lines.length)).join(
        " ",
      );
      for (const method of HTTP_METHODS) {
        const chainMethodRe = new RegExp(`\\.${method}\\s*\\(`, "i");
        if (chainMethodRe.test(chainBlock)) {
          result.routes.push({
            method: method.toUpperCase(),
            path: routePath,
            file: filePath,
            line: lineNum,
            level: 1,
            mechanism: "direct",
          });
        }
      }
    }

    // Detect app.use('/prefix', routerVar) mounts
    const mountMatch = trimmed.match(
      /(\w+)\.use\s*\(\s*['"`]([^'"`]+)['"`]\s*,\s*(\w+)\s*\)/,
    );
    if (mountMatch) {
      result.mounts.push({
        prefix: mountMatch[2],
        routerVar: mountMatch[3],
        file: filePath,
        line: lineNum,
      });
    }

    // Detect app.use(route.path, route.route) forEach pattern — dynamic/level 3
    if (
      /\.forEach\s*\(/.test(trimmed) &&
      /\.use\s*\(/.test(
        lines.slice(i, Math.min(i + 5, lines.length)).join(" "),
      )
    ) {
      result.dynamicCandidates.push({
        file: filePath,
        line: lineNum,
        text: trimmed,
      });
    }

    // Detect express.static() mounts
    const staticMatch = trimmed.match(
      /(\w+)\.use\s*\(\s*['"`]([^'"`]+)['"`]\s*,\s*express\.static\s*\(/,
    );
    if (staticMatch) {
      result.routes.push({
        method: "STATIC",
        path: staticMatch[2],
        file: filePath,
        line: lineNum,
        level: 1,
        mechanism: "static-mount",
      });
    }

    // Detect router.use('/', middleware) (non-router mounts)
    const useMiddlewareMatch = trimmed.match(
      /(\w+)\.use\s*\(\s*['"`]([^'"`]+)['"`]\s*,\s*\w+\.serve\b/,
    );
    if (useMiddlewareMatch) {
      result.routes.push({
        method: "USE",
        path: useMiddlewareMatch[2],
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
 * Build a map from import variable name (as used in a file) to the source
 * file path it was imported from. Handles both CommonJS require and ES import.
 */
function buildImportMap(
  fileContent: string,
  projectFiles: { path: string }[],
): Map<string, string> {
  const map = new Map<string, string>();
  const lines = fileContent.split("\n");

  for (const line of lines) {
    const trimmed = line.trim();

    // ES import: import X from './foo' / import { X } from './foo'
    // Also: import { route as X } from './foo'
    const esImportMatch = trimmed.match(
      /import\s+(?:\{[^}]*\}|\w+)\s+from\s+['"`]([^'"`]+)['"`]/,
    );
    if (esImportMatch) {
      const importPath = esImportMatch[1];
      // Extract all imported names
      const namesMatch = trimmed.match(
        /import\s+(?:\{\s*([^}]+)\s*\}|(\w+))\s+from/,
      );
      if (namesMatch) {
        const names = namesMatch[1]
          ? namesMatch[1].split(",").map((n) => {
              // Handle 'route as authRoute' -> authRoute
              const parts = n.trim().split(/\s+as\s+/);
              return parts[parts.length - 1].trim();
            })
          : [namesMatch[2]];

        // Resolve import path to project file
        const resolved = resolveImportPath(importPath, projectFiles);
        if (resolved) {
          for (const name of names) {
            map.set(name, resolved);
          }
        }
      }
    }

    // CommonJS require: const X = require('./foo')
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

/**
 * Resolve a relative import path to a project file path.
 */
function resolveImportPath(
  importPath: string,
  projectFiles: { path: string }[],
): string | undefined {
  // Strip leading ./ or ../
  const baseName = importPath.replace(/^\.\//, "").replace(/\.\.\//g, "");
  // Try direct match, then with extensions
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
  // Extract from all files
  const perFile = projectFiles.map((f) => ({
    path: f.path,
    extraction: extractFromFile(f.path, f.content),
  }));

  // Collect all mounts and routes
  const allMounts: MountDef[] = [];
  const allRoutes: Route[] = [];
  const allRouters: RouterDef[] = [];
  const allDynamic: { file: string; line: number; text: string }[] = [];

  for (const { extraction } of perFile) {
    allRoutes.push(...extraction.routes);
    allRouters.push(...extraction.routers);
    allMounts.push(...extraction.mounts);
    allDynamic.push(...extraction.dynamicCandidates);
  }

  // Build import maps for each file
  const importMaps = new Map<string, Map<string, string>>();
  for (const f of projectFiles) {
    importMaps.set(f.path, buildImportMap(f.content, projectFiles));
  }

  // For each mount, resolve which file's router it references
  // mount.routerVar -> look up in the import map of mount.file -> get source file
  interface ResolvedMount {
    prefix: string;
    sourceFile: string; // the file whose router is being mounted
    mountFile: string;
  }

  const resolvedMounts: ResolvedMount[] = [];
  for (const mount of allMounts) {
    const importMap = importMaps.get(mount.file);
    if (importMap) {
      const sourceFile = importMap.get(mount.routerVar);
      if (sourceFile) {
        resolvedMounts.push({
          prefix: mount.prefix,
          sourceFile,
          mountFile: mount.file,
        });
      }
    }
  }

  // Now build the prefix chain for each route file
  // A route in file F gets prefix P if there's a mount (P, F) from some parent file
  // And the parent file itself may be mounted at another prefix
  function getPrefixChain(routeFile: string, visited: Set<string> = new Set()): string {
    if (visited.has(routeFile)) return "";
    visited.add(routeFile);

    // Find any mount that targets this file
    const mount = resolvedMounts.find((m) => m.sourceFile === routeFile);
    if (!mount) return "";

    // Recursively get the prefix of the parent mount file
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
  // Collapse double slashes, ensure leading slash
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

  // Find false positives (extracted but not in ground truth)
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
    framework: "express",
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
    new URL("./result-express.json", import.meta.url),
    JSON.stringify(output, null, 2),
  );
  console.log("\n--- Express results written to result-express.json ---");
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
