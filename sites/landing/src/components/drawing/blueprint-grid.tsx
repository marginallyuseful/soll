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
            <line
              x1={cellSize}
              y1="0"
              x2={cellSize}
              y2={cellSize}
              stroke="#1A7A7A"
              strokeWidth="0.3"
              strokeOpacity={opacity}
            />
            <line
              x1="0"
              y1={cellSize}
              x2={cellSize}
              y2={cellSize}
              stroke="#1A7A7A"
              strokeWidth="0.3"
              strokeOpacity={opacity}
            />
          </pattern>
        </defs>
        <rect width="100%" height="100%" fill={`url(#${patternId})`} />
      </svg>
      <div className="relative z-10">{children}</div>
    </div>
  );
}
