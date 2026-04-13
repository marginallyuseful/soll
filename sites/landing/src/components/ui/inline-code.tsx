import { type ReactNode } from "react";

interface InlineCodeProps {
  children: ReactNode;
  className?: string;
}

/** Inline code span with teal surface background and monospace font. */
export function InlineCode({ children, className }: InlineCodeProps) {
  return (
    <code
      className={[
        "font-mono text-code text-teal-primary bg-teal-surface px-1.5 py-0.5 rounded-sharp",
        className,
      ]
        .filter(Boolean)
        .join(" ")}
    >
      {children}
    </code>
  );
}
