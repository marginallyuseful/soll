# Documentation Pipeline — Design Spec

## Overview

Add a documentation site to the existing `sites/landing/` Next.js app using Fumadocs. MDX content lives in `content/docs/`, served at `soll.tools/docs`. Deployed to Vercel with CI-gated builds via the existing scope job. Light and dark mode. The first complete guide is the Jest adoption guide; all other pages ship as stubs.

## Technology

- **Fumadocs** (`fumadocs-core`, `fumadocs-ui`, `fumadocs-mdx`) — MDX-powered docs framework for Next.js App Router
- **Vercel** — hosting, custom domain `soll.tools`, preview deploys per PR
- **Vercel CLI** — deployments triggered from GitHub Actions, not Vercel's Git integration
- **Existing stack** — Next.js 15, Tailwind CSS 4, Shiki with custom teal theme

## Content Architecture

```
sites/landing/content/docs/
  index.mdx                              # What is soll, quick overview

  typescript/
    index.mdx                            # TypeScript/JS ecosystem overview
    package-managers.mdx                 # npm, pnpm, Yarn classic/berry, Bun — auto-detected, zero-config
    jest/
      adoption.mdx                       # Install @soll/jest, configure, verify
      guide.mdx                          # Daily usage, watch mode, CI setup, troubleshooting
    vitest/
      adoption.mdx                       # Install, configure vitest.config, verify
      guide.mdx                          # Workspace support, aliases, in-source testing, watch mode, CI
    bun/
      adoption.mdx                       # Install @marginallyuseful/soll-bun, preload setup, verify
      guide.mdx                          # Usage, mock detection, watch mode, CI

  kotlin/
    index.mdx                            # Kotlin/JVM ecosystem overview
    build-tools.mdx                      # Maven + Gradle — auto-detected, zero-config
    junit/
      adoption.mdx                       # JNI setup, SollTestFilter, verify
      guide.mdx                          # Test filtering, Spring route detection, watch mode, CI

  rust/
    index.mdx                            # Rust ecosystem overview (Cargo detected automatically)
    cargo-test/
      adoption.mdx                       # Setup, verify
      guide.mdx                          # Usage, cfg detection, watch mode, CI

  php/
    index.mdx                            # PHP ecosystem overview (Composer detected automatically)

  github-actions/
    index.mdx                            # What soll understands about workflow YAML
    adoption.mdx                         # Enable, configure, verify
    guide.mdx                            # uses:/needs: edges, scoped CI rebuilds

  cli/
    index.mdx                            # CLI reference — install, commands, JSON output
    affected.mdx                         # soll affected deep dive
    inspect.mdx                          # soll inspect deep dive
    config.mdx                           # soll.toml configuration reference
```

Sidebar ordering is controlled by `meta.json` files in each directory.

### Adoption Guide Template

Every adoption guide follows this structure:

1. **Prerequisites** — what you need before starting
2. **Install** — with package manager tabs (npm / pnpm / yarn / bun) where applicable
3. **Configure** — minimal config to enable soll
4. **Verify** — run once, modify a file, run again, observe scoped selection
5. **What's happening** — one paragraph explaining the mechanism (graph build, affected set, test filtering)
6. **Next steps** — link to the user guide

### User Guide Template

Every user guide follows this structure:

1. **Understanding soll's output** — what the numbers mean, how to read the affected set
2. **Watch mode** — how to activate for this runner, incremental graph behavior on file change
3. **CI integration** — runner-specific CI patterns
4. **Configuration options** — what's tunable for this integration
5. **Troubleshooting** — common issues and solutions

### Package Manager / Build Tool Pages

Each ecosystem has a page documenting which package managers or build tools soll auto-detects:

- **TypeScript/JS** (`package-managers.mdx`): npm workspaces, pnpm workspaces, Yarn classic, Yarn Berry, Bun — lockfile parsing (dependency change detection) and workspace discovery
- **Kotlin/JVM** (`build-tools.mdx`): Maven (pom.xml module discovery), Gradle (Tooling API workspace discovery)
- **Rust**: Cargo workspace discovery noted in the ecosystem index page
- **PHP**: Composer discovery noted in the ecosystem index page

These pages explain what soll detects and why it matters, even though users don't configure anything.

## Fumadocs Integration

### Setup

- Add `fumadocs-core`, `fumadocs-ui`, `fumadocs-mdx` to `sites/landing/`
- `source.config.ts` at the site root (`sites/landing/`) defines the content source pointing at `sites/landing/content/docs/`
- `src/app/docs/[[...slug]]/page.tsx` — catch-all route rendering MDX
- `src/app/docs/layout.tsx` — sidebar + docs layout wrapper

### Navigation

- Sidebar auto-generated from file tree + frontmatter `title`/`description`
- `meta.json` files in each directory control ordering and section labels
- Breadcrumbs, previous/next links, and table of contents built in

### Search

- Fumadocs built-in search (flexsearch, client-side)
- Indexes MDX content at build time
- No external search service needed

### MDX Components

- Override code blocks to use the existing Shiki teal theme from `src/lib/shiki-theme.ts`
- Override inline code to use the existing `<InlineCode>` component
- Package manager tabs via Fumadocs' built-in `<Tabs>` component

## Theming

### Light + Dark Mode

Fumadocs includes a theme toggle and `prefers-color-scheme` detection. We provide CSS custom property overrides for both modes.

| Token | Light | Dark |
|-------|-------|------|
| `teal-primary` | `#1A7A7A` | `#2DA0A0` |
| `teal-light` | `#2DA0A0` | `#4DC9C9` |
| `teal-dark` | `#0E5555` | `#1A7A7A` |
| `teal-surface` | `#E5F3F3` | `#0E1B1B` |
| `neutral-950` (primary text) | `#111111` | `#F5F5F5` |
| `neutral-800` (secondary text) | `#333333` | `#CCCCCC` |
| `neutral-600` (tertiary text) | `#666666` | `#999999` |
| `neutral-200` (borders) | `#E5E5E5` | `#333333` |
| `neutral-50` (subtle bg) | `#F5F5F5` | `#1A1A1A` |
| Page background | `#FFFFFF` | `#0A0A0A` |

Code blocks: the Shiki teal theme is already dark. Light mode inline code uses teal surface background with teal primary text.

### Tailwind Integration

Override Fumadocs' default CSS variables in `globals.css` using the soll design tokens. Font stacks (DIN/Inter for body, JetBrains Mono for code), spacing scale, and border-radius (1px, sharp) carry over from the existing Tailwind config.

## Deployment Pipeline

### Vercel Project

- Create Vercel project for `soll.tools`
- Root directory: `sites/landing/`
- Framework preset: Next.js
- **Disable automatic Git deploys** — all deployments triggered by GitHub Actions
- Custom domain: `soll.tools`
- Secrets: `VERCEL_TOKEN`, `VERCEL_ORG_ID`, `VERCEL_PROJECT_ID` stored as repo secrets

### CI Integration

The existing `scope-check` job in `ci.yml` gates site builds.

**Scope job changes:**
- Add `sites/landing/` (which includes `sites/landing/content/`) to the artifact group mapping
- New output flag: `site_changed` (true/false)
- Site is affected when any file in `sites/landing/` or `content/` is in the affected set, or when shared infra changes (workflow file, etc.)

**PR context:**
```
PR opened/updated
  │
  ├─ scope-check (existing)
  │    outputs: site_changed = true/false
  │
  └─ deploy-preview (needs: scope-check, if site_changed)
       runs: vercel pull && vercel build --preview && vercel deploy --prebuilt
       creates: Check Run "Soll Preview — Site" via Soll CI app
         status: success
         details_url: preview deployment URL
```

**Main branch:**
```
push to main
  │
  ├─ scope-check (existing)
  │    outputs: site_changed = true/false
  │
  └─ deploy-production (needs: scope-check, if site_changed)
       runs: vercel pull --environment=production && vercel build --prod && vercel deploy --prebuilt --prod
```

The preview URL surfaces as a Check Run detail link via the existing Soll CI GitHub App (consistent with how npm preview checks work).

## Scope

### In scope

- Fumadocs integration into `sites/landing/`
- Content directory structure with all ecosystem/runner pages as stubs
- Vercel project setup with CI-gated deploys via scope job
- Fumadocs theming to match soll design tokens — light + dark mode
- First complete adoption guide: Jest
- Basic guide structure/stubs for all other pages

### Out of scope

- Writing all adoption + user guides beyond Jest (follow-up work, one per runner)
- Landing page content (separate effort)
- Search customization beyond Fumadocs defaults
- Custom Fumadocs MDX components beyond code blocks and inline code
