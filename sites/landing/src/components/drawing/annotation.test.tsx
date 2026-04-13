// sites/landing/src/components/drawing/annotation.test.tsx
import { describe, it, expect, vi, beforeEach } from "vitest";
import { render, screen } from "@testing-library/react";
import { Annotation } from "./annotation";

beforeEach(() => {
  vi.stubGlobal("IntersectionObserver", vi.fn(() => ({ observe: vi.fn(), disconnect: vi.fn(), unobserve: vi.fn() })));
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
