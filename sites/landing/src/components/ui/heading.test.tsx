import { describe, it, expect } from "bun:test";
import { render, screen } from "@testing-library/react";
import { Heading } from "./heading";

describe("Heading", () => {
  it("renders an h1 element with correct text", () => {
    render(<Heading level="h1">STATIC IMPORT ANALYSIS</Heading>);
    const el = screen.getByRole("heading", { level: 1 });
    expect(el).toBeInTheDocument();
    expect(el).toHaveTextContent("STATIC IMPORT ANALYSIS");
  });

  it("renders an h2 element", () => {
    render(<Heading level="h2">HOW IT WORKS</Heading>);
    expect(screen.getByRole("heading", { level: 2 })).toBeInTheDocument();
  });

  it("renders h3 and h4 without accent support", () => {
    render(<Heading level="h3">File Discovery</Heading>);
    expect(screen.getByRole("heading", { level: 3 })).toBeInTheDocument();
  });

  it("wraps accented word in a span for SVG overlay", () => {
    const { container } = render(
      <Heading level="h1" accent="ANALYSIS">
        STATIC IMPORT ANALYSIS
      </Heading>,
    );
    const accentSpan = container.querySelector("[data-accent]");
    expect(accentSpan).toBeInTheDocument();
    expect(accentSpan).toHaveTextContent("ANALYSIS");
  });

  it("renders without accent when prop is omitted", () => {
    const { container } = render(<Heading level="h1">PLAIN HEADING</Heading>);
    expect(container.querySelector("[data-accent]")).not.toBeInTheDocument();
  });

  it("passes className through", () => {
    render(
      <Heading level="h1" className="custom-class">
        TEST
      </Heading>,
    );
    expect(screen.getByRole("heading", { level: 1 })).toHaveClass("custom-class");
  });
});
