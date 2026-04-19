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
    <svg
      ref={ref}
      width={200}
      height={50}
      viewBox="0 0 200 50"
      className={className}
      aria-hidden="true"
    >
      <circle cx="16" cy="35" r="3" fill="none" stroke="#1A7A7A" strokeWidth="1" />
      <line x1="19" y1="33" x2="55" y2="12" stroke="#1A7A7A" strokeWidth="1" style={strokeStyle} />
      <line x1="55" y1="12" x2="190" y2="12" stroke="#1A7A7A" strokeWidth="1" style={strokeStyle} />
      <text x="57" y="8" fontFamily="JetBrains Mono, monospace" fontSize="10" fill="#1A7A7A">
        {label}
      </text>
    </svg>
  );
}
