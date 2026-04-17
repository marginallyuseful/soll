// sites/landing/src/components/drawing/hidden-edge.test.tsx
import { describe, it, expect } from "bun:test";
import { render } from "@testing-library/react";
import { HiddenEdge } from "./hidden-edge";

describe("HiddenEdge", () => {
  it("renders a dashed SVG line", () => {
    const { container } = render(<HiddenEdge width={240} />);
    const line = container.querySelector("line");
    expect(line).toBeInTheDocument();
    expect(line?.getAttribute("stroke-dasharray")).toBeTruthy();
  });
});
