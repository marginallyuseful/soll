import { describe, it, expect } from "bun:test";
import { sollTealTheme } from "./shiki-theme";

describe("sollTealTheme", () => {
  it("has required theme properties", () => {
    expect(sollTealTheme.name).toBe("soll-teal");
    expect(sollTealTheme.type).toBe("dark");
    expect(sollTealTheme.colors?.["editor.background"]).toBe("#0E1B1B");
    expect(sollTealTheme.colors?.["editor.foreground"]).toBe("#E5F3F3");
  });

  it("has token rules for all syntax roles", () => {
    const scopes = (sollTealTheme.tokenColors ?? [])
      .map((t) => (Array.isArray(t.scope) ? t.scope : [t.scope]))
      .flat();
    expect(scopes).toContain("keyword");
    expect(scopes).toContain("string");
    expect(scopes).toContain("comment");
    expect(scopes).toContain("entity.name.function");
    expect(scopes).toContain("entity.name.type");
    expect(scopes).toContain("constant.numeric");
    expect(scopes).toContain("punctuation");
  });
});
