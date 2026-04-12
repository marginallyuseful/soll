# Brand Identity — marginallyuseful + soll

## Overview

Brand identity system for two related brands:
- **marginallyuseful** — umbrella company for developer tools
- **soll** — static import graph analyzer, first tool under marginallyuseful

The brands form a loose family: shared sensibility and type DNA, but distinct identities. marginallyuseful is warm and self-deprecating; soll is sharp and engineered.

## Brand Relationship

Loose family. Shared quality level and geometric type foundation, but each brand owns its color, mark, and personality. marginallyuseful is the subtle umbrella — present but not visually dominant. Think Hashicorp/Terraform rather than Google/Chrome.

## marginallyuseful

### Personality

Slightly self-deprecating, humble. Proficient and experienced but aware of limits. No hype, sharp thinking, attention to detail, love of craft.

### Mark

**Tilde** (`~`) — "approximately useful." A mathematical wink. Set in a serif face (Georgia as web-safe default; evaluate a refined serif with a distinctive tilde glyph for production use) to create deliberate contrast with the geometric sans wordmark.

- The tilde is always visually dominant over the wordmark
- Unicode: `~` (U+007E) for text contexts — universal support

### Color — Warm Amber

| Role       | Hex       | Usage                          |
|------------|-----------|--------------------------------|
| Primary    | `#B87A3D` | Mark, wordmark, default usage  |
| Light      | `#D4964F` | On dark backgrounds            |
| Dark       | `#8B5E2A` | On light backgrounds           |
| Background | `#FBF3E8` | Tinted surface for cards/sections |

### Typography

- **Wordmark:** DIN Medium, lowercase, normal tracking (0.3px) — conversational
- **Symbol:** Serif (Georgia), always larger than the wordmark
- **Body/UI:** DIN Regular

### Lockups

- **Horizontal:** tilde (serif, large) + wordmark (DIN medium) side by side
- **Stacked:** tilde above, wordmark below
- **Symbol only:** tilde in amber (GitHub org avatar: white tilde on amber circle)

## soll

### Personality

Speed, sharpness, edge. Precision tooling. Slight reference to German engineering culture. The name itself means "should" / "target value" in German (Soll/Ist — target vs actual).

### Mark

**Set square** (Zeichendreieck) — a right triangle referencing drafting and precision measurement. Right angle anchored at bottom-left for a grounded, stable stance. Sharp miter joins, no rounded corners.

Two rendering modes:
- **Detailed** (≥40px): gradient fill (top-left denser, fading to bottom-right) + heavy teal outline (stroke-width ~5.5 at 80px viewbox). The gradient gives depth, like light hitting the surface.
- **Simplified** (<40px): solid teal fill, no stroke. Ensures legibility at favicon/badge sizes.

Unicode: `◺` (U+25FA, LOWER LEFT TRIANGLE) for terminal/text contexts — good support in Geometric Shapes block.

### Color — Ocean Teal

| Role       | Hex       | Usage                          |
|------------|-----------|--------------------------------|
| Primary    | `#1A7A7A` | Mark, wordmark, default usage  |
| Light      | `#2DA0A0` | On dark backgrounds            |
| Dark       | `#0E5555` | On light backgrounds           |
| Background | `#E5F3F3` | Tinted surface for cards/sections |

### Typography

- **Wordmark:** DIN Bold, all-caps, wide tracking (2.5px) — commanding
- **Headings:** DIN Bold
- **Body/UI:** DIN Regular

### Lockups

- **Horizontal:** set square mark + "SOLL" wordmark side by side
- **Stacked:** set square above, wordmark below
- **Symbol only:** set square (detailed or simplified based on size)

## Shared Type System

Both brands use the DIN family (or free alternative: Inter as geometric fallback, though DIN has stronger German engineering heritage). Differentiation comes through weight, case, and tracking:

| Property  | marginallyuseful         | soll                    |
|-----------|--------------------------|-------------------------|
| Weight    | Medium (500)             | Bold (700)              |
| Case      | lowercase                | ALL-CAPS                |
| Tracking  | 0.3px (tight)            | 2.5px (wide)            |
| Tone      | conversational           | commanding              |

Exception: marginallyuseful tilde in serif — a deliberate wink of personality against the geometric system.

## Usage Contexts

### GitHub

- **Org avatar:** white tilde on amber circle (marginallyuseful)
- **Repo path:** avatar + `marginallyuseful/soll` in GitHub's standard layout
- **README header:** soll horizontal lockup (detailed mark) with tagline below

### Package Registries (npm, crates.io)

- Package icon: solid teal set square (simplified mark at registry icon sizes)
- Package names: `@soll/jest`, `soll-cli`, etc.

### CLI Output

- `◺ soll` with Unicode set square, teal for key metrics
- `~ marginallyuseful` as subtle org footer in amber
- Minimal, monospace-native — brand colors used sparingly for emphasis, not decoration

## Size Behavior Summary

| Size    | marginallyuseful tilde | soll set square                    |
|---------|------------------------|------------------------------------|
| ≥40px   | Serif tilde, full form | Gradient fill + heavy stroke       |
| <40px   | Serif tilde, full form | Solid teal fill, no stroke         |
| 16px    | Serif tilde, full form | Solid teal fill                    |

The tilde reads at all sizes. The set square simplifies to maintain legibility.

## Production Notes

- **Type licensing:** DIN requires a commercial license. Evaluate DIN 2014, DIN Next, or FF DIN. Inter is the free fallback.
- **Serif for tilde:** Georgia is the web-safe stand-in. For production, evaluate a refined serif with a distinctive tilde glyph.
- **SVG assets:** generate from the specifications above. Provide both detailed and simplified variants of the soll mark.
- **Color accessibility:** verify all primary/light/dark combinations meet WCAG AA contrast ratios against intended backgrounds.
