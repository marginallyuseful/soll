import { describe, it, expect, mock } from "bun:test";
import { render, screen, fireEvent } from "@testing-library/react";
import { Checkbox } from "./checkbox";

describe("Checkbox", () => {
  it("renders with label text", () => {
    render(<Checkbox label="Include devDependencies" name="devdeps" />);
    expect(screen.getByText("Include devDependencies")).toBeInTheDocument();
  });

  it("renders as a checkbox role", () => {
    render(<Checkbox label="Test" name="test" />);
    expect(screen.getByRole("checkbox")).toBeInTheDocument();
  });

  it("toggles on click", () => {
    const onChange = mock();
    render(<Checkbox label="Test" name="test" onCheckedChange={onChange} />);
    fireEvent.click(screen.getByRole("checkbox"));
    expect(onChange).toHaveBeenCalledWith(true);
  });

  it("supports controlled checked state", () => {
    render(<Checkbox label="Checked" name="c" checked />);
    expect(screen.getByRole("checkbox")).toHaveAttribute("data-state", "checked");
  });
});
