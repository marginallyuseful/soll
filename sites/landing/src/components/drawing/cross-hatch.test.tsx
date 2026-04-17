// sites/landing/src/components/drawing/cross-hatch.test.tsx
import { describe, it, expect } from "bun:test";
import { render } from "@testing-library/react";
import { CrossHatch } from "./cross-hatch";

describe("CrossHatch", () => {
  it("renders an SVG with hatching lines", () => {
    const { container } = render(<CrossHatch width={120} height={60} />);
    expect(container.querySelector("svg")).toBeInTheDocument();
    expect(container.querySelectorAll("line").length).toBeGreaterThan(0);
  });

  it("renders a bounding rect", () => {
    const { container } = render(<CrossHatch width={120} height={60} />);
    expect(container.querySelector("rect")).toBeInTheDocument();
  });
});
