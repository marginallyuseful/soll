import { describe, it, expect } from "bun:test";
import { parseFormulaName, parseReleaseTag } from "../lib/parse";

describe("parseFormulaName", () => {
  it("parses soll-pr-N", () => {
    expect(parseFormulaName("soll-pr-123", "soll-pr-")).toEqual({ prNumber: 123 });
  });

  it("rejects names without the prefix", () => {
    expect(parseFormulaName("soll", "soll-pr-")).toBeNull();
    expect(parseFormulaName("foo-pr-1", "soll-pr-")).toBeNull();
  });

  it("rejects names with non-digit suffix", () => {
    expect(parseFormulaName("soll-pr-abc", "soll-pr-")).toBeNull();
    expect(parseFormulaName("soll-pr-1a", "soll-pr-")).toBeNull();
  });
});

describe("parseReleaseTag", () => {
  it("parses pr-N-<sha>", () => {
    expect(parseReleaseTag("pr-12-deadbeef", "pr-")).toEqual({
      prNumber: 12,
      shortSha: "deadbeef",
    });
  });

  it("rejects tags missing the SHA suffix", () => {
    expect(parseReleaseTag("pr-12", "pr-")).toBeNull();
    expect(parseReleaseTag("pr-12-", "pr-")).toBeNull();
  });

  it("rejects non-hex SHAs", () => {
    expect(parseReleaseTag("pr-12-zzzzzzzz", "pr-")).toBeNull();
  });

  it("rejects tags without the prefix", () => {
    expect(parseReleaseTag("v0.1.0", "pr-")).toBeNull();
    expect(parseReleaseTag("12-deadbeef", "pr-")).toBeNull();
  });
});
