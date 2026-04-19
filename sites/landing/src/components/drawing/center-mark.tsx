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
    <svg
      width={size}
      height={size}
      viewBox={`0 0 ${size} ${size}`}
      className={className}
      aria-hidden="true"
    >
      <line
        x1={mid}
        y1={size * 0.15}
        x2={mid}
        y2={size * 0.85}
        stroke="#1A7A7A"
        strokeWidth="0.5"
        strokeOpacity={opacity}
      />
      <line
        x1={size * 0.15}
        y1={mid}
        x2={size * 0.85}
        y2={mid}
        stroke="#1A7A7A"
        strokeWidth="0.5"
        strokeOpacity={opacity}
      />
      <circle
        cx={mid}
        cy={mid}
        r={r}
        fill="none"
        stroke="#1A7A7A"
        strokeWidth="0.5"
        strokeOpacity={opacity}
      />
    </svg>
  );
}
