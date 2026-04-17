// sites/landing/src/components/drawing/center-mark.test.tsx
import { describe, it, expect } from "bun:test";
import { render } from "@testing-library/react";
import { CenterMark } from "./center-mark";

describe("CenterMark", () => {
  it("renders crosshair lines and circle", () => {
    const { container } = render(<CenterMark size={40} />);
    expect(container.querySelectorAll("line").length).toBe(2);
    expect(container.querySelector("circle")).toBeInTheDocument();
  });
});
