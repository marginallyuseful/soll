import { describe, it, expect, mock } from "bun:test";
import { render, screen, fireEvent } from "@testing-library/react";
import { Button } from "./button";

describe("Button", () => {
  it("renders with default variant (primary) and size (medium)", () => {
    render(<Button>GET STARTED</Button>);
    const btn = screen.getByRole("button", { name: "GET STARTED" });
    expect(btn).toBeInTheDocument();
  });

  it("renders primary variant with teal background", () => {
    render(<Button variant="primary">TEST</Button>);
    const btn = screen.getByRole("button");
    expect(btn.className).toContain("bg-teal-primary");
  });

  it("renders secondary variant with teal border", () => {
    render(<Button variant="secondary">TEST</Button>);
    const btn = screen.getByRole("button");
    expect(btn.className).toContain("border-teal-primary");
    expect(btn.className).not.toContain("bg-teal-primary");
  });

  it("renders ghost variant without border", () => {
    render(<Button variant="ghost">TEST</Button>);
    const btn = screen.getByRole("button");
    expect(btn.className).toContain("border-transparent");
  });

  it("renders small size", () => {
    render(<Button size="sm">TEST</Button>);
    const btn = screen.getByRole("button");
    expect(btn.className).toContain("text-[12px]");
  });

  it("renders large size", () => {
    render(<Button size="lg">TEST</Button>);
    const btn = screen.getByRole("button");
    expect(btn.className).toContain("text-[16px]");
  });

  it("handles click events", () => {
    const onClick = mock();
    render(<Button onClick={onClick}>CLICK ME</Button>);
    fireEvent.click(screen.getByRole("button"));
    expect(onClick).toHaveBeenCalledTimes(1);
  });

  it("supports disabled state", () => {
    render(<Button disabled>DISABLED</Button>);
    expect(screen.getByRole("button")).toBeDisabled();
  });

  it("passes className through", () => {
    render(<Button className="extra">TEST</Button>);
    expect(screen.getByRole("button")).toHaveClass("extra");
  });
});
