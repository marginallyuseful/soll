import { describe, it, expect } from "bun:test";
import { render, screen } from "@testing-library/react";
import { CodeBlock } from "./code-block";
import { InlineCode } from "./inline-code";

describe("CodeBlock", () => {
  it("renders code content", () => {
    render(<CodeBlock code='const x = 1;' language="typescript" />);
    expect(screen.getByRole("code")).toBeInTheDocument();
  });

  it("shows filename when provided", () => {
    render(<CodeBlock code='const x = 1;' language="typescript" filename="index.ts" />);
    expect(screen.getByText("index.ts")).toBeInTheDocument();
  });

  it("shows copy button", () => {
    render(<CodeBlock code='const x = 1;' language="typescript" />);
    expect(screen.getByRole("button", { name: /copy/i })).toBeInTheDocument();
  });
});

describe("InlineCode", () => {
  it("renders code element with text", () => {
    render(<InlineCode>soll affected</InlineCode>);
    expect(screen.getByText("soll affected")).toBeInTheDocument();
    expect(screen.getByText("soll affected").tagName).toBe("CODE");
  });
});
