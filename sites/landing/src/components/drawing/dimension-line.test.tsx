// sites/landing/src/components/drawing/dimension-line.test.tsx
import { describe, it, expect, mock, beforeEach } from "bun:test";
import { render, screen } from "@testing-library/react";
import { DimensionLine } from "./dimension-line";

beforeEach(() => {
  globalThis.IntersectionObserver = mock(() => ({
    observe: mock(),
    disconnect: mock(),
    unobserve: mock(),
  })) as any;
});

describe("DimensionLine", () => {
  it("renders an SVG element", () => {
    const { container } = render(<DimensionLine label="248px" width={240} />);
    expect(container.querySelector("svg")).toBeInTheDocument();
  });

  it("displays the measurement label", () => {
    render(<DimensionLine label="248px" width={240} />);
    expect(screen.getByText("248px")).toBeInTheDocument();
  });

  it("renders arrow markers", () => {
    const { container } = render(<DimensionLine label="100px" width={200} />);
    const polygons = container.querySelectorAll("polygon");
    expect(polygons.length).toBe(2);
  });
});
