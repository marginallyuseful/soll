// sites/landing/src/components/drawing/section-cut.test.tsx
import { describe, it, expect, mock, beforeEach } from "bun:test";
import { render, screen } from "@testing-library/react";
import { SectionCut } from "./section-cut";

beforeEach(() => {
  globalThis.IntersectionObserver = mock(() => ({
    observe: mock(),
    disconnect: mock(),
    unobserve: mock(),
  })) as any;
});

describe("SectionCut", () => {
  it("renders the section label", () => {
    render(<SectionCut label="A" />);
    const labels = screen.getAllByText("A");
    expect(labels.length).toBe(2);
  });

  it("renders a dashed center line", () => {
    const { container } = render(<SectionCut label="A" />);
    const line = container.querySelector("line");
    expect(line?.getAttribute("stroke-dasharray")).toBeTruthy();
  });
});
