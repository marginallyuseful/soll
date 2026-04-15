# Documentation Pipeline Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add a Fumadocs documentation site to the existing `sites/landing/` Next.js app, with ecosystem-first content structure, soll theming (light + dark mode), a complete Jest adoption guide, and CI-gated Vercel deployments.

**Architecture:** Fumadocs MDX slots into the existing Next.js 15 App Router project at `sites/landing/`. Content lives in `sites/landing/content/docs/` as `.mdx` files. Fumadocs auto-generates sidebar navigation from the file tree. The existing soll design tokens (teal palette, Inter/JetBrains Mono fonts, sharp corners) are applied via CSS custom property overrides. Vercel deploys are gated by the existing scope-check job in CI.

**Tech Stack:** Next.js 15, Fumadocs (core + ui + mdx), Tailwind CSS 4, Shiki, Vercel CLI

**Spec:** `docs/superpowers/specs/2026-04-15-docs-pipeline-design.md`

---

## File Structure

```
sites/landing/
  source.config.ts                           # NEW — Fumadocs MDX content collection config
  next.config.ts                             # MODIFY — wrap with createMDX()
  tailwind.config.ts                         # MODIFY — add content paths for MDX, fumadocs preset
  tsconfig.json                              # MODIFY — add .source path alias
  package.json                               # MODIFY — add fumadocs dependencies
  src/
    app/
      layout.tsx                             # MODIFY — wrap with RootProvider, suppressHydrationWarning
      globals.css                            # MODIFY — import fumadocs CSS, add dark mode tokens
      docs/
        layout.tsx                           # NEW — DocsLayout with sidebar
        [[...slug]]/
          page.tsx                           # NEW — catch-all MDX renderer
    lib/
      source.ts                              # NEW — Fumadocs source loader
  content/
    docs/
      index.mdx                              # NEW — overview page
      meta.json                              # NEW — root sidebar ordering
      typescript/
        index.mdx                            # NEW — ecosystem overview
        meta.json                            # NEW
        package-managers.mdx                 # NEW — npm, pnpm, yarn, bun
        jest/
          meta.json                          # NEW
          adoption.mdx                       # NEW — complete guide
          guide.mdx                          # NEW — stub
        vitest/
          meta.json                          # NEW
          adoption.mdx                       # NEW — stub
          guide.mdx                          # NEW — stub
        bun/
          meta.json                          # NEW
          adoption.mdx                       # NEW — stub
          guide.mdx                          # NEW — stub
      kotlin/
        index.mdx                            # NEW — ecosystem overview
        meta.json                            # NEW
        build-tools.mdx                      # NEW — Maven + Gradle
        junit/
          meta.json                          # NEW
          adoption.mdx                       # NEW — stub
          guide.mdx                          # NEW — stub
      rust/
        index.mdx                            # NEW — ecosystem overview
        meta.json                            # NEW
        cargo-test/
          meta.json                          # NEW
          adoption.mdx                       # NEW — stub
          guide.mdx                          # NEW — stub
      php/
        index.mdx                            # NEW — ecosystem overview (no test runner)
        meta.json                            # NEW
      github-actions/
        index.mdx                            # NEW — overview
        meta.json                            # NEW
        adoption.mdx                         # NEW — stub
        guide.mdx                            # NEW — stub
      cli/
        index.mdx                            # NEW — CLI overview
        meta.json                            # NEW
        affected.mdx                         # NEW — stub
        inspect.mdx                          # NEW — stub
        config.mdx                           # NEW — stub

.github/
  actions/soll/
    action.yml                               # MODIFY — add deploy-site output
    src/
      scope.ts                               # MODIFY — add deploySite flag + path rule
      index.ts                               # MODIFY — setOutput for deploy-site
      __tests__/scope.test.ts                # MODIFY — add site scope tests
  workflows/
    ci.yml                                   # MODIFY — add deploy-preview + deploy-production jobs
```

---

## Task 1: Install Fumadocs and Configure Build Pipeline

**Files:**
- Modify: `sites/landing/package.json`
- Create: `sites/landing/source.config.ts`
- Modify: `sites/landing/next.config.ts`
- Create: `sites/landing/src/lib/source.ts`
- Modify: `sites/landing/tsconfig.json`

- [ ] **Step 1: Install Fumadocs dependencies**

Run from repo root:

```bash
cd sites/landing && pnpm add fumadocs-core fumadocs-ui fumadocs-mdx
```

- [ ] **Step 2: Create `source.config.ts`**

Create `sites/landing/source.config.ts`:

```ts
import { defineDocs, defineConfig } from "fumadocs-mdx/config";

export const docs = defineDocs({
  dir: "content/docs",
});

export default defineConfig();
```

- [ ] **Step 3: Update `next.config.ts`**

Replace `sites/landing/next.config.ts` with:

```ts
import { createMDX } from "fumadocs-mdx/next";
import type { NextConfig } from "next";

const nextConfig: NextConfig = {};

const withMDX = createMDX();

export default withMDX(nextConfig);
```

- [ ] **Step 4: Create `src/lib/source.ts`**

Create `sites/landing/src/lib/source.ts`:

```ts
import { docs, meta } from "@/.source";
import { createMDXSource } from "fumadocs-mdx";
import { loader } from "fumadocs-core/source";

/** Fumadocs source loader — generates page tree from MDX content in content/docs/. */
export const source = loader({
  baseUrl: "/docs",
  source: createMDXSource(docs, meta),
});
```

- [ ] **Step 5: Update `tsconfig.json`**

Add the `.source` path alias to `sites/landing/tsconfig.json`. The `compilerOptions.paths` should be:

```json
{
  "compilerOptions": {
    "paths": {
      "@/*": ["./src/*"],
      "@/.source": ["./.source"]
    }
  }
}
```

Also add `.source` to the `include` array:

```json
{
  "include": ["next-env.d.ts", "**/*.ts", "**/*.tsx", ".source/**/*.ts"]
}
```

- [ ] **Step 6: Add `.source` to `.gitignore`**

Fumadocs generates `.source/` at build time. Add to `sites/landing/.gitignore` (create if it doesn't exist):

```
.source
```

- [ ] **Step 7: Commit**

```bash
git add sites/landing/
git commit -m "feat(landing): install fumadocs and configure build pipeline"
```

---

## Task 2: Root Layout — Fumadocs Provider + Dark Mode

**Files:**
- Modify: `sites/landing/src/app/layout.tsx`

- [ ] **Step 1: Update root layout**

Replace `sites/landing/src/app/layout.tsx` with:

```tsx
import type { Metadata } from "next";
import { Inter, JetBrains_Mono } from "next/font/google";
import { RootProvider } from "fumadocs-ui/provider";
import "./globals.css";

const inter = Inter({
  subsets: ["latin"],
  variable: "--font-inter",
  display: "swap",
});

const jetbrainsMono = JetBrains_Mono({
  subsets: ["latin"],
  variable: "--font-jetbrains-mono",
  display: "swap",
});

export const metadata: Metadata = {
  title: "soll — static import graph analyzer",
  description: "Scope developer workflows to only the files affected by a change.",
};

export default function RootLayout({ children }: { children: React.ReactNode }) {
  return (
    <html lang="en" className={`${inter.variable} ${jetbrainsMono.variable}`} suppressHydrationWarning>
      <body>
        <RootProvider>{children}</RootProvider>
      </body>
    </html>
  );
}
```

Key changes from existing: wraps `{children}` with `<RootProvider>` (provides dark mode via next-themes) and adds `suppressHydrationWarning` to `<html>` (needed because next-themes injects a class attribute server-side).

- [ ] **Step 2: Commit**

```bash
git add sites/landing/src/app/layout.tsx
git commit -m "feat(landing): wrap root layout with Fumadocs RootProvider"
```

---

## Task 3: Docs Layout and Catch-All Route

**Files:**
- Create: `sites/landing/src/app/docs/layout.tsx`
- Create: `sites/landing/src/app/docs/[[...slug]]/page.tsx`
- Create: `sites/landing/content/docs/index.mdx` (minimal test content)

- [ ] **Step 1: Create docs layout**

Create `sites/landing/src/app/docs/layout.tsx`:

```tsx
import { DocsLayout } from "fumadocs-ui/layouts/docs";
import type { ReactNode } from "react";
import { source } from "@/lib/source";

export default function Layout({ children }: { children: ReactNode }) {
  return (
    <DocsLayout
      tree={source.pageTree}
      nav={{ title: "SOLL" }}
    >
      {children}
    </DocsLayout>
  );
}
```

- [ ] **Step 2: Create catch-all page**

Create `sites/landing/src/app/docs/[[...slug]]/page.tsx`:

```tsx
import { source } from "@/lib/source";
import { DocsPage, DocsBody } from "fumadocs-ui/page";
import { notFound } from "next/navigation";
import defaultMdxComponents from "fumadocs-ui/mdx";
import type { Metadata } from "next";

interface PageProps {
  params: Promise<{ slug?: string[] }>;
}

export default async function Page(props: PageProps) {
  const params = await props.params;
  const page = source.getPage(params.slug);
  if (!page) notFound();

  const MDX = page.data.body;

  return (
    <DocsPage toc={page.data.toc}>
      <DocsBody>
        <MDX components={{ ...defaultMdxComponents }} />
      </DocsBody>
    </DocsPage>
  );
}

export function generateStaticParams() {
  return source.generateParams();
}

export async function generateMetadata(props: PageProps): Promise<Metadata> {
  const params = await props.params;
  const page = source.getPage(params.slug);
  if (!page) notFound();

  return {
    title: page.data.title,
    description: page.data.description,
  };
}
```

- [ ] **Step 3: Create minimal test content**

Create `sites/landing/content/docs/index.mdx`:

```mdx
---
title: soll
description: Static import graph analyzer for scoped developer workflows
---

## What is soll?

Soll builds a file-level import graph and uses it to scope developer workflows — tests, lint, builds — to only the files affected by a change.
```

- [ ] **Step 4: Verify the docs route renders**

```bash
cd sites/landing && pnpm dev
```

Open `http://localhost:3000/docs` — should render the index page with sidebar.

If there are build errors, check:
- The `.source` directory is generated (run `pnpm dev` to trigger fumadocs-mdx codegen)
- The `@/.source` import resolves correctly in tsconfig

- [ ] **Step 5: Commit**

```bash
git add sites/landing/src/app/docs/ sites/landing/content/
git commit -m "feat(landing): add docs layout and catch-all MDX route"
```

---

## Task 4: Theming — Soll Design Tokens + Dark Mode

**Files:**
- Modify: `sites/landing/src/app/globals.css`
- Modify: `sites/landing/tailwind.config.ts`

- [ ] **Step 1: Update `globals.css`**

Replace `sites/landing/src/app/globals.css` with:

```css
@import "tailwindcss";
@import "fumadocs-ui/css/neutral.css";
@import "fumadocs-ui/css/preset.css";
@config "../../tailwind.config.ts";

/*
 * Soll theme — overrides Fumadocs CSS custom properties.
 * Colors use HSL components (space-separated, no hsl() wrapper)
 * to match Fumadocs/Tailwind convention.
 */

:root {
  /* Ocean Teal — light mode */
  --fd-background: 0 0% 100%;
  --fd-foreground: 0 0% 7%;
  --fd-muted: 0 0% 96%;
  --fd-muted-foreground: 0 0% 40%;
  --fd-popover: 0 0% 100%;
  --fd-popover-foreground: 0 0% 7%;
  --fd-card: 0 0% 100%;
  --fd-card-foreground: 0 0% 7%;
  --fd-border: 0 0% 90%;
  --fd-primary: 180 65% 29%;
  --fd-primary-foreground: 180 36% 93%;
  --fd-accent: 180 36% 93%;
  --fd-accent-foreground: 180 65% 29%;
  --fd-ring: 180 65% 29%;
  --fd-radius: 1px;
}

.dark {
  /* Ocean Teal — dark mode */
  --fd-background: 0 0% 4%;
  --fd-foreground: 0 0% 96%;
  --fd-muted: 0 0% 10%;
  --fd-muted-foreground: 0 0% 60%;
  --fd-popover: 0 0% 7%;
  --fd-popover-foreground: 0 0% 96%;
  --fd-card: 0 0% 7%;
  --fd-card-foreground: 0 0% 96%;
  --fd-border: 0 0% 20%;
  --fd-primary: 180 56% 40%;
  --fd-primary-foreground: 0 0% 4%;
  --fd-accent: 180 32% 8%;
  --fd-accent-foreground: 180 56% 40%;
  --fd-ring: 180 56% 40%;
}

@layer base {
  body {
    @apply font-body text-body antialiased;
  }

  h1 {
    @apply font-display text-h1 uppercase tracking-h1;
  }

  h2 {
    @apply font-display text-h2 uppercase tracking-h2;
  }

  h3 {
    @apply font-display text-h3 uppercase tracking-h3;
  }

  h4 {
    @apply font-display text-h4 tracking-h4;
  }

  a {
    @apply text-teal-primary hover:underline hover:underline-offset-2;
  }

  code {
    @apply font-mono text-code text-teal-primary bg-teal-surface px-1.5 py-0.5 rounded-sharp;
  }
}
```

Key changes from existing:
- Added fumadocs CSS imports (`neutral.css`, `preset.css`)
- Added `:root` and `.dark` blocks overriding `--fd-*` CSS custom properties with soll teal palette
- Set `--fd-radius: 1px` (sharp corners to match soll style)
- Removed explicit `text-neutral-950 bg-white` from body (now controlled by fumadocs CSS vars)

Note: The exact fumadocs CSS import paths (`fumadocs-ui/css/neutral.css`, `fumadocs-ui/css/preset.css`) should be verified against the installed version. If these don't exist, check `node_modules/fumadocs-ui/` for the actual CSS entry points — alternatives may be `fumadocs-ui/style.css`, `fumadocs-ui/css/ui.css`, or similar.

- [ ] **Step 2: Update `tailwind.config.ts`**

Replace `sites/landing/tailwind.config.ts` with:

```ts
import type { Config } from "tailwindcss";
import { createPreset } from "fumadocs-ui/tailwind-plugin";

const config: Config = {
  content: [
    "./src/**/*.{ts,tsx}",
    "./content/**/*.mdx",
    "../../node_modules/fumadocs-ui/dist/**/*.js",
  ],
  presets: [createPreset()],
  theme: {
    extend: {
      colors: {
        teal: {
          primary: "#1A7A7A",
          light: "#2DA0A0",
          dark: "#0E5555",
          surface: "#E5F3F3",
        },
        neutral: {
          50: "#F5F5F5",
          200: "#E5E5E5",
          400: "#999999",
          600: "#666666",
          800: "#333333",
          950: "#111111",
        },
        error: "#DC2626",
        success: "#16A34A",
        warning: "#CA8A04",
        info: "#2563EB",
      },
      fontFamily: {
        display: ["var(--font-inter)", "Inter", "sans-serif"],
        body: ["var(--font-inter)", "Inter", "sans-serif"],
        mono: ["var(--font-jetbrains-mono)", "JetBrains Mono", "Fira Code", "monospace"],
      },
      maxWidth: {
        narrow: "680px",
        default: "1080px",
        wide: "1280px",
      },
      letterSpacing: {
        display: "2.5px",
        h1: "2px",
        h2: "1.5px",
        h3: "1px",
        h4: "0.5px",
        button: "1px",
      },
      fontSize: {
        display: ["48px", { lineHeight: "1.1", fontWeight: "700" }],
        h1: ["36px", { lineHeight: "1.2", fontWeight: "700" }],
        h2: ["28px", { lineHeight: "1.3", fontWeight: "700" }],
        h3: ["22px", { lineHeight: "1.4", fontWeight: "700" }],
        h4: ["18px", { lineHeight: "1.4", fontWeight: "700" }],
        body: ["16px", { lineHeight: "1.6", fontWeight: "400" }],
        small: ["14px", { lineHeight: "1.5", fontWeight: "400" }],
        code: ["14px", { lineHeight: "1.6", fontWeight: "400" }],
      },
      borderRadius: {
        sharp: "1px",
      },
    },
  },
  plugins: [],
};

export default config;
```

Changes from existing:
- Added `fumadocs-ui/tailwind-plugin` preset import and `presets: [createPreset()]`
- Added `"./content/**/*.mdx"` and `"../../node_modules/fumadocs-ui/dist/**/*.js"` to content paths
- All existing theme extensions preserved

Note: If `fumadocs-ui/tailwind-plugin` doesn't export `createPreset`, check the installed version's docs. The import may be `fumadocs-ui/tailwind-plugin` with a different export name, or it may not be needed if the CSS imports handle everything.

- [ ] **Step 3: Verify theming**

```bash
cd sites/landing && pnpm dev
```

Open `http://localhost:3000/docs`:
- Light mode: white background, teal accent colors, teal links
- Toggle dark mode (Fumadocs provides a toggle in the navbar): dark background (#0A0A0A), lighter teal accents
- Sidebar, breadcrumbs, and TOC should all use teal-tinted styling

- [ ] **Step 4: Commit**

```bash
git add sites/landing/src/app/globals.css sites/landing/tailwind.config.ts
git commit -m "feat(landing): theme fumadocs with soll design tokens and dark mode"
```

---

## Task 5: Content Directory Structure and Stubs

**Files:**
- Create: all MDX stubs and meta.json files listed in the file structure above

This task creates every content file as a stub. Each stub has proper frontmatter and a brief description of what the page will contain. The Jest adoption guide (Task 6) is the only page with complete content.

- [ ] **Step 1: Create root meta.json and update index.mdx**

Create `sites/landing/content/docs/meta.json`:

```json
{
  "pages": [
    "index",
    "---",
    "typescript",
    "kotlin",
    "rust",
    "php",
    "github-actions",
    "---",
    "cli"
  ]
}
```

Update `sites/landing/content/docs/index.mdx` (replace the minimal version from Task 3):

```mdx
---
title: soll
description: Static import graph analyzer for scoped developer workflows
---

Soll builds a file-level import graph for your project and uses it to scope developer workflows — tests, lint, builds — to only the files affected by a change.

## Supported Ecosystems

- **[TypeScript / JavaScript](/docs/typescript)** — Jest, Vitest, Bun test runners with npm, pnpm, Yarn, and Bun package managers
- **[Kotlin / JVM](/docs/kotlin)** — JUnit 5 test filtering with Maven and Gradle build tools
- **[Rust](/docs/rust)** — Cargo workspace and test selection
- **[PHP](/docs/php)** — Composer workspace discovery and import graph analysis
- **[GitHub Actions](/docs/github-actions)** — Workflow dependency analysis for scoped CI

## How It Works

1. Soll parses your source files and builds a static import graph
2. When files change, soll computes the transitive affected set — every file that directly or indirectly depends on the changed files
3. Your test runner receives only the affected test files, skipping everything else

The result: faster CI, faster local feedback loops, and deterministic scoping decisions you can inspect and understand.

## Getting Started

Pick your ecosystem and follow the adoption guide to go from zero to scoped test runs.
```

- [ ] **Step 2: Create TypeScript ecosystem stubs**

Create `sites/landing/content/docs/typescript/meta.json`:

```json
{
  "title": "TypeScript / JavaScript",
  "pages": [
    "index",
    "package-managers",
    "---Jest---",
    "jest",
    "---Vitest---",
    "vitest",
    "---Bun---",
    "bun"
  ]
}
```

Create `sites/landing/content/docs/typescript/index.mdx`:

```mdx
---
title: TypeScript / JavaScript
description: Soll support for TypeScript and JavaScript projects
---

Soll provides full support for TypeScript and JavaScript projects. It parses ES module imports and exports, resolves module paths using TypeScript-compatible resolution (extensions, index files, package.json exports, tsconfig paths), and integrates with three test runners.

## Test Runners

- **[Jest](/docs/typescript/jest/adoption)** — via `@soll/jest` preset with custom sequencer and watch plugin
- **[Vitest](/docs/typescript/vitest/adoption)** — native config parsing, workspace support, alias resolution
- **[Bun](/docs/typescript/bun/adoption)** — via `@marginallyuseful/soll-bun` preload integration

## Package Managers

Soll auto-detects your package manager and uses it for workspace discovery and dependency change detection. See [Package Managers](/docs/typescript/package-managers) for details on what's supported.
```

Create `sites/landing/content/docs/typescript/package-managers.mdx`:

```mdx
---
title: Package Managers
description: How soll detects and uses npm, pnpm, Yarn, and Bun
---

Soll automatically detects your package manager. No configuration is needed — soll reads your lockfile and workspace config to understand your project's dependency structure.

## What soll uses package managers for

1. **Workspace discovery** — finds all packages in a monorepo and maps cross-package imports
2. **Lockfile diffing** — detects when a dependency version changes between commits and marks files that import that dependency as affected

## Supported Package Managers

### npm

- **Workspace discovery:** reads the `workspaces` field in root `package.json`
- **Lockfile:** parses `package-lock.json` (v1, v2, and v3 formats)

### pnpm

- **Workspace discovery:** reads `pnpm-workspace.yaml` with glob expansion
- **Lockfile:** parses `pnpm-lock.yaml` (v6 and v9 formats)

### Yarn Classic (v1)

- **Workspace discovery:** reads the `workspaces` field in root `package.json`
- **Lockfile:** parses `yarn.lock` v1 format

### Yarn Berry (v2+)

- **Workspace discovery:** reads the `workspaces` field in root `package.json`
- **Lockfile:** parses `yarn.lock` v2+ YAML format

### Bun

- **Workspace discovery:** reads the `workspaces` field in root `package.json`
- **Lockfile:** parses `bun.lock` (JSONC format)
```

Create `sites/landing/content/docs/typescript/jest/meta.json`:

```json
{
  "title": "Jest",
  "pages": ["adoption", "guide"]
}
```

Create `sites/landing/content/docs/typescript/jest/guide.mdx`:

```mdx
---
title: Jest User Guide
description: Daily usage, watch mode, CI integration, and troubleshooting for soll with Jest
---

*This guide is under construction.*
```

Create `sites/landing/content/docs/typescript/vitest/meta.json`:

```json
{
  "title": "Vitest",
  "pages": ["adoption", "guide"]
}
```

Create `sites/landing/content/docs/typescript/vitest/adoption.mdx`:

```mdx
---
title: Vitest Adoption Guide
description: Install and configure soll for Vitest test selection
---

*This guide is under construction.*
```

Create `sites/landing/content/docs/typescript/vitest/guide.mdx`:

```mdx
---
title: Vitest User Guide
description: Daily usage, workspace support, watch mode, and CI integration for soll with Vitest
---

*This guide is under construction.*
```

Create `sites/landing/content/docs/typescript/bun/meta.json`:

```json
{
  "title": "Bun",
  "pages": ["adoption", "guide"]
}
```

Create `sites/landing/content/docs/typescript/bun/adoption.mdx`:

```mdx
---
title: Bun Adoption Guide
description: Install and configure soll for Bun test selection
---

*This guide is under construction.*
```

Create `sites/landing/content/docs/typescript/bun/guide.mdx`:

```mdx
---
title: Bun User Guide
description: Daily usage, mock detection, watch mode, and CI integration for soll with Bun
---

*This guide is under construction.*
```

- [ ] **Step 3: Create Kotlin ecosystem stubs**

Create `sites/landing/content/docs/kotlin/meta.json`:

```json
{
  "title": "Kotlin / JVM",
  "pages": [
    "index",
    "build-tools",
    "---JUnit 5---",
    "junit"
  ]
}
```

Create `sites/landing/content/docs/kotlin/index.mdx`:

```mdx
---
title: Kotlin / JVM
description: Soll support for Kotlin and JVM projects
---

Soll provides full support for Kotlin projects on the JVM. It parses Kotlin import and package declarations, discovers workspace structure via Maven or Gradle, and integrates with JUnit 5 for test selection via JNI.

## Test Runner

- **[JUnit 5](/docs/kotlin/junit/adoption)** — `SollTestFilter` (PostDiscoveryFilter) filters tests via JNI bindings

## Build Tools

Soll auto-detects your build tool. See [Build Tools](/docs/kotlin/build-tools) for details on Maven and Gradle support.
```

Create `sites/landing/content/docs/kotlin/build-tools.mdx`:

```mdx
---
title: Build Tools
description: How soll detects and uses Maven and Gradle
---

Soll automatically detects your JVM build tool. No configuration is needed.

## Maven

- **Workspace discovery:** reads `pom.xml` module lists (pure XML parsing, no JVM required)
- Discovers multi-module projects and maps cross-module imports

## Gradle

- **Workspace discovery:** uses the Gradle Tooling API via JNI to discover project structure
- Resolves composite builds and multi-project configurations
```

Create `sites/landing/content/docs/kotlin/junit/meta.json`:

```json
{
  "title": "JUnit 5",
  "pages": ["adoption", "guide"]
}
```

Create `sites/landing/content/docs/kotlin/junit/adoption.mdx`:

```mdx
---
title: JUnit 5 Adoption Guide
description: Install and configure soll for JUnit 5 test selection
---

*This guide is under construction.*
```

Create `sites/landing/content/docs/kotlin/junit/guide.mdx`:

```mdx
---
title: JUnit 5 User Guide
description: Test filtering, Spring route detection, and CI integration for soll with JUnit 5
---

*This guide is under construction.*
```

- [ ] **Step 4: Create Rust ecosystem stubs**

Create `sites/landing/content/docs/rust/meta.json`:

```json
{
  "title": "Rust",
  "pages": [
    "index",
    "---Cargo Test---",
    "cargo-test"
  ]
}
```

Create `sites/landing/content/docs/rust/index.mdx`:

```mdx
---
title: Rust
description: Soll support for Rust projects
---

Soll provides support for Rust projects. It parses `use` declarations, `mod` items, and `extern crate` statements, discovers Cargo workspaces, and detects `#[cfg(test)]` modules and `#[test]` functions.

## Build Tool

Soll auto-detects Cargo workspaces by reading `Cargo.toml` files, including glob members, path dependencies, and non-standard source paths.

## Test Runner

- **[Cargo Test](/docs/rust/cargo-test/adoption)** — detects test modules and functions, scopes `cargo test` to affected crates
```

Create `sites/landing/content/docs/rust/cargo-test/meta.json`:

```json
{
  "title": "Cargo Test",
  "pages": ["adoption", "guide"]
}
```

Create `sites/landing/content/docs/rust/cargo-test/adoption.mdx`:

```mdx
---
title: Cargo Test Adoption Guide
description: Install and configure soll for Rust test selection
---

*This guide is under construction.*
```

Create `sites/landing/content/docs/rust/cargo-test/guide.mdx`:

```mdx
---
title: Cargo Test User Guide
description: Usage, cfg detection, and CI integration for soll with cargo test
---

*This guide is under construction.*
```

- [ ] **Step 5: Create PHP ecosystem stub**

Create `sites/landing/content/docs/php/meta.json`:

```json
{
  "title": "PHP",
  "pages": ["index"]
}
```

Create `sites/landing/content/docs/php/index.mdx`:

```mdx
---
title: PHP
description: Soll support for PHP projects
---

Soll provides import graph analysis for PHP projects. It parses namespace declarations and `use` statements (plain, function, const, grouped, and aliased forms) and discovers Composer workspaces.

## Build Tool

Soll auto-detects Composer by reading `composer.json` for package topology.

## Test Runner

Test runner integration for PHP is not yet available. Soll can still build the import graph and compute affected files — test runner integration is planned for a future release.
```

- [ ] **Step 6: Create GitHub Actions stubs**

Create `sites/landing/content/docs/github-actions/meta.json`:

```json
{
  "title": "GitHub Actions",
  "pages": ["index", "adoption", "guide"]
}
```

Create `sites/landing/content/docs/github-actions/index.mdx`:

```mdx
---
title: GitHub Actions
description: How soll analyzes workflow dependencies for scoped CI
---

Soll treats GitHub Actions workflows as a language. It parses YAML workflow files to understand `uses:` references (which jobs use which actions) and `needs:` dependencies (which jobs depend on each other). This lets soll scope CI rebuilds — when you change a single action, only the jobs that reference it need to run.

## How It Works

Soll creates virtual nodes in the import graph for each workflow job. These nodes carry `gha.job` annotations with the job key and its `needs` list. The scope-check action then traces these dependencies to determine which artifact groups need rebuilding.
```

Create `sites/landing/content/docs/github-actions/adoption.mdx`:

```mdx
---
title: GitHub Actions Adoption Guide
description: Enable soll-powered CI scoping for GitHub Actions workflows
---

*This guide is under construction.*
```

Create `sites/landing/content/docs/github-actions/guide.mdx`:

```mdx
---
title: GitHub Actions User Guide
description: Understanding uses/needs edges and scoped CI rebuilds
---

*This guide is under construction.*
```

- [ ] **Step 7: Create CLI reference stubs**

Create `sites/landing/content/docs/cli/meta.json`:

```json
{
  "title": "CLI Reference",
  "pages": ["index", "affected", "inspect", "config"]
}
```

Create `sites/landing/content/docs/cli/index.mdx`:

```mdx
---
title: CLI Reference
description: Install and use the soll command-line tool
---

The `soll` CLI is the primary interface for using soll outside of test runner integrations. It outputs structured JSON for consumption by CI scripts, editor integrations, and AI agents.

## Install

### Homebrew

```bash
brew tap marginallyuseful/tap
brew install soll
```

### Direct Download

Download prebuilt binaries from [GitHub Releases](https://github.com/marginallyuseful/soll/releases) for macOS (arm64, x64) and Linux (x64, arm64).

## Commands

- **[`soll affected`](/docs/cli/affected)** — compute the set of files affected by a change
- **[`soll inspect`](/docs/cli/inspect)** — inspect a single file's imports and dependents
- **[`soll config`](/docs/cli/config)** — show active configuration
- **`soll diagnose`** — auto-detect required provisions and show diagnostics
```

Create `sites/landing/content/docs/cli/affected.mdx`:

```mdx
---
title: soll affected
description: Compute the set of files affected by a change
---

*This reference is under construction.*
```

Create `sites/landing/content/docs/cli/inspect.mdx`:

```mdx
---
title: soll inspect
description: Inspect a single file's imports and dependents
---

*This reference is under construction.*
```

Create `sites/landing/content/docs/cli/config.mdx`:

```mdx
---
title: soll config
description: Configuration reference for soll.toml
---

*This reference is under construction.*
```

- [ ] **Step 8: Verify sidebar renders correctly**

```bash
cd sites/landing && pnpm dev
```

Open `http://localhost:3000/docs` and verify:
- Sidebar shows all ecosystem sections (TypeScript, Kotlin, Rust, PHP, GitHub Actions, CLI)
- Each section expands to show nested pages
- Navigation links work between pages
- Breadcrumbs show the correct hierarchy

- [ ] **Step 9: Commit**

```bash
git add sites/landing/content/
git commit -m "feat(landing): add docs content stubs for all ecosystems and CLI"
```

---

## Task 6: Jest Adoption Guide

**Files:**
- Create: `sites/landing/content/docs/typescript/jest/adoption.mdx`

- [ ] **Step 1: Write the complete Jest adoption guide**

Create `sites/landing/content/docs/typescript/jest/adoption.mdx`:

```mdx
---
title: Jest Adoption Guide
description: Install and configure soll for Jest test selection in under 5 minutes
---

import { Tab, Tabs } from 'fumadocs-ui/components/tabs';

## Prerequisites

- Node.js 18 or later
- Jest 27 or later
- A git repository (soll uses git to detect changed files)

## Install

<Tabs items={['npm', 'pnpm', 'yarn', 'bun']}>
  <Tab value="npm">
```bash
npm install --save-dev @soll/jest
```
  </Tab>
  <Tab value="pnpm">
```bash
pnpm add -D @soll/jest
```
  </Tab>
  <Tab value="yarn">
```bash
yarn add -D @soll/jest
```
  </Tab>
  <Tab value="bun">
```bash
bun add -D @soll/jest
```
  </Tab>
</Tabs>

## Configure

Add the soll preset to your Jest configuration. The preset wires in a custom test sequencer and a watch mode plugin — no other configuration is needed.

<Tabs items={['jest.config.ts', 'jest.config.json', 'package.json']}>
  <Tab value="jest.config.ts">
```ts title="jest.config.ts"
export default {
  preset: "@soll/jest",
  // ... your existing configuration
};
```
  </Tab>
  <Tab value="jest.config.json">
```json title="jest.config.json"
{
  "preset": "@soll/jest"
}
```
  </Tab>
  <Tab value="package.json">
```json title="package.json"
{
  "jest": {
    "preset": "@soll/jest"
  }
}
```
  </Tab>
</Tabs>

If you already have a `testSequencer` or `watchPlugins` configured, the preset values will be overridden by your config. In that case, add the soll components explicitly:

```ts title="jest.config.ts"
export default {
  testSequencer: "@soll/jest/sequencer",
  watchPlugins: [
    "@soll/jest/watch-plugin",
    // ... your other watch plugins
  ],
};
```

## Verify

**First run** — soll builds the full import graph and runs all tests:

```bash
npx jest
```

All tests should run as usual. Soll builds the graph in the background on this first invocation.

**Second run** — modify a source file and run again:

```bash
# Touch a source file to create a change
git diff --name-only HEAD  # note which files changed

npx jest
```

Soll detects the changed files, computes the transitive affected set, and tells Jest to run only the test files that depend on your changes. You should see fewer tests run than the first time.

**Run all tests** — to bypass soll filtering:

```bash
npx jest --all            # disables sequencer filtering
npx jest --watchAll       # disables watch plugin filtering
```

## What's happening

When you run Jest with the soll preset:

1. **The sequencer** builds an import graph from your source files (discovered via git), diffs against your branch's merge base to find changed files, computes the transitive closure of affected files, and filters Jest's test list to only the affected tests.

2. **The watch plugin** re-runs this analysis on each file change, so watch mode always runs the minimal set of affected tests.

Soll uses a native Rust binary (via Node.js bindings) for graph construction and affected-set computation, so this analysis adds minimal overhead to your test runs.

## Next steps

Read the [Jest User Guide](/docs/typescript/jest/guide) for details on watch mode behavior, CI integration patterns, and troubleshooting.
```

- [ ] **Step 2: Verify the guide renders correctly**

```bash
cd sites/landing && pnpm dev
```

Open `http://localhost:3000/docs/typescript/jest/adoption` and verify:
- Page renders with all sections
- Package manager tabs switch between npm/pnpm/yarn/bun install commands
- Config tabs switch between jest.config.ts/json/package.json
- Code blocks have syntax highlighting
- Links to other pages work

- [ ] **Step 3: Commit**

```bash
git add sites/landing/content/docs/typescript/jest/adoption.mdx
git commit -m "docs: write complete Jest adoption guide"
```

---

## Task 7: Scope Action — Add `deploy-site` Output

**Files:**
- Modify: `.github/actions/soll/src/__tests__/scope.test.ts`
- Modify: `.github/actions/soll/src/scope.ts`
- Modify: `.github/actions/soll/src/index.ts`
- Modify: `.github/actions/soll/action.yml`

- [ ] **Step 1: Write failing tests for site scope detection**

Add these tests to the end of the `describe("determineScope", ...)` block in `.github/actions/soll/src/__tests__/scope.test.ts`:

```ts
  it("marks site deploy when sites/landing/ is affected", () => {
    const result = scope(
      [file("sites/landing/content/docs/index.mdx")],
      [file("sites/landing/content/docs/index.mdx")],
    );
    expect(result.deploySite).toBe(true);
    expect(result.buildCli).toBe(false);
    expect(result.buildNapi).toBe(false);
  });

  it("marks site deploy when sites/landing/src changes", () => {
    const result = scope(
      [file("sites/landing/src/app/page.tsx")],
      [file("sites/landing/src/app/page.tsx")],
    );
    expect(result.deploySite).toBe(true);
  });

  it("does not mark site deploy when only Rust crates change", () => {
    const result = scope(
      [file("crates/core/src/lib.rs"), file("crates/cli/src/main.rs")],
      [file("crates/core/src/lib.rs")],
    );
    expect(result.deploySite).toBe(false);
  });

  it("does not mark site deploy on Cargo.lock change", () => {
    const result = scope([], [file("Cargo.lock")]);
    expect(result.deploySite).toBe(false);
  });
```

Also update the existing `"rebuilds everything when Cargo.lock changes"` test to include the new field:

```ts
  it("rebuilds everything when Cargo.lock changes", () => {
    const result = scope([], [file("Cargo.lock")]);
    expect(result).toEqual({
      buildCli: true,
      buildNapi: true,
      updateHomebrew: true,
      publishNpm: true,
      deploySite: false,
    });
  });
```

And update the `"returns all false when only docs change"` test:

```ts
  it("returns all false when only docs change", () => {
    const result = scope([], [file("docs/README.md")]);
    expect(result).toEqual({
      buildCli: false,
      buildNapi: false,
      updateHomebrew: false,
      publishNpm: false,
      deploySite: false,
    });
  });
```

- [ ] **Step 2: Run tests to verify they fail**

```bash
cd .github/actions && pnpm test -- --testPathPattern scope
```

Expected: FAIL — `deploySite` property does not exist on `ScopeOutputs`.

- [ ] **Step 3: Update `scope.ts`**

In `.github/actions/soll/src/scope.ts`:

Add `deploySite: boolean` to the `ScopeOutputs` interface:

```ts
export interface ScopeOutputs {
  buildCli: boolean;
  buildNapi: boolean;
  updateHomebrew: boolean;
  publishNpm: boolean;
  deploySite: boolean;
}
```

Add a path rule to `PATH_JOB_RULES`:

```ts
const PATH_JOB_RULES: ReadonlyArray<[prefix: string, job: string]> = [
  ["crates/cli/", "build-cli"],
  ["crates/napi/", "build-napi"],
  ["packages/", "check-packages"],
  ["sites/landing/", "deploy-site"],
];
```

Update the early return in `determineScope` for Cargo.lock (site is not affected by Cargo.lock changes):

```ts
if (changedFiles.some((f) => f.path === "Cargo.lock")) {
  return { buildCli: true, buildNapi: true, updateHomebrew: true, publishNpm: true, deploySite: false };
}
```

Add `deploySite` to the return object at the end of `determineScope`:

```ts
return {
  buildCli,
  buildNapi,
  updateHomebrew: buildCli || allJobs.has("publish-homebrew") || allJobs.has("update-homebrew"),
  publishNpm: buildNapi || allJobs.has("publish-npm") || allJobs.has("check-packages"),
  deploySite: allJobs.has("deploy-site"),
};
```

- [ ] **Step 4: Run tests to verify they pass**

```bash
cd .github/actions && pnpm test -- --testPathPattern scope
```

Expected: PASS — all existing and new tests green.

- [ ] **Step 5: Update `action.yml`**

Add the new output to `.github/actions/soll/action.yml`:

```yaml
outputs:
  build-cli:
    description: "Whether CLI binaries need rebuilding"
  build-napi:
    description: "Whether NAPI .node files need rebuilding"
  update-homebrew:
    description: "Whether Homebrew formula needs updating"
  publish-npm:
    description: "Whether npm packages need publishing"
  deploy-site:
    description: "Whether the documentation site needs deploying"
```

- [ ] **Step 6: Update `index.ts`**

In `.github/actions/soll/src/index.ts`, add the new output in both the force-all block and the normal scope block.

In the force-all block (around line 108):

```ts
if (forceAll) {
  core.info("force-all enabled — building everything");
  core.setOutput("build-cli", true);
  core.setOutput("build-napi", true);
  core.setOutput("update-homebrew", true);
  core.setOutput("publish-npm", true);
  core.setOutput("deploy-site", true);
  return;
}
```

In the fallback block (around line 120):

```ts
if (result === null) {
  core.info("Falling back to building everything");
  core.setOutput("build-cli", true);
  core.setOutput("build-napi", true);
  core.setOutput("update-homebrew", true);
  core.setOutput("publish-npm", true);
  core.setOutput("deploy-site", true);
  return;
}
```

In the normal scope block (around line 134):

```ts
core.setOutput("build-cli", scope.buildCli);
core.setOutput("build-napi", scope.buildNapi);
core.setOutput("update-homebrew", scope.updateHomebrew);
core.setOutput("publish-npm", scope.publishNpm);
core.setOutput("deploy-site", scope.deploySite);

core.info(
  `Scope: cli=${scope.buildCli} napi=${scope.buildNapi} homebrew=${scope.updateHomebrew} npm=${scope.publishNpm} site=${scope.deploySite}`,
);
```

- [ ] **Step 7: Rebuild the action dist**

The action's `dist/index.js` must be rebuilt after source changes. Check the build script:

```bash
cd .github/actions && cat package.json | grep -A5 '"scripts"'
```

Run the build (likely `pnpm build` or `pnpm run build`):

```bash
cd .github/actions && pnpm build
```

- [ ] **Step 8: Run tests one final time**

```bash
cd .github/actions && pnpm test
```

Expected: all tests pass.

- [ ] **Step 9: Commit**

```bash
git add .github/actions/soll/
git commit -m "feat(ci): add deploy-site scope output for documentation site"
```

---

## Task 8: CI Deploy Jobs

**Files:**
- Modify: `.github/workflows/ci.yml`

- [ ] **Step 1: Add `deploy-site` to scope job outputs**

In `.github/workflows/ci.yml`, add the new output to the `scope` job's `outputs` block:

```yaml
  scope:
    runs-on: blacksmith-4vcpu-ubuntu-2404
    outputs:
      build-cli: ${{ steps.scope.outputs.build-cli }}
      build-napi: ${{ steps.scope.outputs.build-napi }}
      update-homebrew: ${{ steps.scope.outputs.update-homebrew }}
      publish-npm: ${{ steps.scope.outputs.publish-npm }}
      deploy-site: ${{ steps.scope.outputs.deploy-site }}
```

- [ ] **Step 2: Add deploy-preview job**

Add this job after the `publish-homebrew` job in `ci.yml`:

```yaml
  # ─── Deploy site ───────────────────────────────────────────────────
  deploy-site-preview:
    needs: scope
    if: github.event_name == 'pull_request' && needs.scope.outputs.deploy-site == 'true'
    runs-on: blacksmith-4vcpu-ubuntu-2404
    permissions:
      contents: read
      checks: write
    steps:
      - uses: actions/checkout@v6

      - run: mkdir -p ~/.local/bin

      - uses: useblacksmith/stickydisk@v1
        with:
          key: mise-deploy-site
          path: ~/.local/share/mise

      - uses: ./.github/actions/mise
        with:
          install_args: "node pnpm"

      - run: pnpm install --frozen-lockfile

      - name: Install Vercel CLI
        run: pnpm add -g vercel

      - name: Pull Vercel project
        run: vercel pull --yes --token=${{ secrets.VERCEL_TOKEN }}
        env:
          VERCEL_ORG_ID: ${{ secrets.VERCEL_ORG_ID }}
          VERCEL_PROJECT_ID: ${{ secrets.VERCEL_PROJECT_ID }}
        working-directory: sites/landing

      - name: Build preview
        run: vercel build --token=${{ secrets.VERCEL_TOKEN }}
        env:
          VERCEL_ORG_ID: ${{ secrets.VERCEL_ORG_ID }}
          VERCEL_PROJECT_ID: ${{ secrets.VERCEL_PROJECT_ID }}
        working-directory: sites/landing

      - name: Deploy preview
        id: deploy
        run: |
          URL=$(vercel deploy --prebuilt --token=${{ secrets.VERCEL_TOKEN }})
          echo "url=$URL" >> "$GITHUB_OUTPUT"
        env:
          VERCEL_ORG_ID: ${{ secrets.VERCEL_ORG_ID }}
          VERCEL_PROJECT_ID: ${{ secrets.VERCEL_PROJECT_ID }}
        working-directory: sites/landing

      - uses: actions/create-github-app-token@v3
        id: app-token
        with:
          client-id: ${{ secrets.SOLL_CI_APP_ID }}
          private-key: ${{ secrets.SOLL_CI_APP_KEY }}

      - name: Create check run
        env:
          GH_TOKEN: ${{ steps.app-token.outputs.token }}
        run: |
          gh api repos/${{ github.repository }}/check-runs \
            --method POST \
            --field name="Soll Preview — Site" \
            --field head_sha="${{ github.event.pull_request.head.sha }}" \
            --field status="completed" \
            --field conclusion="success" \
            --field "details_url=${{ steps.deploy.outputs.url }}" \
            --field "output[title]=Preview deployment" \
            --field "output[summary]=Site preview deployed to ${{ steps.deploy.outputs.url }}"
```

- [ ] **Step 3: Add deploy-production job**

Add this job after `deploy-site-preview`:

```yaml
  deploy-site-production:
    needs: scope
    if: github.ref == 'refs/heads/main' && needs.scope.outputs.deploy-site == 'true'
    runs-on: blacksmith-4vcpu-ubuntu-2404
    permissions:
      contents: read
    steps:
      - uses: actions/checkout@v6

      - run: mkdir -p ~/.local/bin

      - uses: useblacksmith/stickydisk@v1
        with:
          key: mise-deploy-site
          path: ~/.local/share/mise

      - uses: ./.github/actions/mise
        with:
          install_args: "node pnpm"

      - run: pnpm install --frozen-lockfile

      - name: Install Vercel CLI
        run: pnpm add -g vercel

      - name: Pull Vercel project
        run: vercel pull --yes --environment=production --token=${{ secrets.VERCEL_TOKEN }}
        env:
          VERCEL_ORG_ID: ${{ secrets.VERCEL_ORG_ID }}
          VERCEL_PROJECT_ID: ${{ secrets.VERCEL_PROJECT_ID }}
        working-directory: sites/landing

      - name: Build production
        run: vercel build --prod --token=${{ secrets.VERCEL_TOKEN }}
        env:
          VERCEL_ORG_ID: ${{ secrets.VERCEL_ORG_ID }}
          VERCEL_PROJECT_ID: ${{ secrets.VERCEL_PROJECT_ID }}
        working-directory: sites/landing

      - name: Deploy production
        run: vercel deploy --prebuilt --prod --token=${{ secrets.VERCEL_TOKEN }}
        env:
          VERCEL_ORG_ID: ${{ secrets.VERCEL_ORG_ID }}
          VERCEL_PROJECT_ID: ${{ secrets.VERCEL_PROJECT_ID }}
        working-directory: sites/landing
```

- [ ] **Step 4: Validate YAML syntax**

```bash
python3 -c "import yaml; yaml.safe_load(open('.github/workflows/ci.yml'))" && echo "YAML valid"
```

- [ ] **Step 5: Commit**

```bash
git add .github/workflows/ci.yml
git commit -m "feat(ci): add scope-gated Vercel deploy jobs for documentation site"
```

---

## Post-Plan Notes

### Vercel Project Setup (manual, one-time)

Before the CI deploy jobs work, these manual steps are needed:

1. Create a Vercel project at vercel.com — import the `marginallyuseful/soll` repo, set root directory to `sites/landing/`
2. **Disable automatic Git deploys** in the Vercel project settings (Git → Connected Git Repository → toggle off)
3. Add custom domain `soll.tools` in the Vercel project settings
4. Add these secrets to the GitHub repo (`Settings → Secrets`):
   - `VERCEL_TOKEN` — Vercel personal access token
   - `VERCEL_ORG_ID` — from `.vercel/project.json` after `vercel link`
   - `VERCEL_PROJECT_ID` — from `.vercel/project.json` after `vercel link`

### Fumadocs API Verification

The plan uses Fumadocs APIs based on the latest documented patterns. If the installed version has different import paths or APIs, check `node_modules/fumadocs-*/` for the actual exports. Common variations:
- CSS imports: `fumadocs-ui/css/neutral.css` vs `fumadocs-ui/style.css` vs `fumadocs-ui/css/ui.css`
- Tailwind plugin: `fumadocs-ui/tailwind-plugin` export name may differ
- Source loader: `createMDXSource` import location may vary
- CSS custom property names: `--fd-*` prefix may use different names — inspect the actual CSS files
- Meta.json separator syntax: `"---Label---"` for labeled separators may differ — check fumadocs docs for the installed version's `meta.json` format. Plain `"---"` separators are safer.
