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
      />,
    );
  }

  return (
    <svg
      width={width}
      height={height}
      viewBox={`0 0 ${width} ${height}`}
      className={className}
      aria-hidden="true"
    >
      <rect
        x="0"
        y="0"
        width={width}
        height={height}
        fill="none"
        stroke="#1A7A7A"
        strokeWidth="1"
        strokeOpacity={opacity}
      />
      {lines}
    </svg>
  );
}
