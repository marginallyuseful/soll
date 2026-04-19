import { describe, it, expect } from "bun:test";
import { render, screen } from "@testing-library/react";
import { Footer } from "./footer";

const navColumns = [
  {
    title: "Product",
    links: [
      { label: "Documentation", href: "/docs" },
      { label: "Getting Started", href: "/docs/getting-started" },
    ],
  },
  {
    title: "Community",
    links: [
      { label: "GitHub", href: "https://github.com/marginallyuseful/soll" },
      { label: "Discord", href: "/discord" },
    ],
  },
];

describe("Footer", () => {
  it("renders the soll wordmark", () => {
    render(<Footer columns={navColumns} />);
    expect(screen.getByText(/SOLL/)).toBeInTheDocument();
  });

  it("renders nav column titles", () => {
    render(<Footer columns={navColumns} />);
    expect(screen.getByText("Product")).toBeInTheDocument();
    expect(screen.getByText("Community")).toBeInTheDocument();
  });

  it("renders nav links", () => {
    render(<Footer columns={navColumns} />);
    expect(screen.getByRole("link", { name: "Documentation" })).toHaveAttribute("href", "/docs");
    expect(screen.getByRole("link", { name: "GitHub" })).toHaveAttribute(
      "href",
      "https://github.com/marginallyuseful/soll",
    );
  });

  it("renders copyright", () => {
    render(<Footer columns={navColumns} />);
    expect(screen.getByText(/marginallyuseful/)).toBeInTheDocument();
  });

  it("renders the dimension-line separator", () => {
    const { container } = render(<Footer columns={navColumns} />);
    const svg = container.querySelector("footer svg");
    expect(svg).toBeInTheDocument();
  });
});
