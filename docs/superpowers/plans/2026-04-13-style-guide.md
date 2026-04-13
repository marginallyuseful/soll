# Style Guide & Component Library Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the foundation of soll's style guide — design tokens, core UI components, and engineering drawing primitives — as a Next.js site with Storybook-like preview.

**Architecture:** New Next.js (App Router) site at `sites/landing/` in the monorepo. Tailwind CSS with custom theme for design tokens. Radix UI primitives for accessible interactive components. SVG-based drawing primitive library with shared animation hook. Vitest + React Testing Library for component tests.

**Tech Stack:** Next.js 15, Tailwind CSS 4, Radix UI, Shiki, Vitest, React Testing Library

**Spec:** `docs/superpowers/specs/2026-04-13-style-guide-design.md`

---

## File Structure

```
sites/
  landing/
    package.json
    tsconfig.json
    next.config.ts
    tailwind.config.ts
    postcss.config.mjs
    vitest.config.ts
    src/
      app/
        layout.tsx                    # Root layout, font loading
        page.tsx                      # Minimal landing page
        globals.css                   # Tailwind directives, CSS custom properties
        preview/
          page.tsx                    # Component showcase page
      components/
        ui/
          heading.tsx                 # H1–H4 with textmarker accent
          heading.test.tsx
          button.tsx                  # 3 variants × 3 sizes
          button.test.tsx
          text-input.tsx              # Text input with focus indicator
          text-input.test.tsx
          select.tsx                  # Custom styled select
          select.test.tsx
          checkbox.tsx                # Teal checkbox
          checkbox.test.tsx
          code-block.tsx              # Shiki-powered code block
          code-block.test.tsx
          inline-code.tsx             # Inline code styling
          footer.tsx                  # Dark footer with dimension-line separator
          footer.test.tsx
        drawing/
          use-draw-animation.ts       # Shared IntersectionObserver + stroke animation hook
          use-draw-animation.test.ts
          dimension-line.tsx          # Measurement annotation with arrows
          dimension-line.test.tsx
          cross-hatch.tsx             # Diagonal hatching fill
          cross-hatch.test.tsx
          hidden-edge.tsx             # Dashed line
          hidden-edge.test.tsx
          annotation.tsx              # Leader line callout
          annotation.test.tsx
          center-mark.tsx             # Crosshair with circle
          center-mark.test.tsx
          section-cut.tsx             # Querschnitt section divider
          section-cut.test.tsx
          blueprint-grid.tsx          # Grid paper background composition
          blueprint-grid.test.tsx
      lib/
        shiki-theme.ts               # Custom monochromatic teal Shiki theme
```

---

## Task 1: Project Scaffold

**Files:**
- Modify: `pnpm-workspace.yaml`
- Create: `sites/landing/package.json`
- Create: `sites/landing/tsconfig.json`
- Create: `sites/landing/next.config.ts`
- Create: `sites/landing/postcss.config.mjs`
- Create: `sites/landing/vitest.config.ts`
- Create: `sites/landing/src/app/layout.tsx`
- Create: `sites/landing/src/app/page.tsx`
- Create: `sites/landing/src/app/globals.css`

- [ ] **Step 1: Add `sites/*` to pnpm workspace**

In `pnpm-workspace.yaml`, add the `sites/*` glob:

```yaml
packages:
  - "packages/*"
  - "crates/napi"
  - ".github/actions"
  - "sites/*"
```

- [ ] **Step 2: Create `sites/landing/package.json`**

```json
{
  "name": "@marginallyuseful/soll-landing",
  "version": "0.0.1",
  "private": true,
  "scripts": {
    "dev": "next dev",
    "build": "next build",
    "start": "next start",
    "test": "vitest run",
    "test:watch": "vitest",
    "typecheck": "tsc --noEmit"
  },
  "dependencies": {
    "next": "^15.0.0",
    "react": "^19.0.0",
    "react-dom": "^19.0.0",
    "@radix-ui/react-checkbox": "^1.1.0",
    "@radix-ui/react-select": "^2.1.0",
    "shiki": "^1.0.0"
  },
  "devDependencies": {
    "@testing-library/react": "^16.0.0",
    "@testing-library/jest-dom": "^6.0.0",
    "@types/react": "^19.0.0",
    "@types/react-dom": "^19.0.0",
    "@vitejs/plugin-react": "^4.0.0",
    "autoprefixer": "^10.0.0",
    "jsdom": "^25.0.0",
    "postcss": "^8.0.0",
    "tailwindcss": "^4.0.0",
    "@tailwindcss/postcss": "^4.0.0",
    "typescript": "^5.0.0",
    "vitest": "^2.0.0"
  }
}
```

- [ ] **Step 3: Create `sites/landing/tsconfig.json`**

```json
{
  "compilerOptions": {
    "target": "ES2017",
    "lib": ["dom", "dom.iterable", "esnext"],
    "allowJs": true,
    "skipLibCheck": true,
    "strict": true,
    "noEmit": true,
    "esModuleInterop": true,
    "module": "esnext",
    "moduleResolution": "bundler",
    "resolveJsonModule": true,
    "isolatedModules": true,
    "jsx": "preserve",
    "incremental": true,
    "plugins": [{ "name": "next" }],
    "paths": { "@/*": ["./src/*"] }
  },
  "include": ["next-env.d.ts", "**/*.ts", "**/*.tsx"],
  "exclude": ["node_modules"]
}
```

- [ ] **Step 4: Create config files**

`sites/landing/next.config.ts`:
```ts
import type { NextConfig } from "next";

const nextConfig: NextConfig = {};

export default nextConfig;
```

`sites/landing/postcss.config.mjs`:
```js
export default {
  plugins: {
    "@tailwindcss/postcss": {},
  },
};
```

`sites/landing/vitest.config.ts`:
```ts
import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";
import path from "path";

export default defineConfig({
  plugins: [react()],
  test: {
    environment: "jsdom",
    setupFiles: ["./src/test-setup.ts"],
    include: ["src/**/*.test.{ts,tsx}"],
  },
  resolve: {
    alias: { "@": path.resolve(__dirname, "./src") },
  },
});
```

`sites/landing/src/test-setup.ts`:
```ts
import "@testing-library/jest-dom/vitest";
```

- [ ] **Step 5: Create minimal app shell**

`sites/landing/src/app/globals.css`:
```css
@import "tailwindcss";
```

`sites/landing/src/app/layout.tsx`:
```tsx
import type { Metadata } from "next";
import "./globals.css";

export const metadata: Metadata = {
  title: "soll — static import graph analyzer",
  description: "Scope developer workflows to only the files affected by a change.",
};

export default function RootLayout({ children }: { children: React.ReactNode }) {
  return (
    <html lang="en">
      <body>{children}</body>
    </html>
  );
}
```

`sites/landing/src/app/page.tsx`:
```tsx
export default function Home() {
  return (
    <main>
      <h1>soll</h1>
    </main>
  );
}
```

- [ ] **Step 6: Install dependencies and verify**

Run:
```bash
cd sites/landing && pnpm install
```

Run:
```bash
cd sites/landing && pnpm typecheck
```
Expected: exits 0, no errors.

Run:
```bash
cd sites/landing && pnpm test
```
Expected: exits 0 (no tests yet, but config is valid).

- [ ] **Step 7: Commit**

```bash
git add pnpm-workspace.yaml sites/landing/
git commit -m "scaffold: create Next.js landing site with Tailwind and Vitest"
```

---

## Task 2: Design Tokens & Font Loading

**Files:**
- Modify: `sites/landing/src/app/globals.css`
- Modify: `sites/landing/src/app/layout.tsx`
- Create: `sites/landing/tailwind.config.ts`

- [ ] **Step 1: Create `tailwind.config.ts` with all design tokens**

```ts
import type { Config } from "tailwindcss";

const config: Config = {
  content: ["./src/**/*.{ts,tsx}"],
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
        display: ["Inter", "sans-serif"],
        body: ["Inter", "sans-serif"],
        mono: ["JetBrains Mono", "Fira Code", "monospace"],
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

- [ ] **Step 2: Set up globals.css with Tailwind + base styles**

```css
@import "tailwindcss";
@config "../../tailwind.config.ts";

@layer base {
  body {
    @apply font-body text-body text-neutral-950 bg-white antialiased;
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

- [ ] **Step 3: Update layout.tsx with Inter + JetBrains Mono font loading**

```tsx
import type { Metadata } from "next";
import { Inter, JetBrains_Mono } from "next/font/google";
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
    <html lang="en" className={`${inter.variable} ${jetbrainsMono.variable}`}>
      <body>{children}</body>
    </html>
  );
}
```

- [ ] **Step 4: Update Tailwind font families to use CSS variables**

In `tailwind.config.ts`, update `fontFamily`:

```ts
fontFamily: {
  display: ["var(--font-inter)", "Inter", "sans-serif"],
  body: ["var(--font-inter)", "Inter", "sans-serif"],
  mono: ["var(--font-jetbrains-mono)", "JetBrains Mono", "Fira Code", "monospace"],
},
```

- [ ] **Step 5: Verify typecheck passes**

Run:
```bash
cd sites/landing && pnpm typecheck
```
Expected: exits 0.

- [ ] **Step 6: Commit**

```bash
git add sites/landing/tailwind.config.ts sites/landing/src/app/globals.css sites/landing/src/app/layout.tsx
git commit -m "feat: add design tokens, font loading, and base typography styles"
```

---

## Task 3: Shiki Syntax Theme

**Files:**
- Create: `sites/landing/src/lib/shiki-theme.ts`

- [ ] **Step 1: Write test for theme structure**

Create `sites/landing/src/lib/shiki-theme.test.ts`:

```ts
import { describe, it, expect } from "vitest";
import { sollTealTheme } from "./shiki-theme";

describe("sollTealTheme", () => {
  it("has required theme properties", () => {
    expect(sollTealTheme.name).toBe("soll-teal");
    expect(sollTealTheme.type).toBe("dark");
    expect(sollTealTheme.colors?.["editor.background"]).toBe("#0E1B1B");
    expect(sollTealTheme.colors?.["editor.foreground"]).toBe("#E5F3F3");
  });

  it("has token rules for all syntax roles", () => {
    const scopes = sollTealTheme.tokenColors.map((t) =>
      Array.isArray(t.scope) ? t.scope : [t.scope]
    ).flat();
    expect(scopes).toContain("keyword");
    expect(scopes).toContain("string");
    expect(scopes).toContain("comment");
    expect(scopes).toContain("entity.name.function");
    expect(scopes).toContain("entity.name.type");
    expect(scopes).toContain("constant.numeric");
    expect(scopes).toContain("punctuation");
  });
});
```

- [ ] **Step 2: Run test to verify it fails**

Run:
```bash
cd sites/landing && pnpm vitest run src/lib/shiki-theme.test.ts
```
Expected: FAIL — module not found.

- [ ] **Step 3: Implement the theme**

Create `sites/landing/src/lib/shiki-theme.ts`:

```ts
import type { ThemeRegistrationRaw } from "shiki";

/** Monochromatic teal syntax theme for soll code blocks. */
export const sollTealTheme: ThemeRegistrationRaw = {
  name: "soll-teal",
  type: "dark",
  colors: {
    "editor.background": "#0E1B1B",
    "editor.foreground": "#E5F3F3",
  },
  tokenColors: [
    {
      scope: "keyword",
      settings: { foreground: "#2DA0A0" },
    },
    {
      scope: ["keyword.control", "keyword.operator.expression", "storage.type", "storage.modifier"],
      settings: { foreground: "#2DA0A0" },
    },
    {
      scope: "string",
      settings: { foreground: "#4DC9C9" },
    },
    {
      scope: ["string.quoted", "string.template"],
      settings: { foreground: "#4DC9C9" },
    },
    {
      scope: "comment",
      settings: { foreground: "#4A6B6B", fontStyle: "italic" },
    },
    {
      scope: ["comment.line", "comment.block"],
      settings: { foreground: "#4A6B6B", fontStyle: "italic" },
    },
    {
      scope: "entity.name.function",
      settings: { foreground: "#E5F3F3", fontStyle: "bold" },
    },
    {
      scope: ["entity.name.type", "entity.name.class", "support.type"],
      settings: { foreground: "#7DD3D3" },
    },
    {
      scope: "constant.numeric",
      settings: { foreground: "#99E0E0" },
    },
    {
      scope: ["constant.language", "constant.other"],
      settings: { foreground: "#99E0E0" },
    },
    {
      scope: "punctuation",
      settings: { foreground: "#6B9999" },
    },
    {
      scope: ["punctuation.definition", "punctuation.separator", "meta.brace"],
      settings: { foreground: "#6B9999" },
    },
    {
      scope: ["keyword.operator", "keyword.operator.assignment"],
      settings: { foreground: "#6B9999" },
    },
    {
      scope: "variable",
      settings: { foreground: "#E5F3F3" },
    },
    {
      scope: ["variable.parameter", "variable.other"],
      settings: { foreground: "#E5F3F3" },
    },
    {
      scope: ["entity.name.tag", "support.class.component"],
      settings: { foreground: "#2DA0A0" },
    },
    {
      scope: ["entity.other.attribute-name"],
      settings: { foreground: "#7DD3D3" },
    },
  ],
};
```

- [ ] **Step 4: Run test to verify it passes**

Run:
```bash
cd sites/landing && pnpm vitest run src/lib/shiki-theme.test.ts
```
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add sites/landing/src/lib/
git commit -m "feat: add custom monochromatic teal Shiki syntax theme"
```

---

## Task 4: Heading Component

**Files:**
- Create: `sites/landing/src/components/ui/heading.tsx`
- Create: `sites/landing/src/components/ui/heading.test.tsx`

- [ ] **Step 1: Write failing tests**

```tsx
// sites/landing/src/components/ui/heading.test.tsx
import { describe, it, expect } from "vitest";
import { render, screen } from "@testing-library/react";
import { Heading } from "./heading";

describe("Heading", () => {
  it("renders an h1 element with correct text", () => {
    render(<Heading level="h1">STATIC IMPORT ANALYSIS</Heading>);
    const el = screen.getByRole("heading", { level: 1 });
    expect(el).toBeInTheDocument();
    expect(el).toHaveTextContent("STATIC IMPORT ANALYSIS");
  });

  it("renders an h2 element", () => {
    render(<Heading level="h2">HOW IT WORKS</Heading>);
    expect(screen.getByRole("heading", { level: 2 })).toBeInTheDocument();
  });

  it("renders h3 and h4 without accent support", () => {
    render(<Heading level="h3">File Discovery</Heading>);
    expect(screen.getByRole("heading", { level: 3 })).toBeInTheDocument();
  });

  it("wraps accented word in a span for SVG overlay", () => {
    const { container } = render(
      <Heading level="h1" accent="ANALYSIS">STATIC IMPORT ANALYSIS</Heading>
    );
    const accentSpan = container.querySelector("[data-accent]");
    expect(accentSpan).toBeInTheDocument();
    expect(accentSpan).toHaveTextContent("ANALYSIS");
  });

  it("renders without accent when prop is omitted", () => {
    const { container } = render(
      <Heading level="h1">PLAIN HEADING</Heading>
    );
    expect(container.querySelector("[data-accent]")).not.toBeInTheDocument();
  });

  it("passes className through", () => {
    render(<Heading level="h1" className="custom-class">TEST</Heading>);
    expect(screen.getByRole("heading", { level: 1 })).toHaveClass("custom-class");
  });
});
```

- [ ] **Step 2: Run test to verify it fails**

Run:
```bash
cd sites/landing && pnpm vitest run src/components/ui/heading.test.tsx
```
Expected: FAIL — module not found.

- [ ] **Step 3: Implement Heading component**

```tsx
// sites/landing/src/components/ui/heading.tsx
import { type ReactNode } from "react";

type HeadingLevel = "h1" | "h2" | "h3" | "h4";

interface HeadingProps {
  /** Which HTML heading element to render. */
  level: HeadingLevel;
  /** Word in children to accent with textmarker SVG. Only supported on h1/h2. */
  accent?: string;
  className?: string;
  children: ReactNode;
}

const levelStyles: Record<HeadingLevel, string> = {
  h1: "font-display text-h1 uppercase tracking-h1 text-neutral-950",
  h2: "font-display text-h2 uppercase tracking-h2 text-neutral-950",
  h3: "font-display text-h3 uppercase tracking-h3 text-neutral-800",
  h4: "font-display text-h4 tracking-h4 text-neutral-800",
};

/**
 * Heading component with optional textmarker accent on a specific word.
 *
 * The accent prop highlights a word with an SVG marker overlay (h1/h2 only).
 * The accented word stays inline on the same baseline.
 */
export function Heading({ level, accent, className, children }: HeadingProps) {
  const Tag = level;
  const style = levelStyles[level];

  const content = accent && (level === "h1" || level === "h2")
    ? wrapAccentedWord(children, accent)
    : children;

  return (
    <Tag className={[style, className].filter(Boolean).join(" ")}>
      {content}
    </Tag>
  );
}

/**
 * Finds the accent word in children and wraps it in a span with a textmarker SVG.
 * Only operates on string children.
 */
function wrapAccentedWord(children: ReactNode, accent: string): ReactNode {
  if (typeof children !== "string") return children;

  const index = children.indexOf(accent);
  if (index === -1) return children;

  const before = children.slice(0, index);
  const after = children.slice(index + accent.length);

  return (
    <>
      {before}
      <span data-accent="" className="relative inline-block">
        <TextmarkerSvg />
        {accent}
      </span>
      {after}
    </>
  );
}

/**
 * SVG textmarker overlay — a continuous zigzag path of bold, left-leaning strokes
 * at low opacity. Rendered as a single connected path for animation via
 * stroke-dasharray/stroke-dashoffset.
 */
function TextmarkerSvg() {
  return (
    <svg
      className="absolute inset-0 w-full h-full pointer-events-none"
      preserveAspectRatio="none"
      viewBox="0 0 200 55"
      xmlns="http://www.w3.org/2000/svg"
      aria-hidden="true"
    >
      <path
        d="M15,-2 L0,57 L25,-2 L10,57 L35,-2 L20,57 L45,-2 L30,57 L55,-2 L40,57 L65,-2 L50,57 L75,-2 L60,57 L85,-2 L70,57 L95,-2 L80,57 L105,-2 L90,57 L115,-2 L100,57 L125,-2 L110,57 L135,-2 L120,57 L145,-2 L130,57 L155,-2 L140,57 L165,-2 L150,57 L175,-2 L160,57 L185,-2 L170,57 L195,-2 L180,57 L205,-2 L190,57"
        stroke="#1A7A7A"
        strokeWidth="10"
        strokeOpacity="0.07"
        strokeLinecap="round"
        strokeLinejoin="round"
        fill="none"
      />
    </svg>
  );
}
```

- [ ] **Step 4: Run test to verify it passes**

Run:
```bash
cd sites/landing && pnpm vitest run src/components/ui/heading.test.tsx
```
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add sites/landing/src/components/ui/heading.tsx sites/landing/src/components/ui/heading.test.tsx
git commit -m "feat: add Heading component with textmarker SVG accent"
```

---

## Task 5: Button Component

**Files:**
- Create: `sites/landing/src/components/ui/button.tsx`
- Create: `sites/landing/src/components/ui/button.test.tsx`

- [ ] **Step 1: Write failing tests**

```tsx
// sites/landing/src/components/ui/button.test.tsx
import { describe, it, expect, vi } from "vitest";
import { render, screen, fireEvent } from "@testing-library/react";
import { Button } from "./button";

describe("Button", () => {
  it("renders with default variant (primary) and size (medium)", () => {
    render(<Button>GET STARTED</Button>);
    const btn = screen.getByRole("button", { name: "GET STARTED" });
    expect(btn).toBeInTheDocument();
  });

  it("renders primary variant with teal background", () => {
    render(<Button variant="primary">TEST</Button>);
    const btn = screen.getByRole("button");
    expect(btn.className).toContain("bg-teal-primary");
  });

  it("renders secondary variant with teal border", () => {
    render(<Button variant="secondary">TEST</Button>);
    const btn = screen.getByRole("button");
    expect(btn.className).toContain("border-teal-primary");
    expect(btn.className).not.toContain("bg-teal-primary");
  });

  it("renders ghost variant without border", () => {
    render(<Button variant="ghost">TEST</Button>);
    const btn = screen.getByRole("button");
    expect(btn.className).toContain("border-transparent");
  });

  it("renders small size", () => {
    render(<Button size="sm">TEST</Button>);
    const btn = screen.getByRole("button");
    expect(btn.className).toContain("text-[12px]");
  });

  it("renders large size", () => {
    render(<Button size="lg">TEST</Button>);
    const btn = screen.getByRole("button");
    expect(btn.className).toContain("text-[16px]");
  });

  it("handles click events", () => {
    const onClick = vi.fn();
    render(<Button onClick={onClick}>CLICK ME</Button>);
    fireEvent.click(screen.getByRole("button"));
    expect(onClick).toHaveBeenCalledOnce();
  });

  it("supports disabled state", () => {
    render(<Button disabled>DISABLED</Button>);
    expect(screen.getByRole("button")).toBeDisabled();
  });

  it("passes className through", () => {
    render(<Button className="extra">TEST</Button>);
    expect(screen.getByRole("button")).toHaveClass("extra");
  });
});
```

- [ ] **Step 2: Run test to verify it fails**

Run:
```bash
cd sites/landing && pnpm vitest run src/components/ui/button.test.tsx
```
Expected: FAIL.

- [ ] **Step 3: Implement Button component**

```tsx
// sites/landing/src/components/ui/button.tsx
import { type ButtonHTMLAttributes } from "react";

type ButtonVariant = "primary" | "secondary" | "ghost";
type ButtonSize = "sm" | "md" | "lg";

interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  /** Visual style variant. */
  variant?: ButtonVariant;
  /** Size preset. */
  size?: ButtonSize;
}

const baseStyles =
  "inline-flex items-center justify-center font-display font-bold uppercase tracking-button rounded-sharp border-2 transition-colors cursor-pointer disabled:opacity-60 disabled:cursor-not-allowed focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-teal-primary";

const variantStyles: Record<ButtonVariant, string> = {
  primary:
    "bg-teal-primary text-white border-teal-primary hover:bg-teal-dark hover:border-teal-dark",
  secondary:
    "bg-transparent text-teal-primary border-teal-primary hover:bg-teal-surface hover:text-teal-dark",
  ghost:
    "bg-transparent text-teal-primary border-transparent hover:underline hover:underline-offset-[3px]",
};

const sizeStyles: Record<ButtonSize, string> = {
  sm: "px-4 py-1.5 text-[12px]",
  md: "px-6 py-2.5 text-[14px]",
  lg: "px-8 py-3.5 text-[16px]",
};

/**
 * Button with three variants (primary, secondary, ghost) and three sizes.
 *
 * Sharp 1px border-radius, uppercase label, bold weight — consistent with
 * the soll brand's engineered, precise aesthetic.
 */
export function Button({
  variant = "primary",
  size = "md",
  className,
  ...props
}: ButtonProps) {
  return (
    <button
      className={[baseStyles, variantStyles[variant], sizeStyles[size], className]
        .filter(Boolean)
        .join(" ")}
      {...props}
    />
  );
}
```

- [ ] **Step 4: Run test to verify it passes**

Run:
```bash
cd sites/landing && pnpm vitest run src/components/ui/button.test.tsx
```
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add sites/landing/src/components/ui/button.tsx sites/landing/src/components/ui/button.test.tsx
git commit -m "feat: add Button component with primary/secondary/ghost variants"
```

---

## Task 6: Form Inputs (TextInput, Select, Checkbox)

**Files:**
- Create: `sites/landing/src/components/ui/text-input.tsx`
- Create: `sites/landing/src/components/ui/text-input.test.tsx`
- Create: `sites/landing/src/components/ui/select.tsx`
- Create: `sites/landing/src/components/ui/select.test.tsx`
- Create: `sites/landing/src/components/ui/checkbox.tsx`
- Create: `sites/landing/src/components/ui/checkbox.test.tsx`

### TextInput

- [ ] **Step 1: Write failing TextInput tests**

```tsx
// sites/landing/src/components/ui/text-input.test.tsx
import { describe, it, expect, vi } from "vitest";
import { render, screen, fireEvent } from "@testing-library/react";
import { TextInput } from "./text-input";

describe("TextInput", () => {
  it("renders with label", () => {
    render(<TextInput label="Repository URL" name="repo" />);
    expect(screen.getByLabelText("Repository URL")).toBeInTheDocument();
  });

  it("renders placeholder", () => {
    render(<TextInput label="URL" name="url" placeholder="https://..." />);
    expect(screen.getByPlaceholderText("https://...")).toBeInTheDocument();
  });

  it("shows error message", () => {
    render(<TextInput label="Path" name="path" error="File not found." />);
    expect(screen.getByText("File not found.")).toBeInTheDocument();
  });

  it("calls onChange", () => {
    const onChange = vi.fn();
    render(<TextInput label="Name" name="name" onChange={onChange} />);
    fireEvent.change(screen.getByLabelText("Name"), { target: { value: "test" } });
    expect(onChange).toHaveBeenCalled();
  });

  it("supports disabled state", () => {
    render(<TextInput label="Disabled" name="d" disabled />);
    expect(screen.getByLabelText("Disabled")).toBeDisabled();
  });
});
```

- [ ] **Step 2: Run test to verify it fails**

Run:
```bash
cd sites/landing && pnpm vitest run src/components/ui/text-input.test.tsx
```
Expected: FAIL.

- [ ] **Step 3: Implement TextInput**

```tsx
// sites/landing/src/components/ui/text-input.tsx
import { type InputHTMLAttributes, useId } from "react";

interface TextInputProps extends Omit<InputHTMLAttributes<HTMLInputElement>, "id"> {
  /** Uppercase label above the input. */
  label: string;
  /** Input name attribute. */
  name: string;
  /** Error message. Renders red border and message below input. */
  error?: string;
}

/**
 * Styled text input with uppercase label, dimension-line focus indicator,
 * and error state.
 */
export function TextInput({ label, name, error, className, disabled, ...props }: TextInputProps) {
  const id = useId();
  const hasError = !!error;

  return (
    <div className={className}>
      <label
        htmlFor={id}
        className={[
          "block font-display text-[12px] font-bold uppercase tracking-button mb-1.5",
          hasError ? "text-error" : "text-neutral-600",
          "peer-focus:text-teal-primary",
        ].join(" ")}
      >
        {label}
      </label>
      <div className="flex">
        <input
          id={id}
          name={name}
          disabled={disabled}
          className={[
            "w-full px-3 py-2.5 font-body text-body text-neutral-950 rounded-sharp outline-none transition-colors",
            "border-2",
            hasError
              ? "border-error"
              : "border-neutral-200 focus:border-teal-primary",
            "focus:shadow-[inset_3px_0_0_0_#1A7A7A]",
            disabled ? "opacity-50 cursor-not-allowed" : "",
          ].join(" ")}
          aria-invalid={hasError || undefined}
          aria-describedby={hasError ? `${id}-error` : undefined}
          {...props}
        />
      </div>
      {hasError && (
        <p id={`${id}-error`} className="mt-1 text-[13px] text-error">
          {error}
        </p>
      )}
    </div>
  );
}
```

- [ ] **Step 4: Run test to verify it passes**

Run:
```bash
cd sites/landing && pnpm vitest run src/components/ui/text-input.test.tsx
```
Expected: PASS.

- [ ] **Step 5: Commit TextInput**

```bash
git add sites/landing/src/components/ui/text-input.tsx sites/landing/src/components/ui/text-input.test.tsx
git commit -m "feat: add TextInput component with focus indicator and error state"
```

### Select

- [ ] **Step 6: Write failing Select tests**

```tsx
// sites/landing/src/components/ui/select.test.tsx
import { describe, it, expect } from "vitest";
import { render, screen } from "@testing-library/react";
import { Select } from "./select";

describe("Select", () => {
  const options = [
    { value: "ts", label: "TypeScript" },
    { value: "rust", label: "Rust" },
    { value: "kotlin", label: "Kotlin" },
  ];

  it("renders with label", () => {
    render(<Select label="Language" name="lang" options={options} />);
    expect(screen.getByText("Language")).toBeInTheDocument();
  });

  it("renders a trigger button", () => {
    render(<Select label="Language" name="lang" options={options} />);
    expect(screen.getByRole("combobox")).toBeInTheDocument();
  });

  it("shows placeholder text", () => {
    render(<Select label="Language" name="lang" options={options} placeholder="Select..." />);
    expect(screen.getByText("Select...")).toBeInTheDocument();
  });
});
```

- [ ] **Step 7: Run test to verify it fails**

Run:
```bash
cd sites/landing && pnpm vitest run src/components/ui/select.test.tsx
```
Expected: FAIL.

- [ ] **Step 8: Implement Select**

```tsx
// sites/landing/src/components/ui/select.tsx
"use client";

import * as SelectPrimitive from "@radix-ui/react-select";
import { useId } from "react";

interface SelectOption {
  value: string;
  label: string;
}

interface SelectProps {
  /** Uppercase label above the select. */
  label: string;
  /** Form field name. */
  name: string;
  /** Available options. */
  options: SelectOption[];
  /** Placeholder text when nothing is selected. */
  placeholder?: string;
  /** Controlled value. */
  value?: string;
  /** Change handler. */
  onValueChange?: (value: string) => void;
  /** Disabled state. */
  disabled?: boolean;
  className?: string;
}

/**
 * Custom styled select using Radix UI Select primitive.
 * Sharp corners, teal focus state, uppercase label.
 */
export function Select({
  label,
  name,
  options,
  placeholder = "Select...",
  value,
  onValueChange,
  disabled,
  className,
}: SelectProps) {
  const id = useId();

  return (
    <div className={className}>
      <label
        htmlFor={id}
        className="block font-display text-[12px] font-bold uppercase tracking-button mb-1.5 text-neutral-600"
      >
        {label}
      </label>
      <SelectPrimitive.Root
        name={name}
        value={value}
        onValueChange={onValueChange}
        disabled={disabled}
      >
        <SelectPrimitive.Trigger
          id={id}
          className={[
            "w-full flex items-center justify-between px-3 py-2.5",
            "font-body text-body text-neutral-950",
            "border-2 border-neutral-200 rounded-sharp",
            "focus:border-teal-primary focus:outline-none",
            "data-[disabled]:opacity-50 data-[disabled]:cursor-not-allowed",
            "bg-white",
          ].join(" ")}
        >
          <SelectPrimitive.Value placeholder={placeholder} />
          <SelectPrimitive.Icon className="text-neutral-400 text-[12px]">
            ▼
          </SelectPrimitive.Icon>
        </SelectPrimitive.Trigger>

        <SelectPrimitive.Portal>
          <SelectPrimitive.Content
            className="bg-white border-2 border-neutral-200 rounded-sharp shadow-lg overflow-hidden"
            position="popper"
            sideOffset={4}
          >
            <SelectPrimitive.Viewport>
              {options.map((opt) => (
                <SelectPrimitive.Item
                  key={opt.value}
                  value={opt.value}
                  className={[
                    "px-3 py-2 font-body text-body text-neutral-950 cursor-pointer outline-none",
                    "data-[highlighted]:bg-teal-surface data-[highlighted]:text-teal-dark",
                  ].join(" ")}
                >
                  <SelectPrimitive.ItemText>{opt.label}</SelectPrimitive.ItemText>
                </SelectPrimitive.Item>
              ))}
            </SelectPrimitive.Viewport>
          </SelectPrimitive.Content>
        </SelectPrimitive.Portal>
      </SelectPrimitive.Root>
    </div>
  );
}
```

- [ ] **Step 9: Run test to verify it passes**

Run:
```bash
cd sites/landing && pnpm vitest run src/components/ui/select.test.tsx
```
Expected: PASS.

- [ ] **Step 10: Commit Select**

```bash
git add sites/landing/src/components/ui/select.tsx sites/landing/src/components/ui/select.test.tsx
git commit -m "feat: add Select component using Radix UI primitive"
```

### Checkbox

- [ ] **Step 11: Write failing Checkbox tests**

```tsx
// sites/landing/src/components/ui/checkbox.test.tsx
import { describe, it, expect, vi } from "vitest";
import { render, screen, fireEvent } from "@testing-library/react";
import { Checkbox } from "./checkbox";

describe("Checkbox", () => {
  it("renders with label text", () => {
    render(<Checkbox label="Include devDependencies" name="devdeps" />);
    expect(screen.getByText("Include devDependencies")).toBeInTheDocument();
  });

  it("renders as a checkbox role", () => {
    render(<Checkbox label="Test" name="test" />);
    expect(screen.getByRole("checkbox")).toBeInTheDocument();
  });

  it("toggles on click", () => {
    const onChange = vi.fn();
    render(<Checkbox label="Test" name="test" onCheckedChange={onChange} />);
    fireEvent.click(screen.getByRole("checkbox"));
    expect(onChange).toHaveBeenCalledWith(true);
  });

  it("supports controlled checked state", () => {
    render(<Checkbox label="Checked" name="c" checked />);
    expect(screen.getByRole("checkbox")).toHaveAttribute("data-state", "checked");
  });
});
```

- [ ] **Step 12: Run test to verify it fails**

Run:
```bash
cd sites/landing && pnpm vitest run src/components/ui/checkbox.test.tsx
```
Expected: FAIL.

- [ ] **Step 13: Implement Checkbox**

```tsx
// sites/landing/src/components/ui/checkbox.tsx
"use client";

import * as CheckboxPrimitive from "@radix-ui/react-checkbox";
import { useId } from "react";

interface CheckboxProps {
  /** Label text next to the checkbox. */
  label: string;
  /** Form field name. */
  name: string;
  /** Controlled checked state. */
  checked?: boolean;
  /** Change handler. */
  onCheckedChange?: (checked: boolean) => void;
  /** Disabled state. */
  disabled?: boolean;
  className?: string;
}

/**
 * Custom styled checkbox using Radix UI Checkbox primitive.
 * Teal fill when checked, sharp corners, checkmark indicator.
 */
export function Checkbox({
  label,
  name,
  checked,
  onCheckedChange,
  disabled,
  className,
}: CheckboxProps) {
  const id = useId();

  return (
    <div className={["flex items-center gap-2", className].filter(Boolean).join(" ")}>
      <CheckboxPrimitive.Root
        id={id}
        name={name}
        checked={checked}
        onCheckedChange={onCheckedChange}
        disabled={disabled}
        className={[
          "w-[18px] h-[18px] border-2 rounded-sharp flex items-center justify-center",
          "border-teal-primary",
          "data-[state=checked]:bg-teal-primary",
          "data-[disabled]:opacity-50 data-[disabled]:cursor-not-allowed",
          "focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-teal-primary",
        ].join(" ")}
      >
        <CheckboxPrimitive.Indicator>
          <svg width="12" height="12" viewBox="0 0 12 12" fill="none" aria-hidden="true">
            <path d="M2 6L5 9L10 3" stroke="white" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" />
          </svg>
        </CheckboxPrimitive.Indicator>
      </CheckboxPrimitive.Root>
      <label htmlFor={id} className="font-body text-body text-neutral-950 select-none cursor-pointer">
        {label}
      </label>
    </div>
  );
}
```

- [ ] **Step 14: Run test to verify it passes**

Run:
```bash
cd sites/landing && pnpm vitest run src/components/ui/checkbox.test.tsx
```
Expected: PASS.

- [ ] **Step 15: Commit Checkbox**

```bash
git add sites/landing/src/components/ui/checkbox.tsx sites/landing/src/components/ui/checkbox.test.tsx
git commit -m "feat: add Checkbox component using Radix UI primitive"
```

---

## Task 7: Code Block Component

**Files:**
- Create: `sites/landing/src/components/ui/code-block.tsx`
- Create: `sites/landing/src/components/ui/code-block.test.tsx`
- Create: `sites/landing/src/components/ui/inline-code.tsx`

- [ ] **Step 1: Write failing tests**

```tsx
// sites/landing/src/components/ui/code-block.test.tsx
import { describe, it, expect } from "vitest";
import { render, screen } from "@testing-library/react";
import { CodeBlock } from "./code-block";
import { InlineCode } from "./inline-code";

describe("CodeBlock", () => {
  it("renders code content", () => {
    render(<CodeBlock code='const x = 1;' language="typescript" />);
    expect(screen.getByRole("code")).toBeInTheDocument();
  });

  it("shows filename when provided", () => {
    render(<CodeBlock code='const x = 1;' language="typescript" filename="index.ts" />);
    expect(screen.getByText("index.ts")).toBeInTheDocument();
  });

  it("shows copy button", () => {
    render(<CodeBlock code='const x = 1;' language="typescript" />);
    expect(screen.getByRole("button", { name: /copy/i })).toBeInTheDocument();
  });
});

describe("InlineCode", () => {
  it("renders code element with text", () => {
    render(<InlineCode>soll affected</InlineCode>);
    expect(screen.getByText("soll affected")).toBeInTheDocument();
    expect(screen.getByText("soll affected").tagName).toBe("CODE");
  });
});
```

- [ ] **Step 2: Run test to verify it fails**

Run:
```bash
cd sites/landing && pnpm vitest run src/components/ui/code-block.test.tsx
```
Expected: FAIL.

- [ ] **Step 3: Implement InlineCode**

```tsx
// sites/landing/src/components/ui/inline-code.tsx
import { type ReactNode } from "react";

interface InlineCodeProps {
  children: ReactNode;
  className?: string;
}

/** Inline code span with teal surface background and monospace font. */
export function InlineCode({ children, className }: InlineCodeProps) {
  return (
    <code
      className={[
        "font-mono text-code text-teal-primary bg-teal-surface px-1.5 py-0.5 rounded-sharp",
        className,
      ]
        .filter(Boolean)
        .join(" ")}
    >
      {children}
    </code>
  );
}
```

- [ ] **Step 4: Implement CodeBlock**

```tsx
// sites/landing/src/components/ui/code-block.tsx
"use client";

import { useEffect, useState, useCallback } from "react";
import { type BundledLanguage, codeToHtml } from "shiki";
import { sollTealTheme } from "@/lib/shiki-theme";

interface CodeBlockProps {
  /** Raw code string. */
  code: string;
  /** Language for syntax highlighting. */
  language: BundledLanguage;
  /** Optional filename shown in tab header. */
  filename?: string;
  className?: string;
}

/**
 * Syntax-highlighted code block using Shiki with the custom soll-teal theme.
 *
 * Shows a filename tab (with dimension-line accent), line numbers in muted teal,
 * and a copy button. Dark teal-tinted background.
 */
export function CodeBlock({ code, language, filename, className }: CodeBlockProps) {
  const [html, setHtml] = useState<string>("");
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    codeToHtml(code, {
      lang: language,
      theme: sollTealTheme,
    }).then(setHtml);
  }, [code, language]);

  const handleCopy = useCallback(async () => {
    await navigator.clipboard.writeText(code);
    setCopied(true);
    setTimeout(() => setCopied(false), 2000);
  }, [code]);

  return (
    <div className={["rounded-sharp overflow-hidden", className].filter(Boolean).join(" ")}>
      {/* Header */}
      <div className="flex justify-between items-center px-4 py-2 bg-[#0E1B1B] border-b border-[#1A3333]">
        {filename && (
          <div className="flex items-center gap-1.5">
            <div className="w-px h-2.5 bg-teal-light" />
            <div className="h-px w-2 bg-teal-light" />
            <span className="font-mono text-[12px] text-[#7DD3D3]">{filename}</span>
          </div>
        )}
        {!filename && <div />}
        <button
          onClick={handleCopy}
          className="font-mono text-[11px] text-[#4A6B6B] hover:text-teal-light transition-colors cursor-pointer"
          aria-label="Copy code"
        >
          {copied ? "COPIED" : "COPY"}
        </button>
      </div>

      {/* Code */}
      <div
        role="code"
        className="p-4 bg-[#0E1B1B] overflow-x-auto [&_pre]:!bg-transparent [&_code]:!bg-transparent [&_code]:font-mono [&_code]:text-code"
        dangerouslySetInnerHTML={{ __html: html }}
      />
    </div>
  );
}
```

- [ ] **Step 5: Run test to verify it passes**

Run:
```bash
cd sites/landing && pnpm vitest run src/components/ui/code-block.test.tsx
```
Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add sites/landing/src/components/ui/code-block.tsx sites/landing/src/components/ui/code-block.test.tsx sites/landing/src/components/ui/inline-code.tsx
git commit -m "feat: add CodeBlock and InlineCode components with Shiki teal theme"
```

---

## Task 8: Footer Component

**Files:**
- Create: `sites/landing/src/components/ui/footer.tsx`
- Create: `sites/landing/src/components/ui/footer.test.tsx`

- [ ] **Step 1: Write failing tests**

```tsx
// sites/landing/src/components/ui/footer.test.tsx
import { describe, it, expect } from "vitest";
import { render, screen } from "@testing-library/react";
import { Footer } from "./footer";

const navColumns = [
  {
    title: "Product",
    links: [
      { label: "Documentation", href: "/docs" },
      { label: "Getting Started", href: "/docs/getting-started" },
    ],
  },
  {
    title: "Community",
    links: [
      { label: "GitHub", href: "https://github.com/marginallyuseful/soll" },
      { label: "Discord", href: "/discord" },
    ],
  },
];

describe("Footer", () => {
  it("renders the soll wordmark", () => {
    render(<Footer columns={navColumns} />);
    expect(screen.getByText(/SOLL/)).toBeInTheDocument();
  });

  it("renders nav column titles", () => {
    render(<Footer columns={navColumns} />);
    expect(screen.getByText("Product")).toBeInTheDocument();
    expect(screen.getByText("Community")).toBeInTheDocument();
  });

  it("renders nav links", () => {
    render(<Footer columns={navColumns} />);
    expect(screen.getByRole("link", { name: "Documentation" })).toHaveAttribute("href", "/docs");
    expect(screen.getByRole("link", { name: "GitHub" })).toHaveAttribute(
      "href",
      "https://github.com/marginallyuseful/soll"
    );
  });

  it("renders copyright", () => {
    render(<Footer columns={navColumns} />);
    expect(screen.getByText(/marginallyuseful/)).toBeInTheDocument();
  });

  it("renders the dimension-line separator", () => {
    const { container } = render(<Footer columns={navColumns} />);
    const svg = container.querySelector("footer svg");
    expect(svg).toBeInTheDocument();
  });
});
```

- [ ] **Step 2: Run test to verify it fails**

Run:
```bash
cd sites/landing && pnpm vitest run src/components/ui/footer.test.tsx
```
Expected: FAIL.

- [ ] **Step 3: Implement Footer**

```tsx
// sites/landing/src/components/ui/footer.tsx
interface FooterLink {
  label: string;
  href: string;
}

interface FooterColumn {
  title: string;
  links: FooterLink[];
}

interface FooterProps {
  /** Navigation columns displayed in the footer. */
  columns: FooterColumn[];
  className?: string;
}

/**
 * Dark footer with dimension-line separator, soll lockup, nav columns,
 * and marginallyuseful copyright.
 */
export function Footer({ columns, className }: FooterProps) {
  const year = new Date().getFullYear();

  return (
    <footer className={["bg-neutral-950", className].filter(Boolean).join(" ")}>
      {/* Dimension-line separator */}
      <div className="px-12">
        <svg width="100%" height="10" className="block" aria-hidden="true">
          <line x1="0" y1="1" x2="0" y2="9" stroke="#1A7A7A" strokeWidth="1" />
          <line x1="0" y1="5" x2="100%" y2="5" stroke="#1A7A7A" strokeWidth="1" />
          <line x1="100%" y1="1" x2="100%" y2="9" stroke="#1A7A7A" strokeWidth="1" />
        </svg>
      </div>

      <div className="px-12 py-12 flex justify-between items-start">
        {/* Lockup */}
        <div>
          <div className="font-display text-[20px] font-bold tracking-display uppercase text-teal-light">
            ◺ SOLL
          </div>
          <p className="font-body text-small text-neutral-600 mt-2">
            Static import graph analyzer
          </p>
        </div>

        {/* Nav columns */}
        <div className="flex gap-12">
          {columns.map((col) => (
            <div key={col.title}>
              <div className="font-display text-[12px] font-bold uppercase tracking-button text-neutral-600 mb-3">
                {col.title}
              </div>
              <div className="flex flex-col gap-2">
                {col.links.map((link) => (
                  <a
                    key={link.href}
                    href={link.href}
                    className="font-body text-small text-neutral-400 hover:text-teal-light no-underline hover:no-underline transition-colors"
                  >
                    {link.label}
                  </a>
                ))}
              </div>
            </div>
          ))}
        </div>
      </div>

      {/* Copyright */}
      <div className="px-12 pb-6 text-center">
        <span className="font-body text-[12px] text-[#4A4A4A]">
          © {year} marginallyuseful
        </span>
      </div>
    </footer>
  );
}
```

- [ ] **Step 4: Run test to verify it passes**

Run:
```bash
cd sites/landing && pnpm vitest run src/components/ui/footer.test.tsx
```
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add sites/landing/src/components/ui/footer.tsx sites/landing/src/components/ui/footer.test.tsx
git commit -m "feat: add Footer component with dimension-line separator and nav columns"
```

---

## Task 9: Drawing Animation Hook

**Files:**
- Create: `sites/landing/src/components/drawing/use-draw-animation.ts`
- Create: `sites/landing/src/components/drawing/use-draw-animation.test.ts`

- [ ] **Step 1: Write failing tests**

```ts
// sites/landing/src/components/drawing/use-draw-animation.test.ts
import { describe, it, expect, vi, beforeEach } from "vitest";
import { renderHook, act } from "@testing-library/react";
import { useDrawAnimation } from "./use-draw-animation";

beforeEach(() => {
  // Mock IntersectionObserver
  const observe = vi.fn();
  const disconnect = vi.fn();
  vi.stubGlobal("IntersectionObserver", vi.fn(() => ({ observe, disconnect, unobserve: vi.fn() })));
});

describe("useDrawAnimation", () => {
  it("returns a ref and isVisible flag", () => {
    const { result } = renderHook(() => useDrawAnimation());
    expect(result.current.ref).toBeDefined();
    expect(result.current.isVisible).toBe(false);
  });

  it("returns isVisible true when trigger is manual", () => {
    const { result } = renderHook(() => useDrawAnimation({ trigger: "mount" }));
    expect(result.current.isVisible).toBe(true);
  });

  it("provides stroke style props for animation", () => {
    const { result } = renderHook(() => useDrawAnimation({ pathLength: 500, duration: 1000 }));
    const style = result.current.strokeStyle;
    expect(style.strokeDasharray).toBe(500);
    expect(style.strokeDashoffset).toBe(500);
    expect(style.transition).toContain("1000ms");
  });

  it("provides animated stroke style when visible", () => {
    const { result } = renderHook(() =>
      useDrawAnimation({ pathLength: 500, duration: 1000, trigger: "mount" })
    );
    const style = result.current.strokeStyle;
    expect(style.strokeDashoffset).toBe(0);
  });
});
```

- [ ] **Step 2: Run test to verify it fails**

Run:
```bash
cd sites/landing && pnpm vitest run src/components/drawing/use-draw-animation.test.ts
```
Expected: FAIL.

- [ ] **Step 3: Implement the hook**

```ts
// sites/landing/src/components/drawing/use-draw-animation.ts
"use client";

import { useRef, useState, useEffect, type CSSProperties, type RefObject } from "react";

interface DrawAnimationOptions {
  /** Total SVG path length for stroke-dasharray. Default 1000. */
  pathLength?: number;
  /** Animation duration in ms. Default 800. */
  duration?: number;
  /** Stagger delay in ms (for sequencing multiple elements). Default 0. */
  delay?: number;
  /** When to trigger: "scroll" uses IntersectionObserver, "mount" triggers immediately. Default "scroll". */
  trigger?: "scroll" | "mount";
  /** Easing function. Default "linear" for mechanical precision feel. */
  easing?: string;
}

interface DrawAnimationResult {
  /** Ref to attach to the SVG container element. */
  ref: RefObject<SVGSVGElement | null>;
  /** Whether the element is in view (or triggered). */
  isVisible: boolean;
  /** CSS properties to spread onto SVG path/line elements for the animation. */
  strokeStyle: CSSProperties;
}

/**
 * Hook for animating SVG drawing primitives with a "ruler-drawn" effect.
 *
 * Uses stroke-dasharray/stroke-dashoffset to reveal SVG paths progressively.
 * Triggered by IntersectionObserver (scroll into view) or immediately on mount.
 */
export function useDrawAnimation(options: DrawAnimationOptions = {}): DrawAnimationResult {
  const {
    pathLength = 1000,
    duration = 800,
    delay = 0,
    trigger = "scroll",
    easing = "linear",
  } = options;

  const ref = useRef<SVGSVGElement>(null);
  const [isVisible, setIsVisible] = useState(trigger === "mount");

  useEffect(() => {
    if (trigger === "mount") {
      setIsVisible(true);
      return;
    }

    const el = ref.current;
    if (!el) return;

    const observer = new IntersectionObserver(
      ([entry]) => {
        if (entry.isIntersecting) {
          setIsVisible(true);
          observer.disconnect();
        }
      },
      { threshold: 0.1 }
    );

    observer.observe(el);
    return () => observer.disconnect();
  }, [trigger]);

  const strokeStyle: CSSProperties = {
    strokeDasharray: pathLength,
    strokeDashoffset: isVisible ? 0 : pathLength,
    transition: `stroke-dashoffset ${duration}ms ${easing} ${delay}ms`,
  };

  return { ref, isVisible, strokeStyle };
}
```

- [ ] **Step 4: Run test to verify it passes**

Run:
```bash
cd sites/landing && pnpm vitest run src/components/drawing/use-draw-animation.test.ts
```
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add sites/landing/src/components/drawing/use-draw-animation.ts sites/landing/src/components/drawing/use-draw-animation.test.ts
git commit -m "feat: add useDrawAnimation hook for SVG ruler-drawn effect"
```

---

## Task 10: Drawing Primitives

**Files:**
- Create: `sites/landing/src/components/drawing/dimension-line.tsx`
- Create: `sites/landing/src/components/drawing/dimension-line.test.tsx`
- Create: `sites/landing/src/components/drawing/cross-hatch.tsx`
- Create: `sites/landing/src/components/drawing/cross-hatch.test.tsx`
- Create: `sites/landing/src/components/drawing/hidden-edge.tsx`
- Create: `sites/landing/src/components/drawing/hidden-edge.test.tsx`
- Create: `sites/landing/src/components/drawing/annotation.tsx`
- Create: `sites/landing/src/components/drawing/annotation.test.tsx`
- Create: `sites/landing/src/components/drawing/center-mark.tsx`
- Create: `sites/landing/src/components/drawing/center-mark.test.tsx`
- Create: `sites/landing/src/components/drawing/section-cut.tsx`
- Create: `sites/landing/src/components/drawing/section-cut.test.tsx`

### DimensionLine

- [ ] **Step 1: Write failing DimensionLine test**

```tsx
// sites/landing/src/components/drawing/dimension-line.test.tsx
import { describe, it, expect, vi, beforeEach } from "vitest";
import { render, screen } from "@testing-library/react";
import { DimensionLine } from "./dimension-line";

beforeEach(() => {
  vi.stubGlobal("IntersectionObserver", vi.fn(() => ({ observe: vi.fn(), disconnect: vi.fn(), unobserve: vi.fn() })));
});

describe("DimensionLine", () => {
  it("renders an SVG element", () => {
    const { container } = render(<DimensionLine label="248px" width={240} />);
    expect(container.querySelector("svg")).toBeInTheDocument();
  });

  it("displays the measurement label", () => {
    render(<DimensionLine label="248px" width={240} />);
    expect(screen.getByText("248px")).toBeInTheDocument();
  });

  it("renders arrow markers", () => {
    const { container } = render(<DimensionLine label="100px" width={200} />);
    const polygons = container.querySelectorAll("polygon");
    expect(polygons.length).toBe(2);
  });
});
```

- [ ] **Step 2: Run test to verify it fails**

Run:
```bash
cd sites/landing && pnpm vitest run src/components/drawing/dimension-line.test.tsx
```
Expected: FAIL.

- [ ] **Step 3: Implement DimensionLine**

```tsx
// sites/landing/src/components/drawing/dimension-line.tsx
"use client";

import { useDrawAnimation } from "./use-draw-animation";

interface DimensionLineProps {
  /** Measurement label text (e.g. "248px"). */
  label: string;
  /** Total width in px. */
  width?: number;
  /** Height of the tick marks. */
  tickHeight?: number;
  /** Whether to animate the drawing. */
  animate?: boolean;
  className?: string;
}

/**
 * Technical drawing dimension line with arrow endpoints and a measurement label.
 * Used as section separators, spacing callouts, and decorative accents.
 */
export function DimensionLine({
  label,
  width = 240,
  tickHeight = 22,
  animate = false,
  className,
}: DimensionLineProps) {
  const { ref, strokeStyle } = useDrawAnimation({
    pathLength: width * 2,
    trigger: animate ? "scroll" : "mount",
  });

  const h = 30;
  const mid = h / 2;
  const labelX = width / 2;

  return (
    <svg
      ref={ref}
      width={width}
      height={h}
      viewBox={`0 0 ${width} ${h}`}
      className={className}
      aria-hidden="true"
    >
      {/* Left tick */}
      <line x1="0" y1={mid - tickHeight / 2} x2="0" y2={mid + tickHeight / 2} stroke="#1A7A7A" strokeWidth="1" style={strokeStyle} />
      {/* Left line */}
      <line x1="0" y1={mid} x2={labelX - 30} y2={mid} stroke="#1A7A7A" strokeWidth="1" style={strokeStyle} />
      {/* Left arrow */}
      <polygon points={`${labelX - 34},${mid - 2} ${labelX - 30},${mid} ${labelX - 34},${mid + 2}`} fill="#1A7A7A" />
      {/* Label */}
      <text x={labelX} y={mid + 4} textAnchor="middle" fontFamily="JetBrains Mono, monospace" fontSize="10" fill="#1A7A7A">{label}</text>
      {/* Right arrow */}
      <polygon points={`${labelX + 34},${mid - 2} ${labelX + 30},${mid} ${labelX + 34},${mid + 2}`} fill="#1A7A7A" />
      {/* Right line */}
      <line x1={labelX + 30} y1={mid} x2={width} y2={mid} stroke="#1A7A7A" strokeWidth="1" style={strokeStyle} />
      {/* Right tick */}
      <line x1={width} y1={mid - tickHeight / 2} x2={width} y2={mid + tickHeight / 2} stroke="#1A7A7A" strokeWidth="1" style={strokeStyle} />
    </svg>
  );
}
```

- [ ] **Step 4: Run test and verify it passes**

Run:
```bash
cd sites/landing && pnpm vitest run src/components/drawing/dimension-line.test.tsx
```
Expected: PASS.

- [ ] **Step 5: Commit DimensionLine**

```bash
git add sites/landing/src/components/drawing/dimension-line.tsx sites/landing/src/components/drawing/dimension-line.test.tsx
git commit -m "feat: add DimensionLine drawing primitive"
```

### CrossHatch, HiddenEdge, Annotation, CenterMark, SectionCut

- [ ] **Step 6: Write failing tests for remaining 5 primitives**

```tsx
// sites/landing/src/components/drawing/cross-hatch.test.tsx
import { describe, it, expect } from "vitest";
import { render } from "@testing-library/react";
import { CrossHatch } from "./cross-hatch";

describe("CrossHatch", () => {
  it("renders an SVG with hatching lines", () => {
    const { container } = render(<CrossHatch width={120} height={60} />);
    expect(container.querySelector("svg")).toBeInTheDocument();
    expect(container.querySelectorAll("line").length).toBeGreaterThan(0);
  });

  it("renders a bounding rect", () => {
    const { container } = render(<CrossHatch width={120} height={60} />);
    expect(container.querySelector("rect")).toBeInTheDocument();
  });
});
```

```tsx
// sites/landing/src/components/drawing/hidden-edge.test.tsx
import { describe, it, expect } from "vitest";
import { render } from "@testing-library/react";
import { HiddenEdge } from "./hidden-edge";

describe("HiddenEdge", () => {
  it("renders a dashed SVG line", () => {
    const { container } = render(<HiddenEdge width={240} />);
    const line = container.querySelector("line");
    expect(line).toBeInTheDocument();
    expect(line?.getAttribute("stroke-dasharray")).toBeTruthy();
  });
});
```

```tsx
// sites/landing/src/components/drawing/annotation.test.tsx
import { describe, it, expect, vi, beforeEach } from "vitest";
import { render, screen } from "@testing-library/react";
import { Annotation } from "./annotation";

beforeEach(() => {
  vi.stubGlobal("IntersectionObserver", vi.fn(() => ({ observe: vi.fn(), disconnect: vi.fn(), unobserve: vi.fn() })));
});

describe("Annotation", () => {
  it("renders the label text", () => {
    render(<Annotation label="resolver module" />);
    expect(screen.getByText("resolver module")).toBeInTheDocument();
  });

  it("renders a circle marker", () => {
    const { container } = render(<Annotation label="test" />);
    expect(container.querySelector("circle")).toBeInTheDocument();
  });
});
```

```tsx
// sites/landing/src/components/drawing/center-mark.test.tsx
import { describe, it, expect } from "vitest";
import { render } from "@testing-library/react";
import { CenterMark } from "./center-mark";

describe("CenterMark", () => {
  it("renders crosshair lines and circle", () => {
    const { container } = render(<CenterMark size={40} />);
    expect(container.querySelectorAll("line").length).toBe(2);
    expect(container.querySelector("circle")).toBeInTheDocument();
  });
});
```

```tsx
// sites/landing/src/components/drawing/section-cut.test.tsx
import { describe, it, expect, vi, beforeEach } from "vitest";
import { render, screen } from "@testing-library/react";
import { SectionCut } from "./section-cut";

beforeEach(() => {
  vi.stubGlobal("IntersectionObserver", vi.fn(() => ({ observe: vi.fn(), disconnect: vi.fn(), unobserve: vi.fn() })));
});

describe("SectionCut", () => {
  it("renders the section label", () => {
    render(<SectionCut label="A" />);
    const labels = screen.getAllByText("A");
    expect(labels.length).toBe(2);
  });

  it("renders a dashed center line", () => {
    const { container } = render(<SectionCut label="A" />);
    const line = container.querySelector("line");
    expect(line?.getAttribute("stroke-dasharray")).toBeTruthy();
  });
});
```

- [ ] **Step 7: Run all 5 tests to verify they fail**

Run:
```bash
cd sites/landing && pnpm vitest run src/components/drawing/cross-hatch.test.tsx src/components/drawing/hidden-edge.test.tsx src/components/drawing/annotation.test.tsx src/components/drawing/center-mark.test.tsx src/components/drawing/section-cut.test.tsx
```
Expected: all FAIL.

- [ ] **Step 8: Implement CrossHatch**

```tsx
// sites/landing/src/components/drawing/cross-hatch.tsx
interface CrossHatchProps {
  /** Width of the hatched area. */
  width?: number;
  /** Height of the hatched area. */
  height?: number;
  /** Spacing between hatch lines. */
  spacing?: number;
  /** Opacity of hatch lines. */
  opacity?: number;
  className?: string;
}

/** Diagonal hatching fill pattern for section backgrounds and card accents. */
export function CrossHatch({
  width = 120,
  height = 60,
  spacing = 10,
  opacity = 0.3,
  className,
}: CrossHatchProps) {
  const lines = [];
  const count = Math.ceil((width + height) / spacing);

  for (let i = 0; i < count; i++) {
    const x = i * spacing;
    lines.push(
      <line
        key={i}
        x1={x}
        y1={0}
        x2={x - height * 0.25}
        y2={height}
        stroke="#1A7A7A"
        strokeWidth="0.5"
        strokeOpacity={opacity}
      />
    );
  }

  return (
    <svg width={width} height={height} viewBox={`0 0 ${width} ${height}`} className={className} aria-hidden="true">
      <rect x="0" y="0" width={width} height={height} fill="none" stroke="#1A7A7A" strokeWidth="1" strokeOpacity={opacity} />
      {lines}
    </svg>
  );
}
```

- [ ] **Step 9: Implement HiddenEdge**

```tsx
// sites/landing/src/components/drawing/hidden-edge.tsx
interface HiddenEdgeProps {
  /** Line width. */
  width?: number;
  /** Dash pattern. */
  dashArray?: string;
  /** Opacity. */
  opacity?: number;
  className?: string;
}

/** Dashed line for secondary separators, hidden edges, and loading states. */
export function HiddenEdge({
  width = 240,
  dashArray = "8 4",
  opacity = 0.5,
  className,
}: HiddenEdgeProps) {
  return (
    <svg width={width} height={20} viewBox={`0 0 ${width} 20`} className={className} aria-hidden="true">
      <line x1="0" y1="10" x2={width} y2="10" stroke="#1A7A7A" strokeWidth="1" strokeDasharray={dashArray} strokeOpacity={opacity} />
    </svg>
  );
}
```

- [ ] **Step 10: Implement Annotation**

```tsx
// sites/landing/src/components/drawing/annotation.tsx
"use client";

import { useDrawAnimation } from "./use-draw-animation";

interface AnnotationProps {
  /** Text label at the end of the leader line. */
  label: string;
  /** Whether to animate the drawing. */
  animate?: boolean;
  className?: string;
}

/**
 * Callout with leader line: circle marker → angled line → horizontal line → label.
 * Used for tooltips, feature callouts, and diagram labels.
 */
export function Annotation({ label, animate = false, className }: AnnotationProps) {
  const { ref, strokeStyle } = useDrawAnimation({
    pathLength: 300,
    trigger: animate ? "scroll" : "mount",
  });

  return (
    <svg ref={ref} width={200} height={50} viewBox="0 0 200 50" className={className} aria-hidden="true">
      <circle cx="16" cy="35" r="3" fill="none" stroke="#1A7A7A" strokeWidth="1" />
      <line x1="19" y1="33" x2="55" y2="12" stroke="#1A7A7A" strokeWidth="1" style={strokeStyle} />
      <line x1="55" y1="12" x2="190" y2="12" stroke="#1A7A7A" strokeWidth="1" style={strokeStyle} />
      <text x="57" y="8" fontFamily="JetBrains Mono, monospace" fontSize="10" fill="#1A7A7A">{label}</text>
    </svg>
  );
}
```

- [ ] **Step 11: Implement CenterMark**

```tsx
// sites/landing/src/components/drawing/center-mark.tsx
interface CenterMarkProps {
  /** Overall size (width and height). */
  size?: number;
  /** Opacity. */
  opacity?: number;
  className?: string;
}

/** Crosshair with circle — for graph node markers, bullet points, status indicators. */
export function CenterMark({ size = 40, opacity = 0.4, className }: CenterMarkProps) {
  const mid = size / 2;
  const r = size * 0.2;

  return (
    <svg width={size} height={size} viewBox={`0 0 ${size} ${size}`} className={className} aria-hidden="true">
      <line x1={mid} y1={size * 0.15} x2={mid} y2={size * 0.85} stroke="#1A7A7A" strokeWidth="0.5" strokeOpacity={opacity} />
      <line x1={size * 0.15} y1={mid} x2={size * 0.85} y2={mid} stroke="#1A7A7A" strokeWidth="0.5" strokeOpacity={opacity} />
      <circle cx={mid} cy={mid} r={r} fill="none" stroke="#1A7A7A" strokeWidth="0.5" strokeOpacity={opacity} />
    </svg>
  );
}
```

- [ ] **Step 12: Implement SectionCut**

```tsx
// sites/landing/src/components/drawing/section-cut.tsx
"use client";

import { useDrawAnimation } from "./use-draw-animation";

interface SectionCutProps {
  /** Section label (e.g. "A"). Shown at both ends. */
  label: string;
  /** Width of the cut line. */
  width?: number;
  /** Whether to animate the drawing. */
  animate?: boolean;
  className?: string;
}

/**
 * Querschnitt-style section cut line with labels and direction arrows at both ends.
 * Used as major page section dividers.
 */
export function SectionCut({ label, width = 240, animate = false, className }: SectionCutProps) {
  const { ref, strokeStyle } = useDrawAnimation({
    pathLength: width,
    trigger: animate ? "scroll" : "mount",
  });

  const h = 30;
  const mid = h / 2;

  return (
    <svg ref={ref} width={width} height={h} viewBox={`0 0 ${width} ${h}`} className={className} aria-hidden="true">
      <line x1="0" y1={mid} x2={width} y2={mid} stroke="#1A7A7A" strokeWidth="1.5" strokeDasharray="16 4 4 4" style={strokeStyle} />
      {/* Left label + arrow */}
      <text x="0" y={mid - 6} fontFamily="Inter, sans-serif" fontWeight="700" fontSize="11" fill="#1A7A7A">{label}</text>
      <polygon points={`6,${mid - 3} 10,${mid} 6,${mid + 3}`} fill="#1A7A7A" />
      {/* Right label + arrow */}
      <text x={width - 8} y={mid - 6} fontFamily="Inter, sans-serif" fontWeight="700" fontSize="11" fill="#1A7A7A">{label}</text>
      <polygon points={`${width - 6},${mid - 3} ${width - 10},${mid} ${width - 6},${mid + 3}`} fill="#1A7A7A" />
    </svg>
  );
}
```

- [ ] **Step 13: Run all drawing primitive tests**

Run:
```bash
cd sites/landing && pnpm vitest run src/components/drawing/
```
Expected: all PASS.

- [ ] **Step 14: Commit all drawing primitives**

```bash
git add sites/landing/src/components/drawing/
git commit -m "feat: add 6 engineering drawing primitives (DimensionLine, CrossHatch, HiddenEdge, Annotation, CenterMark, SectionCut)"
```

---

## Task 11: BlueprintGrid Composition

**Files:**
- Create: `sites/landing/src/components/drawing/blueprint-grid.tsx`
- Create: `sites/landing/src/components/drawing/blueprint-grid.test.tsx`

- [ ] **Step 1: Write failing test**

```tsx
// sites/landing/src/components/drawing/blueprint-grid.test.tsx
import { describe, it, expect, vi, beforeEach } from "vitest";
import { render, screen } from "@testing-library/react";
import { BlueprintGrid } from "./blueprint-grid";

beforeEach(() => {
  vi.stubGlobal("IntersectionObserver", vi.fn(() => ({ observe: vi.fn(), disconnect: vi.fn(), unobserve: vi.fn() })));
});

describe("BlueprintGrid", () => {
  it("renders children", () => {
    render(
      <BlueprintGrid>
        <span>content</span>
      </BlueprintGrid>
    );
    expect(screen.getByText("content")).toBeInTheDocument();
  });

  it("renders an SVG grid pattern", () => {
    const { container } = render(<BlueprintGrid><span>test</span></BlueprintGrid>);
    expect(container.querySelector("pattern")).toBeInTheDocument();
  });

  it("applies relative positioning for child overlays", () => {
    const { container } = render(<BlueprintGrid><span>test</span></BlueprintGrid>);
    const wrapper = container.firstChild as HTMLElement;
    expect(wrapper.className).toContain("relative");
  });
});
```

- [ ] **Step 2: Run test to verify it fails**

Run:
```bash
cd sites/landing && pnpm vitest run src/components/drawing/blueprint-grid.test.tsx
```
Expected: FAIL.

- [ ] **Step 3: Implement BlueprintGrid**

```tsx
// sites/landing/src/components/drawing/blueprint-grid.tsx
import { type ReactNode } from "react";

interface BlueprintGridProps {
  /** Content to overlay on the grid. */
  children: ReactNode;
  /** Grid cell size in px. */
  cellSize?: number;
  /** Grid line opacity. */
  opacity?: number;
  className?: string;
}

/**
 * Grid paper background composition — the "full intensity" engineering drawing mode.
 *
 * Renders a teal grid pattern behind children. Drawing primitives (DimensionLine,
 * Annotation, etc.) can be placed as children for a rich technical drawing feel.
 */
export function BlueprintGrid({
  children,
  cellSize = 20,
  opacity = 0.15,
  className,
}: BlueprintGridProps) {
  const patternId = `blueprint-grid-${cellSize}`;

  return (
    <div className={["relative overflow-hidden", className].filter(Boolean).join(" ")}>
      <svg className="absolute inset-0 w-full h-full pointer-events-none" aria-hidden="true">
        <defs>
          <pattern id={patternId} width={cellSize} height={cellSize} patternUnits="userSpaceOnUse">
            <line x1={cellSize} y1="0" x2={cellSize} y2={cellSize} stroke="#1A7A7A" strokeWidth="0.3" strokeOpacity={opacity} />
            <line x1="0" y1={cellSize} x2={cellSize} y2={cellSize} stroke="#1A7A7A" strokeWidth="0.3" strokeOpacity={opacity} />
          </pattern>
        </defs>
        <rect width="100%" height="100%" fill={`url(#${patternId})`} />
      </svg>
      <div className="relative z-10">{children}</div>
    </div>
  );
}
```

- [ ] **Step 4: Run test to verify it passes**

Run:
```bash
cd sites/landing && pnpm vitest run src/components/drawing/blueprint-grid.test.tsx
```
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add sites/landing/src/components/drawing/blueprint-grid.tsx sites/landing/src/components/drawing/blueprint-grid.test.tsx
git commit -m "feat: add BlueprintGrid composition for full-intensity engineering drawing mode"
```

---

## Task 12: Preview Page

**Files:**
- Create: `sites/landing/src/app/preview/page.tsx`

- [ ] **Step 1: Run all tests to confirm everything passes**

Run:
```bash
cd sites/landing && pnpm vitest run
```
Expected: all tests PASS.

- [ ] **Step 2: Create the preview/showcase page**

```tsx
// sites/landing/src/app/preview/page.tsx
import { Heading } from "@/components/ui/heading";
import { Button } from "@/components/ui/button";
import { TextInput } from "@/components/ui/text-input";
import { Select } from "@/components/ui/select";
import { Checkbox } from "@/components/ui/checkbox";
import { CodeBlock } from "@/components/ui/code-block";
import { InlineCode } from "@/components/ui/inline-code";
import { Footer } from "@/components/ui/footer";
import { DimensionLine } from "@/components/drawing/dimension-line";
import { CrossHatch } from "@/components/drawing/cross-hatch";
import { HiddenEdge } from "@/components/drawing/hidden-edge";
import { Annotation } from "@/components/drawing/annotation";
import { CenterMark } from "@/components/drawing/center-mark";
import { SectionCut } from "@/components/drawing/section-cut";
import { BlueprintGrid } from "@/components/drawing/blueprint-grid";

const footerColumns = [
  {
    title: "Product",
    links: [
      { label: "Documentation", href: "/docs" },
      { label: "Getting Started", href: "/docs/getting-started" },
      { label: "CLI Reference", href: "/docs/cli" },
    ],
  },
  {
    title: "Community",
    links: [
      { label: "GitHub", href: "https://github.com/marginallyuseful/soll" },
      { label: "Discord", href: "/discord" },
      { label: "Changelog", href: "/changelog" },
    ],
  },
];

const sampleCode = `import { defineConfig } from 'soll';

export default defineConfig({
  languages: ['typescript', 'rust'],
  base: 'main',
  // Conservative: expand to file-level on ambiguity
  fallback: 'file',
});`;

export default function PreviewPage() {
  return (
    <div className="min-h-screen bg-white">
      {/* Design Tokens */}
      <section className="max-w-default mx-auto px-8 py-24">
        <Heading level="h1" accent="GUIDE">STYLE GUIDE</Heading>
        <p className="mt-6 text-body text-neutral-800 max-w-narrow">
          Component preview for the soll style guide. All design tokens, core UI components,
          and engineering drawing primitives on one page.
        </p>
      </section>

      <SectionCut label="A" width={800} className="mx-auto block" />

      {/* Typography */}
      <section className="max-w-default mx-auto px-8 py-24">
        <Heading level="h2" accent="TYPOGRAPHY">TYPOGRAPHY</Heading>
        <div className="mt-12 space-y-8">
          <Heading level="h1" accent="ANALYSIS">STATIC IMPORT ANALYSIS</Heading>
          <Heading level="h2" accent="WORKS">HOW IT WORKS</Heading>
          <Heading level="h3">File Discovery</Heading>
          <Heading level="h4">Configuration Options</Heading>
          <p className="max-w-narrow text-body text-neutral-800">
            Soll builds a file-level import graph for your TypeScript project and uses it to
            determine exactly which tests, lint rules, and build steps are affected by your changes.
            The <a href="#">affected set calculation</a> is conservative by design.
          </p>
          <p className="text-small text-neutral-600">
            Caption style — used for secondary information, notes, and attributions.
          </p>
        </div>
      </section>

      <SectionCut label="B" width={800} className="mx-auto block" />

      {/* Buttons */}
      <section className="max-w-default mx-auto px-8 py-24">
        <Heading level="h2" accent="BUTTONS">BUTTONS</Heading>
        <div className="mt-12 space-y-8">
          <div className="flex gap-4 items-center flex-wrap">
            <Button variant="primary" size="sm">SMALL</Button>
            <Button variant="primary" size="md">MEDIUM</Button>
            <Button variant="primary" size="lg">LARGE</Button>
            <Button variant="primary" disabled>DISABLED</Button>
          </div>
          <div className="flex gap-4 items-center flex-wrap">
            <Button variant="secondary">SECONDARY</Button>
            <Button variant="ghost">GHOST</Button>
          </div>
        </div>
      </section>

      <SectionCut label="C" width={800} className="mx-auto block" />

      {/* Forms */}
      <section className="max-w-default mx-auto px-8 py-24">
        <Heading level="h2" accent="FORMS">FORMS</Heading>
        <div className="mt-12 max-w-[480px] space-y-6">
          <TextInput label="Repository URL" name="repo" placeholder="https://github.com/org/repo" />
          <TextInput label="Config Path" name="config" error="File not found. Check the path and try again." />
          <Select
            label="Language"
            name="language"
            options={[
              { value: "typescript", label: "TypeScript" },
              { value: "rust", label: "Rust" },
              { value: "kotlin", label: "Kotlin" },
              { value: "php", label: "PHP" },
            ]}
          />
          <Checkbox label="Include devDependencies in graph" name="devdeps" />
        </div>
      </section>

      <SectionCut label="D" width={800} className="mx-auto block" />

      {/* Code */}
      <section className="max-w-default mx-auto px-8 py-24">
        <Heading level="h2" accent="CODE">CODE BLOCKS</Heading>
        <div className="mt-12 max-w-wide">
          <CodeBlock code={sampleCode} language="typescript" filename="soll.config.ts" />
          <p className="mt-6 text-body text-neutral-800">
            Run <InlineCode>soll affected --changed src/index.ts</InlineCode> to see the affected set.
          </p>
        </div>
      </section>

      <SectionCut label="E" width={800} className="mx-auto block" />

      {/* Drawing Primitives */}
      <section className="max-w-default mx-auto px-8 py-24">
        <Heading level="h2" accent="DRAWING">DRAWING PRIMITIVES</Heading>
        <div className="mt-12 grid grid-cols-2 gap-12">
          <div>
            <p className="text-small text-neutral-600 mb-4 font-mono">DimensionLine</p>
            <DimensionLine label="248px" width={240} />
          </div>
          <div>
            <p className="text-small text-neutral-600 mb-4 font-mono">CrossHatch</p>
            <CrossHatch width={120} height={60} />
          </div>
          <div>
            <p className="text-small text-neutral-600 mb-4 font-mono">HiddenEdge</p>
            <HiddenEdge width={240} />
          </div>
          <div>
            <p className="text-small text-neutral-600 mb-4 font-mono">Annotation</p>
            <Annotation label="resolver module" />
          </div>
          <div>
            <p className="text-small text-neutral-600 mb-4 font-mono">CenterMark</p>
            <CenterMark size={60} />
          </div>
          <div>
            <p className="text-small text-neutral-600 mb-4 font-mono">SectionCut</p>
            <SectionCut label="F" width={240} />
          </div>
        </div>
      </section>

      <SectionCut label="G" width={800} className="mx-auto block" />

      {/* Blueprint Grid */}
      <section className="max-w-default mx-auto px-8 py-24">
        <Heading level="h2" accent="BLUEPRINT">BLUEPRINT GRID</Heading>
        <BlueprintGrid className="mt-12 p-12 min-h-[200px]">
          <Heading level="h3">Full Intensity Mode</Heading>
          <p className="text-body text-neutral-800 mt-4">
            Grid paper background with drawing primitives overlaid. For hero and decorative sections.
          </p>
          <div className="mt-8 flex gap-8 items-center">
            <DimensionLine label="320px" width={200} />
            <CenterMark size={40} />
            <Annotation label="module resolver" />
          </div>
        </BlueprintGrid>
      </section>

      {/* Footer */}
      <Footer columns={footerColumns} />
    </div>
  );
}
```

- [ ] **Step 3: Verify the dev server runs**

Run:
```bash
cd sites/landing && pnpm dev
```
Open `http://localhost:3000/preview` and visually verify all components render.

- [ ] **Step 4: Run full test suite one final time**

Run:
```bash
cd sites/landing && pnpm vitest run
```
Expected: all PASS.

- [ ] **Step 5: Commit**

```bash
git add sites/landing/src/app/preview/
git commit -m "feat: add component preview page showcasing all style guide elements"
```
