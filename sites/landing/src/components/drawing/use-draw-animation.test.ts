// sites/landing/src/components/drawing/use-draw-animation.test.ts
import { describe, it, expect, mock, beforeEach } from "bun:test";
import { renderHook, act } from "@testing-library/react";
import { useDrawAnimation } from "./use-draw-animation";

beforeEach(() => {
  // Mock IntersectionObserver
  const observe = mock();
  const disconnect = mock();
  globalThis.IntersectionObserver = mock(() => ({ observe, disconnect, unobserve: mock() })) as any;
});

describe("useDrawAnimation", () => {
  it("returns a ref and isVisible flag", () => {
    const { result } = renderHook(() => useDrawAnimation());
    expect(result.current.ref).toBeDefined();
    expect(result.current.isVisible).toBe(false);
  });

  it("returns isVisible true when trigger is manual", () => {
    const { result } = renderHook(() => useDrawAnimation({ trigger: "mount" }));
    expect(result.current.isVisible).toBe(true);
  });

  it("provides stroke style props for animation", () => {
    const { result } = renderHook(() => useDrawAnimation({ pathLength: 500, duration: 1000 }));
    const style = result.current.strokeStyle;
    expect(style.strokeDasharray).toBe(500);
    expect(style.strokeDashoffset).toBe(500);
    expect(style.transition).toContain("1000ms");
  });

  it("provides animated stroke style when visible", () => {
    const { result } = renderHook(() =>
      useDrawAnimation({ pathLength: 500, duration: 1000, trigger: "mount" }),
    );
    const style = result.current.strokeStyle;
    expect(style.strokeDashoffset).toBe(0);
  });
});
