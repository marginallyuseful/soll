import { type ReactNode } from "react";

type HeadingLevel = "h1" | "h2" | "h3" | "h4";

interface HeadingProps {
  /** Which HTML heading element to render. */
  level: HeadingLevel;
  /** Word in children to accent with textmarker SVG. Only supported on h1/h2. */
  accent?: string;
  className?: string;
  children: ReactNode;
}

const levelStyles: Record<HeadingLevel, string> = {
  h1: "font-display text-h1 uppercase tracking-h1 text-neutral-950",
  h2: "font-display text-h2 uppercase tracking-h2 text-neutral-950",
  h3: "font-display text-h3 uppercase tracking-h3 text-neutral-800",
  h4: "font-display text-h4 tracking-h4 text-neutral-800",
};

/**
 * Heading component with optional textmarker accent on a specific word.
 *
 * The accent prop highlights a word with an SVG marker overlay (h1/h2 only).
 * The accented word stays inline on the same baseline.
 */
export function Heading({ level, accent, className, children }: HeadingProps) {
  const Tag = level;
  const style = levelStyles[level];

  const content = accent && (level === "h1" || level === "h2")
    ? wrapAccentedWord(children, accent)
    : children;

  return (
    <Tag className={[style, className].filter(Boolean).join(" ")}>
      {content}
    </Tag>
  );
}

function wrapAccentedWord(children: ReactNode, accent: string): ReactNode {
  if (typeof children !== "string") return children;

  const index = children.indexOf(accent);
  if (index === -1) return children;

  const before = children.slice(0, index);
  const after = children.slice(index + accent.length);

  return (
    <>
      {before}
      <span data-accent="" className="relative inline-block">
        <TextmarkerSvg />
        {accent}
      </span>
      {after}
    </>
  );
}

function TextmarkerSvg() {
  return (
    <svg
      className="absolute inset-0 w-full h-full pointer-events-none"
      preserveAspectRatio="none"
      viewBox="0 0 200 55"
      xmlns="http://www.w3.org/2000/svg"
      aria-hidden="true"
    >
      <path
        d="M15,-2 L0,57 L25,-2 L10,57 L35,-2 L20,57 L45,-2 L30,57 L55,-2 L40,57 L65,-2 L50,57 L75,-2 L60,57 L85,-2 L70,57 L95,-2 L80,57 L105,-2 L90,57 L115,-2 L100,57 L125,-2 L110,57 L135,-2 L120,57 L145,-2 L130,57 L155,-2 L140,57 L165,-2 L150,57 L175,-2 L160,57 L185,-2 L170,57 L195,-2 L180,57 L205,-2 L190,57"
        stroke="#1A7A7A"
        strokeWidth="10"
        strokeOpacity="0.07"
        strokeLinecap="round"
        strokeLinejoin="round"
        fill="none"
      />
    </svg>
  );
}
