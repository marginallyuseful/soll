import { describe, it, expect } from "bun:test";
import { generateFormula, formulaClassName, type FormulaAsset } from "../formula";

const assets: FormulaAsset[] = [
  {
    platform: "macos",
    arch: "arm64",
    url: "https://github.com/marginallyuseful/homebrew-tap/releases/download/1/soll-macos-arm64",
    sha256: "aaaa",
  },
  {
    platform: "linux",
    arch: "x64",
    url: "https://github.com/marginallyuseful/homebrew-tap/releases/download/1/soll-linux-x64",
    sha256: "cccc",
  },
  {
    platform: "linux",
    arch: "arm64",
    url: "https://github.com/marginallyuseful/homebrew-tap/releases/download/1/soll-linux-arm64",
    sha256: "dddd",
  },
];

describe("formulaClassName", () => {
  it("capitalizes simple names", () => {
    expect(formulaClassName("soll")).toBe("Soll");
  });

  it("uppercases chars after - / _ / . / whitespace", () => {
    expect(formulaClassName("soll-pr-123")).toBe("SollPr123");
    expect(formulaClassName("foo_bar.baz")).toBe("FooBarBaz");
    expect(formulaClassName("hello world")).toBe("HelloWorld");
  });

  it("handles empty strings", () => {
    expect(formulaClassName("")).toBe("");
  });
});

describe("generateFormula (positional, production path)", () => {
  it("generates valid Ruby formula", () => {
    const formula = generateFormula("soll", "1", assets);
    expect(formula).toContain("class Soll < Formula");
    expect(formula).toContain('desc "Static import graph analyzer"');
    expect(formula).toContain('version "1"');
  });

  it("includes all platform URLs and checksums", () => {
    const formula = generateFormula("soll", "1", assets);
    expect(formula).toContain("aaaa");
    expect(formula).toContain("cccc");
    expect(formula).toContain("dddd");
  });

  it("uses platform-specific blocks", () => {
    const formula = generateFormula("soll", "1", assets);
    expect(formula).toContain("on_macos");
    expect(formula).toContain("on_linux");
    expect(formula).toContain("Hardware::CPU.arm?");
    expect(formula).toContain("Hardware::CPU.intel?");
  });

  it("installs binary to bin", () => {
    const formula = generateFormula("soll", "1", assets);
    expect(formula).toContain('bin.install Dir.glob("*").first => "soll"');
  });

  it("has a test block", () => {
    const formula = generateFormula("soll", "1", assets);
    expect(formula).toContain("test do");
    expect(formula).toContain("system");
  });

  it("does not emit a caveats block when none provided", () => {
    const formula = generateFormula("soll", "1", assets);
    expect(formula).not.toContain("def caveats");
  });
});

describe("generateFormula (options, preview path)", () => {
  it("uses derived class name and custom binary name", () => {
    const formula = generateFormula({
      name: "soll-pr-123",
      binName: "soll-pr-123",
      version: "0.0.0-pr.123.abc12345",
      assets,
    });
    expect(formula).toContain("class SollPr123 < Formula");
    expect(formula).toContain('bin.install Dir.glob("*").first => "soll-pr-123"');
    expect(formula).toContain('system "#{bin}/soll-pr-123", "--help"');
    expect(formula).toContain('version "0.0.0-pr.123.abc12345"');
  });

  it("falls back to formula name as bin name", () => {
    const formula = generateFormula({
      name: "soll-pr-7",
      version: "v",
      assets,
    });
    expect(formula).toContain('bin.install Dir.glob("*").first => "soll-pr-7"');
  });

  it("emits caveats block when provided", () => {
    const formula = generateFormula({
      name: "soll-pr-9",
      version: "v",
      assets,
      caveats: "Experimental build from PR #9.\nDo not use in production.",
    });
    expect(formula).toContain("def caveats");
    expect(formula).toContain("    <<~EOS");
    expect(formula).toContain("      Experimental build from PR #9.");
    expect(formula).toContain("      Do not use in production.");
    expect(formula).toContain("    EOS");
  });

  it("supports custom desc", () => {
    const formula = generateFormula({
      name: "soll-pr-11",
      version: "v",
      assets,
      desc: "Soll preview build (PR #11) — experimental",
    });
    expect(formula).toContain('desc "Soll preview build (PR #11) — experimental"');
  });
});
