# Style Guide & Component Library — Design Spec

## Overview

A style guide and component library for soll's landing page and documentation site. Lives as a well-organized component directory within the site project (not a separate package), documented via Storybook or similar.

This is the **foundation pass**: design tokens, core components, and the engineering drawing visual language. Hero animations (pebble-on-water sequence, scroll-driven narrative) and interactive visuals are a follow-up.

## Technology Stack

- **Landing page:** Next.js (App Router)
- **Docs site:** Fumadocs (Next.js-based, MDX, custom component injection)
- **Styling:** Tailwind CSS with custom theme config for all design tokens
- **Primitives:** Radix UI for accessible interactive components (buttons, form inputs, dialogs)
- **Animations:** CSS/SVG for structural drawing animations, Canvas/WebGL for cinematic pieces (future)
- **Syntax highlighting:** Shiki with a custom monochromatic teal theme

The landing page and docs site are separate apps. The component library is co-located in the landing page project. The docs site (Fumadocs) does not import these components directly — it gets themed to match via shared design tokens (CSS custom properties / Tailwind config) and can use MDX component overrides for elements like code blocks that need the same treatment.

## Section 1: Design Tokens

### Color — Ocean Teal (soll brand only)

| Token | Hex | Usage |
|-------|-----|-------|
| `teal-primary` | `#1A7A7A` | Mark, wordmark, default interactive elements |
| `teal-light` | `#2DA0A0` | On dark backgrounds, hover states |
| `teal-dark` | `#0E5555` | On light backgrounds, pressed states |
| `teal-surface` | `#E5F3F3` | Tinted surface for cards, code inline backgrounds |

### Neutrals

| Token | Hex | Usage |
|-------|-----|-------|
| `neutral-950` | `#111111` | Primary text, dark backgrounds |
| `neutral-800` | `#333333` | Secondary text |
| `neutral-600` | `#666666` | Tertiary text, labels |
| `neutral-400` | `#999999` | Placeholder text, muted |
| `neutral-200` | `#E5E5E5` | Borders, dividers |
| `neutral-50` | `#F5F5F5` | Subtle backgrounds |

### Semantic / UI States

| Token | Hex | Usage |
|-------|-----|-------|
| `error` | `#DC2626` | Error borders, messages |
| `success` | `#16A34A` | Success indicators |
| `warning` | `#CA8A04` | Warning messages |
| `info` | `#2563EB` | Informational highlights |

### Typography

DIN family as primary (commercial license required). Inter as free fallback. JetBrains Mono for code.

| Level | Size | Weight | Case | Tracking | Line Height |
|-------|------|--------|------|----------|-------------|
| Display | 48px | Bold (700) | Uppercase | 2.5px | 1.1 |
| H1 | 36px | Bold (700) | Uppercase | 2px | 1.2 |
| H2 | 28px | Bold (700) | Uppercase | 1.5px | 1.3 |
| H3 | 22px | Bold (700) | Uppercase | 1px | 1.4 |
| H4 | 18px | Bold (700) | Mixed | 0.5px | 1.4 |
| Body | 16px | Regular (400) | Mixed | normal | 1.6 |
| Small | 14px | Regular (400) | Mixed | normal | 1.5 |
| Code | 14px | Regular (400) | As-is | normal | 1.6 |

Font families:
- `font-display`: `['DIN Bold', 'Inter', 'sans-serif']`
- `font-body`: `['DIN Regular', 'Inter', 'sans-serif']`
- `font-mono`: `['JetBrains Mono', 'Fira Code', 'monospace']`

### Spacing

4px base unit, Tailwind-compatible scale: 4, 8, 12, 16, 24, 32, 48, 64, 96px.

### Layout

No prescriptive column grid. Tailwind grid/flex utilities handle all layouts.

**Breakpoints** (Tailwind defaults):
- `sm`: 640px
- `md`: 768px
- `lg`: 1024px
- `xl`: 1280px

**Container widths:**
- `narrow`: 680px — prose, blog posts, long-form text
- `default`: 1080px — general content, feature sections, cards
- `wide`: 1280px — code blocks, diagrams, wide tables

**Section rhythm:**
- Major sections: 96px gap (desktop), 64px (mobile)
- Sub-sections: 48px gap

### Syntax Highlighting Theme (Shiki)

Monochromatic teal theme, dark base.

| Role | Color |
|------|-------|
| Background | `#0E1B1B` (dark teal-tinted) |
| Default text | `#E5F3F3` |
| Keywords | `#2DA0A0` |
| Strings | `#4DC9C9` |
| Comments | `#4A6B6B` |
| Functions/methods | `#E5F3F3` (bold) |
| Types/classes | `#7DD3D3` |
| Numbers/constants | `#99E0E0` |
| Operators/punctuation | `#6B9999` |

Light variant for inline code: teal surface background (`#E5F3F3`) with teal primary text (`#1A7A7A`).

### Token Implementation

All tokens defined in `tailwind.config.ts` as theme extensions:

```ts
// tailwind.config.ts (excerpt)
colors: {
  teal: { primary: '#1A7A7A', light: '#2DA0A0', dark: '#0E5555', surface: '#E5F3F3' },
  neutral: { 50: '#F5F5F5', 200: '#E5E5E5', 400: '#999', 600: '#666', 800: '#333', 950: '#111' },
},
fontFamily: {
  display: ['DIN Bold', 'Inter', 'sans-serif'],
  body: ['DIN Regular', 'Inter', 'sans-serif'],
  mono: ['JetBrains Mono', 'Fira Code', 'monospace'],
},
maxWidth: {
  narrow: '680px',
  default: '1080px',
  wide: '1280px',
}
```

## Section 2: Core Components

### Headlines

H1–H2: uppercase, wide tracking, DIN Bold / Inter Bold. H3–H4: mixed case. H3/H4 have no decorative accent.

**Heading emphasis:** A textmarker-style SVG accent behind a key word in H1/H2. The effect is a continuous stroke of slightly angled, bold lines at low opacity — like a marker dragged across the word in a single swinging motion. Left-leaning strokes, connected on a single path. Animatable via `stroke-dasharray`/`stroke-dashoffset` so the scribble appears to draw itself.

Component API: `<Heading level="h1" accent="ANALYSIS">STATIC IMPORT ANALYSIS</Heading>` — the `accent` prop specifies which word gets the marker treatment. The accented word stays inline on the same baseline as the rest of the heading.

The exact stroke density, angle, and opacity need tuning during implementation. Design direction is established; precise calibration is visual.

### Paragraphs & Prose

Body text at 16px, Inter Regular, 1.6 line-height. Optimized for the `narrow` container (680px). Links in teal primary with underline on hover (2px underline-offset). Caption/secondary text at 14px in neutral-600.

### Buttons

Radix-based. Three variants, three sizes.

**Variants:**
- **Primary:** filled teal background, white text, 2px teal border
- **Secondary:** transparent background, teal text, 2px teal border. Hover: teal surface fill
- **Ghost:** transparent background, teal text, no border. Hover: underline

**Sizes:** small (6/16px padding, 12px text), medium (10/24px padding, 14px text), large (14/32px padding, 16px text)

**Shared traits:** 1px border-radius (sharp, not rounded). Uppercase label. Bold weight. 1px letter-spacing.

**States:** hover (darker shade), disabled (grayed, 60% opacity, `not-allowed` cursor), focus ring in teal.

### Form Inputs

Radix-based. Sharp corners (1px radius).

**States:**
- **Default:** 1px neutral-200 border, body text
- **Focused:** 2px teal border, label turns teal, 3px teal bar on left edge (dimension-line indicator)
- **Error:** 2px error border, label turns error red, error message below in 13px
- **Disabled:** reduced opacity

**Labels:** 12px, uppercase, bold, 1px tracking (mirroring the heading style at small scale).

**Elements:** text input, select (custom dropdown arrow), checkbox (teal fill when checked, sharp corners).

### Code Blocks

Shiki-powered with the custom teal theme.

**Block code:**
- Dark teal-tinted background (`#0E1B1B`)
- Filename tab: dimension-line accent (vertical tick + horizontal rule + filename in JetBrains Mono)
- Line numbers in muted teal (`#4A6B6B`)
- Copy button: "COPY" label in muted teal, top-right
- 1px border-radius

**Inline code:** teal surface background, teal primary text, 1px border-radius, JetBrains Mono 14px.

### Footer

Dark background (neutral-950, `#111`).

**Structure:**
- Dimension-line separator spanning full width at top (vertical ticks at each end, horizontal rule between)
- Left: soll lockup (set square + "SOLL" wordmark in teal-light)
- Right: nav columns with uppercase labels (12px, bold) and link items (14px, neutral-400)
- Bottom center: copyright line in neutral-600 (12px), referencing marginallyuseful

## Section 3: Engineering Drawing Visual Language

A library of SVG-based React components that render technical drawing elements. These compose onto any UI element to add the engineering/drafting aesthetic.

### Drawing Primitives

| Component | Description | Usage |
|-----------|-------------|-------|
| `<DimensionLine>` | Measurement annotation with arrows and value label | Section separators, spacing callouts |
| `<CrossHatch>` | Diagonal hatching fill pattern | Section backgrounds, card accents, empty states |
| `<HiddenEdge>` | Dashed line (hidden-edge convention) | Secondary separators, loading states |
| `<Annotation>` | Callout with leader line (circle → angled line → horizontal line → label) | Tooltips, feature callouts, diagram labels |
| `<CenterMark>` | Crosshair with circle | Graph node markers, bullet points, status indicators |
| `<SectionCut>` | Querschnitt-style section cut line with label and arrows | Major page section dividers |

### Two Intensity Levels

**Full (hero/decorative):**
- Blueprint grid paper background (SVG pattern, thin teal lines)
- Dimension lines with measurements
- Cross-hatching fills
- Annotations with leader lines
- Multiple overlapping primitives creating a rich technical drawing feel

**Subtle (functional UI):**
- Corner registration marks on cards (tiny L-shaped teal marks at corners)
- Dashed separators instead of solid rules
- Sharp 1px border-radius on all elements
- Teal accent colors on interaction states
- Same visual vocabulary, much quieter

### Animation

All SVG drawing primitives support a "ruler-drawn" animation mode:
- Lines appear segment by segment via CSS `stroke-dasharray` / `stroke-dashoffset` animation
- Triggered by IntersectionObserver (scroll into view) or on mount
- Configurable duration and stagger delay between elements
- Easing: linear for the "mechanical precision" feel, or slight ease-out for the final segment

### Composition API

```tsx
// Full intensity — hero section
<BlueprintGrid animate>
  <DimensionLine label="248px" />
  <Annotation target="resolver" label="module resolver" />
</BlueprintGrid>

// Subtle — functional card
<Card corners="registration">...</Card>
```

## Future Work (Not in This Scope)

These are documented for context but explicitly out of scope for this pass:

1. **Hero animation:** Scroll-driven pebble-on-water narrative (single pebble → ripples → chaos → matrix static). Canvas/WebGL implementation.
2. **Konstruktionszeichnung illustrations:** Full technical drawing compositions for feature sections.
3. **Interactive elements:** Animated graph visualizations, live affected-set demos.
4. **Dark mode:** Full dark mode token set and component variants.
5. **Storybook setup:** Component documentation and visual regression testing.
6. **Fumadocs theme:** Applying the design tokens and components to the docs site.
