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
    <svg
      width={width}
      height={20}
      viewBox={`0 0 ${width} 20`}
      className={className}
      aria-hidden="true"
    >
      <line
        x1="0"
        y1="10"
        x2={width}
        y2="10"
        stroke="#1A7A7A"
        strokeWidth="1"
        strokeDasharray={dashArray}
        strokeOpacity={opacity}
      />
    </svg>
  );
}
