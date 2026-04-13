// sites/landing/src/components/drawing/section-cut.test.tsx
import { describe, it, expect, vi, beforeEach } from "vitest";
import { render, screen } from "@testing-library/react";
import { SectionCut } from "./section-cut";

beforeEach(() => {
  vi.stubGlobal("IntersectionObserver", vi.fn(() => ({ observe: vi.fn(), disconnect: vi.fn(), unobserve: vi.fn() })));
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
