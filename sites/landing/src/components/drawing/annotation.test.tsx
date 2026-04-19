// sites/landing/src/components/drawing/annotation.test.tsx
import { describe, it, expect, mock, beforeEach } from "bun:test";
import { render, screen } from "@testing-library/react";
import { Annotation } from "./annotation";

beforeEach(() => {
  globalThis.IntersectionObserver = mock(() => ({
    observe: mock(),
    disconnect: mock(),
    unobserve: mock(),
  })) as any;
});

describe("Annotation", () => {
  it("renders the label text", () => {
    render(<Annotation label="resolver module" />);
    expect(screen.getByText("resolver module")).toBeInTheDocument();
  });

  it("renders a circle marker", () => {
    const { container } = render(<Annotation label="test" />);
    expect(container.querySelector("circle")).toBeInTheDocument();
  });
});
