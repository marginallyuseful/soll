"use client";

import { useRef, useEffect, useState } from "react";

// ────────────────────────────────────────────
// Graph data — a simplified import graph
// ────────────────────────────────────────────

interface GraphNode {
  x: number;
  y: number;
  affected: boolean;
  changed: boolean;
  label?: string;
}

interface GraphEdge {
  from: number;
  to: number;
  affected: boolean;
}

/** Nodes in an 800×480 coordinate space. */
const NODES: GraphNode[] = [
  // Changed file (center-upper area)
  { x: 400, y: 195, affected: true, changed: true, label: "resolver.ts" },
  // Directly affected
  { x: 305, y: 130, affected: true, changed: false, label: "builder.ts" },
  { x: 500, y: 140, affected: true, changed: false, label: "resolver.test.ts" },
  // Unaffected — scattered across the canvas
  { x: 105, y: 90, affected: false, changed: false },
  { x: 50, y: 150, affected: false, changed: false },
  { x: 160, y: 170, affected: false, changed: false },
  { x: 625, y: 95, affected: false, changed: false },
  { x: 695, y: 170, affected: false, changed: false },
  { x: 745, y: 255, affected: false, changed: false },
  { x: 565, y: 305, affected: false, changed: false },
  { x: 645, y: 350, affected: false, changed: false },
  { x: 225, y: 395, affected: false, changed: false },
  { x: 350, y: 365, affected: false, changed: false },
  { x: 460, y: 370, affected: false, changed: false },
  { x: 335, y: 435, affected: false, changed: false },
  { x: 155, y: 305, affected: false, changed: false },
  { x: 705, y: 60, affected: false, changed: false },
  { x: 530, y: 435, affected: false, changed: false },
  { x: 265, y: 440, affected: false, changed: false },
  { x: 195, y: 345, affected: false, changed: false },
];

const EDGES: GraphEdge[] = [
  // Affected subgraph
  { from: 1, to: 0, affected: true },
  { from: 2, to: 0, affected: true },
  // Unaffected subgraphs
  { from: 3, to: 4, affected: false },
  { from: 3, to: 5, affected: false },
  { from: 6, to: 7, affected: false },
  { from: 7, to: 8, affected: false },
  { from: 9, to: 6, affected: false },
  { from: 9, to: 10, affected: false },
  { from: 10, to: 7, affected: false },
  { from: 13, to: 9, affected: false },
  { from: 13, to: 14, affected: false },
  { from: 14, to: 11, affected: false },
  { from: 14, to: 12, affected: false },
  { from: 15, to: 3, affected: false },
  { from: 15, to: 13, affected: false },
  { from: 16, to: 6, affected: false },
  { from: 17, to: 13, affected: false },
  { from: 18, to: 12, affected: false },
  { from: 19, to: 12, affected: false },
  { from: 19, to: 5, affected: false },
];

/** Tiny decorative dots for texture. */
const BG_DOTS = [
  { x: 28, y: 55 },
  { x: 78, y: 315 },
  { x: 138, y: 425 },
  { x: 248, y: 48 },
  { x: 298, y: 248 },
  { x: 418, y: 78 },
  { x: 498, y: 295 },
  { x: 578, y: 418 },
  { x: 668, y: 425 },
  { x: 748, y: 138 },
  { x: 768, y: 378 },
  { x: 38, y: 218 },
  { x: 178, y: 78 },
  { x: 338, y: 148 },
  { x: 468, y: 258 },
  { x: 558, y: 158 },
  { x: 638, y: 238 },
  { x: 378, y: 308 },
  { x: 518, y: 98 },
  { x: 98, y: 258 },
];

/** Annotation leader lines for Phase 4. */
const ANNOTATIONS: { nodeIndex: number; dx: number; dy: number; len: number }[] = [
  { nodeIndex: 0, dx: 12, dy: -10, len: 85 },
  { nodeIndex: 1, dx: -12, dy: -10, len: -90 },
  { nodeIndex: 2, dx: 12, dy: -10, len: 95 },
];

// ────────────────────────────────────────────
// Utilities
// ────────────────────────────────────────────

function clamp(v: number, lo: number, hi: number) {
  return Math.max(lo, Math.min(hi, v));
}

function lerp(a: number, b: number, t: number) {
  return a + (b - a) * clamp(t, 0, 1);
}

// ────────────────────────────────────────────
// Visual state helpers — driven by scroll progress (0→1)
// ────────────────────────────────────────────

function nodeColor(node: GraphNode, p: number): string {
  // Phase 1 (0–0.25): only changed node teal, rest dark
  if (p < 0.25) {
    return node.changed ? "#2DA0A0" : "#333";
  }
  // Phase 2 (0.25–0.5): affected nodes light up
  if (p < 0.5) {
    if (node.changed) return "#2DA0A0";
    if (node.affected) {
      const ripple = clamp((p - 0.25) / 0.25, 0, 1);
      const threshold = node === NODES[1] ? 0.15 : 0.45;
      return ripple > threshold ? "#2DA0A0" : "#333";
    }
    return "#333";
  }
  // Phase 3 (0.5–0.75): everything goes red
  if (p < 0.75) {
    const t = clamp((p - 0.5) / 0.12, 0, 1);
    if (t < 0.5) return node.affected ? "#2DA0A0" : "#333";
    return "#DC2626";
  }
  // Phase 4 (0.75–1.0): affected teal, rest dim
  const t = clamp((p - 0.75) / 0.12, 0, 1);
  if (node.affected) return t > 0.3 ? "#2DA0A0" : "#DC2626";
  return t > 0.3 ? "#1a1a1a" : "#DC2626";
}

function nodeOpacity(node: GraphNode, p: number): number {
  if (p < 0.25) {
    return node.changed ? 1 : 0.35;
  }
  if (p < 0.5) {
    if (node.changed) return 1;
    if (node.affected) {
      const ripple = clamp((p - 0.25) / 0.25, 0, 1);
      const threshold = node === NODES[1] ? 0.15 : 0.45;
      return ripple > threshold ? 1 : 0.35;
    }
    return 0.35;
  }
  if (p < 0.75) {
    return lerp(0.35, 0.85, clamp((p - 0.5) / 0.12, 0, 1));
  }
  // Phase 4
  if (node.affected) return 1;
  return lerp(0.85, 0.08, clamp((p - 0.75) / 0.12, 0, 1));
}

function nodeRadius(node: GraphNode): number {
  if (node.changed) return 7;
  if (node.affected) return 5.5;
  return 3;
}

function edgeColor(edge: GraphEdge, p: number): string {
  if (p < 0.5) {
    return edge.affected && p >= 0.25 ? "#2DA0A0" : "#333";
  }
  if (p < 0.75) {
    const t = clamp((p - 0.5) / 0.12, 0, 1);
    return t > 0.5 ? "#DC2626" : (edge.affected ? "#2DA0A0" : "#333");
  }
  const t = clamp((p - 0.75) / 0.12, 0, 1);
  if (edge.affected) return t > 0.3 ? "#2DA0A0" : "#DC2626";
  return t > 0.3 ? "#1a1a1a" : "#DC2626";
}

function edgeOpacity(edge: GraphEdge, p: number): number {
  if (p < 0.25) return 0.12;
  if (p < 0.5) {
    if (edge.affected) return lerp(0.12, 0.7, clamp((p - 0.25) / 0.25, 0, 1));
    return 0.12;
  }
  if (p < 0.75) return lerp(0.12, 0.5, clamp((p - 0.5) / 0.12, 0, 1));
  if (edge.affected) return 0.7;
  return lerp(0.5, 0, clamp((p - 0.75) / 0.12, 0, 1));
}

// Text overlay opacities — each phase fades in then out
function textOpacity(p: number, start: number, end: number): number {
  const fadeIn = clamp((p - start) / 0.04, 0, 1);
  const fadeOut = clamp(1 - (p - (end - 0.06)) / 0.06, 0, 1);
  return Math.min(fadeIn, fadeOut);
}

// ────────────────────────────────────────────
// Component
// ────────────────────────────────────────────

/**
 * Scroll-driven 4-act narrative visualizing what soll does.
 *
 * Acts:
 * 1. "You change one file" — a single node highlights in the graph
 * 2. "Change ripples through" — affected nodes light up, ripple rings expand
 * 3. "Without scoping" — all nodes turn red (chaos, run everything)
 * 4. "With soll" — only affected nodes stay teal, rest fade (precision)
 *
 * Uses a sticky container over 400vh of scroll space.
 */
export function ScrollNarrative() {
  const containerRef = useRef<HTMLDivElement>(null);
  const [progress, setProgress] = useState(0);

  useEffect(() => {
    let ticking = false;

    function onScroll() {
      if (ticking) return;
      ticking = true;
      requestAnimationFrame(() => {
        const el = containerRef.current;
        if (!el) {
          ticking = false;
          return;
        }
        const rect = el.getBoundingClientRect();
        const scrollable = el.offsetHeight - window.innerHeight;
        setProgress(clamp(-rect.top / Math.max(1, scrollable), 0, 1));
        ticking = false;
      });
    }

    window.addEventListener("scroll", onScroll, { passive: true });
    onScroll();
    return () => window.removeEventListener("scroll", onScroll);
  }, []);

  const p = progress;
  const rippleT = clamp((p - 0.25) / 0.25, 0, 1);
  const graphFade = clamp(p / 0.06, 0, 1);
  const annotationFade = clamp((p - 0.82) / 0.08, 0, 1);

  // Animated stat counters
  const chaosFiles = Math.round(lerp(3, 847, clamp((p - 0.52) / 0.12, 0, 1)));
  const chaosTests = Math.round(lerp(12, 2341, clamp((p - 0.52) / 0.12, 0, 1)));
  const precisionFiles = Math.round(lerp(847, 3, clamp((p - 0.77) / 0.08, 0, 1)));
  const precisionTests = Math.round(lerp(2341, 12, clamp((p - 0.77) / 0.08, 0, 1)));

  return (
    <section
      ref={containerRef}
      className="relative"
      style={{ height: "400vh" }}
    >
      <div className="sticky top-0 h-screen flex flex-col bg-neutral-950 overflow-hidden">
        {/* Graph visualization */}
        <div
          className="flex-1 flex items-center justify-center px-6 pt-6"
          style={{ opacity: graphFade }}
        >
          <svg
            viewBox="0 0 800 480"
            className="w-full max-w-wide h-auto"
            style={{ maxHeight: "55vh" }}
            aria-hidden="true"
          >
            {/* Subtle blueprint grid */}
            <defs>
              <pattern
                id="narrative-grid"
                width="20"
                height="20"
                patternUnits="userSpaceOnUse"
              >
                <line
                  x1="20"
                  y1="0"
                  x2="20"
                  y2="20"
                  stroke="#1A7A7A"
                  strokeWidth="0.2"
                  opacity="0.06"
                />
                <line
                  x1="0"
                  y1="20"
                  x2="20"
                  y2="20"
                  stroke="#1A7A7A"
                  strokeWidth="0.2"
                  opacity="0.06"
                />
              </pattern>
            </defs>
            <rect width="800" height="480" fill="url(#narrative-grid)" />

            {/* Background texture dots */}
            {BG_DOTS.map((dot, i) => (
              <circle
                key={`bg-${i}`}
                cx={dot.x}
                cy={dot.y}
                r={1.5}
                fill="#333"
                opacity={0.12}
              />
            ))}

            {/* Edges */}
            {EDGES.map((edge, i) => (
              <line
                key={`e-${i}`}
                x1={NODES[edge.from].x}
                y1={NODES[edge.from].y}
                x2={NODES[edge.to].x}
                y2={NODES[edge.to].y}
                stroke={edgeColor(edge, p)}
                strokeWidth={edge.affected && p >= 0.3 ? 1.5 : 0.5}
                opacity={edgeOpacity(edge, p)}
              />
            ))}

            {/* Ripple rings — Phase 2 */}
            {p >= 0.25 && p < 0.55 && (
              <>
                <circle
                  cx={NODES[0].x}
                  cy={NODES[0].y}
                  r={rippleT * 110}
                  fill="none"
                  stroke="#2DA0A0"
                  strokeWidth="0.5"
                  opacity={Math.max(0, 0.35 * (1 - rippleT))}
                />
                <circle
                  cx={NODES[0].x}
                  cy={NODES[0].y}
                  r={rippleT * 170}
                  fill="none"
                  stroke="#2DA0A0"
                  strokeWidth="0.3"
                  opacity={Math.max(0, 0.2 * (1 - rippleT))}
                />
              </>
            )}

            {/* Nodes */}
            {NODES.map((node, i) => (
              <circle
                key={`n-${i}`}
                cx={node.x}
                cy={node.y}
                r={nodeRadius(node)}
                fill={nodeColor(node, p)}
                opacity={nodeOpacity(node, p)}
              />
            ))}

            {/* Phase 1 pulse ring on changed node */}
            {p < 0.28 && (
              <circle
                cx={NODES[0].x}
                cy={NODES[0].y}
                r="12"
                fill="none"
                stroke="#2DA0A0"
                strokeWidth="1"
                opacity={0.25 * clamp(p / 0.05, 0, 1)}
              >
                <animate
                  attributeName="r"
                  from="8"
                  to="24"
                  dur="2s"
                  repeatCount="indefinite"
                />
                <animate
                  attributeName="opacity"
                  from="0.35"
                  to="0"
                  dur="2s"
                  repeatCount="indefinite"
                />
              </circle>
            )}

            {/* Phase 4 annotations — leader lines + labels */}
            {p >= 0.78 &&
              ANNOTATIONS.map((ann) => {
                const node = NODES[ann.nodeIndex];
                const x1 = node.x + ann.dx;
                const y1 = node.y + ann.dy;
                const x2 = x1 + (ann.len > 0 ? 18 : -18);
                const y2 = y1 - 15;
                const x3 = x2 + ann.len;
                const textX = ann.len > 0 ? x2 + 2 : x2 + ann.len + 2;
                return (
                  <g key={`ann-${ann.nodeIndex}`} opacity={annotationFade}>
                    <line
                      x1={x1}
                      y1={y1}
                      x2={x2}
                      y2={y2}
                      stroke="#2DA0A0"
                      strokeWidth="0.5"
                    />
                    <line
                      x1={x2}
                      y1={y2}
                      x2={x3}
                      y2={y2}
                      stroke="#2DA0A0"
                      strokeWidth="0.5"
                    />
                    <text
                      x={textX}
                      y={y2 - 4}
                      fontSize="9"
                      fontFamily="JetBrains Mono, monospace"
                      fill="#2DA0A0"
                    >
                      {node.label}
                    </text>
                  </g>
                );
              })}
          </svg>
        </div>

        {/* Narrative text overlays */}
        <div className="relative h-[30vh] min-h-[160px] flex items-start justify-center px-6">
          {/* Phase 1 — You change one file */}
          <div
            className="absolute inset-x-0 top-0 flex flex-col items-center pt-4 px-6"
            style={{ opacity: textOpacity(p, 0, 0.25) }}
          >
            <h2 className="font-display text-h2 md:text-h1 uppercase tracking-h2 md:tracking-h1 text-teal-light text-center">
              You Change One File
            </h2>
            <p className="mt-2 font-mono text-small text-neutral-400">
              src/resolver.ts
            </p>
          </div>

          {/* Phase 2 — Change ripples through */}
          <div
            className="absolute inset-x-0 top-0 flex flex-col items-center pt-4 px-6"
            style={{ opacity: textOpacity(p, 0.25, 0.5) }}
          >
            <h2 className="font-display text-h2 md:text-h1 uppercase tracking-h2 md:tracking-h1 text-teal-light text-center">
              Change Ripples Through
            </h2>
            <p className="mt-2 text-body text-neutral-400 text-center">
              Every importer is transitively affected
            </p>
          </div>

          {/* Phase 3 — Without scoping */}
          <div
            className="absolute inset-x-0 top-0 flex flex-col items-center pt-4 px-6"
            style={{ opacity: textOpacity(p, 0.5, 0.75) }}
          >
            <h2 className="font-display text-h2 md:text-h1 uppercase tracking-h2 md:tracking-h1 text-[#DC2626] text-center">
              Without Scoping
            </h2>
            <p className="mt-3 font-display text-h3 md:text-h2 uppercase tracking-h3 md:tracking-h2 text-neutral-400 text-center">
              {chaosFiles.toLocaleString()} files &middot;{" "}
              {chaosTests.toLocaleString()} tests &middot; 45 min
            </p>
          </div>

          {/* Phase 4 — With soll */}
          <div
            className="absolute inset-x-0 top-0 flex flex-col items-center pt-4 px-6"
            style={{ opacity: textOpacity(p, 0.75, 1.01) }}
          >
            <h2 className="font-display text-h2 md:text-h1 uppercase tracking-h2 md:tracking-h1 text-teal-light text-center">
              With Soll
            </h2>
            <p className="mt-3 font-display text-h3 md:text-h2 uppercase tracking-h3 md:tracking-h2 text-teal-light text-center">
              {precisionFiles} files &middot; {precisionTests} tests &middot; 45
              sec
            </p>
          </div>
        </div>
      </div>
    </section>
  );
}
