"use client";

import { useRef, useState, useEffect, type CSSProperties, type RefObject } from "react";

interface DrawAnimationOptions {
  /** Total SVG path length for stroke-dasharray. Default 1000. */
  pathLength?: number;
  /** Animation duration in ms. Default 800. */
  duration?: number;
  /** Stagger delay in ms (for sequencing multiple elements). Default 0. */
  delay?: number;
  /** When to trigger: "scroll" uses IntersectionObserver, "mount" triggers immediately. Default "scroll". */
  trigger?: "scroll" | "mount";
  /** Easing function. Default "linear" for mechanical precision feel. */
  easing?: string;
}

interface DrawAnimationResult {
  /** Ref to attach to the SVG container element. */
  ref: RefObject<SVGSVGElement | null>;
  /** Whether the element is in view (or triggered). */
  isVisible: boolean;
  /** CSS properties to spread onto SVG path/line elements for the animation. */
  strokeStyle: CSSProperties;
}

/**
 * Hook for animating SVG drawing primitives with a "ruler-drawn" effect.
 *
 * Uses stroke-dasharray/stroke-dashoffset to reveal SVG paths progressively.
 * Triggered by IntersectionObserver (scroll into view) or immediately on mount.
 */
export function useDrawAnimation(options: DrawAnimationOptions = {}): DrawAnimationResult {
  const {
    pathLength = 1000,
    duration = 800,
    delay = 0,
    trigger = "scroll",
    easing = "linear",
  } = options;

  const ref = useRef<SVGSVGElement>(null);
  const [isVisible, setIsVisible] = useState(trigger === "mount");

  useEffect(() => {
    if (trigger === "mount") {
      setIsVisible(true);
      return;
    }

    const el = ref.current;
    if (!el) return;

    const observer = new IntersectionObserver(
      ([entry]) => {
        if (entry.isIntersecting) {
          setIsVisible(true);
          observer.disconnect();
        }
      },
      { threshold: 0.1 },
    );

    observer.observe(el);
    return () => observer.disconnect();
  }, [trigger]);

  const strokeStyle: CSSProperties = {
    strokeDasharray: pathLength,
    strokeDashoffset: isVisible ? 0 : pathLength,
    transition: `stroke-dashoffset ${duration}ms ${easing} ${delay}ms`,
  };

  return { ref, isVisible, strokeStyle };
}
