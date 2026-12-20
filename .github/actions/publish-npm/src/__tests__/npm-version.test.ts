import { describe, it, expect } from "bun:test";
import { supportsTrustedPublishing } from "../npm-version";

describe("supportsTrustedPublishing", () => {
  it("accepts the minimum version", () => {
    expect(supportsTrustedPublishing("11.5.1")).toBe(true);
  });

  it("compares minor versions as numbers", () => {
    expect(supportsTrustedPublishing("11.10.0")).toBe(true);
  });

  it("rejects an older major version", () => {
    expect(supportsTrustedPublishing("10.9.2")).toBe(false);
  });

  it("accepts a newer major version", () => {
    expect(supportsTrustedPublishing("12.0.0")).toBe(true);
  });

  it("rejects an older patch version", () => {
    expect(supportsTrustedPublishing("11.5.0")).toBe(false);
  });

  it("rejects an older minor version", () => {
    expect(supportsTrustedPublishing("11.4.9")).toBe(false);
  });

  it("rejects a pre-release of the minimum version", () => {
    expect(supportsTrustedPublishing("11.5.1-pre.1")).toBe(false);
  });

  it("accepts a pre-release of a newer version", () => {
    expect(supportsTrustedPublishing("11.6.0-pre.1")).toBe(true);
  });

  it("ignores build metadata", () => {
    expect(supportsTrustedPublishing("11.5.1+build.7")).toBe(true);
  });

  it("ignores surrounding whitespace", () => {
    expect(supportsTrustedPublishing("11.6.2\n")).toBe(true);
  });

  it("rejects text that is not a version", () => {
    expect(supportsTrustedPublishing("")).toBe(false);
    expect(supportsTrustedPublishing("latest")).toBe(false);
    expect(supportsTrustedPublishing("11.5")).toBe(false);
  });
});
