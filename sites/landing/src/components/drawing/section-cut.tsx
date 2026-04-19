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
    <svg
      ref={ref}
      width={width}
      height={h}
      viewBox={`0 0 ${width} ${h}`}
      className={className}
      aria-hidden="true"
    >
      <line
        x1="0"
        y1={mid}
        x2={width}
        y2={mid}
        stroke="#1A7A7A"
        strokeWidth="1.5"
        strokeDasharray="16 4 4 4"
        style={strokeStyle}
      />
      {/* Left label + arrow */}
      <text
        x="0"
        y={mid - 6}
        fontFamily="Inter, sans-serif"
        fontWeight="700"
        fontSize="11"
        fill="#1A7A7A"
      >
        {label}
      </text>
      <polygon points={`6,${mid - 3} 10,${mid} 6,${mid + 3}`} fill="#1A7A7A" />
      {/* Right label + arrow */}
      <text
        x={width - 8}
        y={mid - 6}
        fontFamily="Inter, sans-serif"
        fontWeight="700"
        fontSize="11"
        fill="#1A7A7A"
      >
        {label}
      </text>
      <polygon
        points={`${width - 6},${mid - 3} ${width - 10},${mid} ${width - 6},${mid + 3}`}
        fill="#1A7A7A"
      />
    </svg>
  );
}
