import { describe, it, expect } from "bun:test";
import { render, screen } from "@testing-library/react";
import { Select } from "./select";

describe("Select", () => {
  const options = [
    { value: "ts", label: "TypeScript" },
    { value: "rust", label: "Rust" },
    { value: "kotlin", label: "Kotlin" },
  ];

  it("renders with label", () => {
    render(<Select label="Language" name="lang" options={options} />);
    expect(screen.getByText("Language")).toBeInTheDocument();
  });

  it("renders a trigger button", () => {
    render(<Select label="Language" name="lang" options={options} />);
    expect(screen.getByRole("combobox")).toBeInTheDocument();
  });

  it("shows placeholder text", () => {
    render(<Select label="Language" name="lang" options={options} placeholder="Select..." />);
    expect(screen.getByText("Select...")).toBeInTheDocument();
  });
});
