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
      <line
        x1="0"
        y1={mid - tickHeight / 2}
        x2="0"
        y2={mid + tickHeight / 2}
        stroke="#1A7A7A"
        strokeWidth="1"
        style={strokeStyle}
      />
      {/* Left line */}
      <line
        x1="0"
        y1={mid}
        x2={labelX - 30}
        y2={mid}
        stroke="#1A7A7A"
        strokeWidth="1"
        style={strokeStyle}
      />
      {/* Left arrow */}
      <polygon
        points={`${labelX - 34},${mid - 2} ${labelX - 30},${mid} ${labelX - 34},${mid + 2}`}
        fill="#1A7A7A"
      />
      {/* Label */}
      <text
        x={labelX}
        y={mid + 4}
        textAnchor="middle"
        fontFamily="JetBrains Mono, monospace"
        fontSize="10"
        fill="#1A7A7A"
      >
        {label}
      </text>
      {/* Right arrow */}
      <polygon
        points={`${labelX + 34},${mid - 2} ${labelX + 30},${mid} ${labelX + 34},${mid + 2}`}
        fill="#1A7A7A"
      />
      {/* Right line */}
      <line
        x1={labelX + 30}
        y1={mid}
        x2={width}
        y2={mid}
        stroke="#1A7A7A"
        strokeWidth="1"
        style={strokeStyle}
      />
      {/* Right tick */}
      <line
        x1={width}
        y1={mid - tickHeight / 2}
        x2={width}
        y2={mid + tickHeight / 2}
        stroke="#1A7A7A"
        strokeWidth="1"
        style={strokeStyle}
      />
    </svg>
  );
}
