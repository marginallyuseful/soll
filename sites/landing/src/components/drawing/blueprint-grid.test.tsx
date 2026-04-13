// sites/landing/src/components/drawing/blueprint-grid.test.tsx
import { describe, it, expect, vi, beforeEach } from "vitest";
import { render, screen } from "@testing-library/react";
import { BlueprintGrid } from "./blueprint-grid";

beforeEach(() => {
  vi.stubGlobal("IntersectionObserver", vi.fn(() => ({ observe: vi.fn(), disconnect: vi.fn(), unobserve: vi.fn() })));
});

describe("BlueprintGrid", () => {
  it("renders children", () => {
    render(
      <BlueprintGrid>
        <span>content</span>
      </BlueprintGrid>
    );
    expect(screen.getByText("content")).toBeInTheDocument();
  });

  it("renders an SVG grid pattern", () => {
    const { container } = render(<BlueprintGrid><span>test</span></BlueprintGrid>);
    expect(container.querySelector("pattern")).toBeInTheDocument();
  });

  it("applies relative positioning for child overlays", () => {
    const { container } = render(<BlueprintGrid><span>test</span></BlueprintGrid>);
    const wrapper = container.firstChild as HTMLElement;
    expect(wrapper.className).toContain("relative");
  });
});
