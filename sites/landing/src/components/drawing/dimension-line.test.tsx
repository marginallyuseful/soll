// sites/landing/src/components/drawing/dimension-line.test.tsx
import { describe, it, expect, vi, beforeEach } from "vitest";
import { render, screen } from "@testing-library/react";
import { DimensionLine } from "./dimension-line";

beforeEach(() => {
  vi.stubGlobal("IntersectionObserver", vi.fn(() => ({ observe: vi.fn(), disconnect: vi.fn(), unobserve: vi.fn() })));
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
