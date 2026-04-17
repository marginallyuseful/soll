import { describe, it, expect, mock } from "bun:test";
import { render, screen, fireEvent } from "@testing-library/react";
import { TextInput } from "./text-input";

describe("TextInput", () => {
  it("renders with label", () => {
    render(<TextInput label="Repository URL" name="repo" />);
    expect(screen.getByLabelText("Repository URL")).toBeInTheDocument();
  });

  it("renders placeholder", () => {
    render(<TextInput label="URL" name="url" placeholder="https://..." />);
    expect(screen.getByPlaceholderText("https://...")).toBeInTheDocument();
  });

  it("shows error message", () => {
    render(<TextInput label="Path" name="path" error="File not found." />);
    expect(screen.getByText("File not found.")).toBeInTheDocument();
  });

  it("calls onChange", () => {
    const onChange = mock();
    render(<TextInput label="Name" name="name" onChange={onChange} />);
    fireEvent.change(screen.getByLabelText("Name"), { target: { value: "test" } });
    expect(onChange).toHaveBeenCalled();
  });

  it("supports disabled state", () => {
    render(<TextInput label="Disabled" name="d" disabled />);
    expect(screen.getByLabelText("Disabled")).toBeDisabled();
  });
});
