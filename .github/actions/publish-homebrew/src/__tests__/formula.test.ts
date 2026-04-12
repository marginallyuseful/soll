import { generateFormula, type FormulaAsset } from "../formula";

describe("generateFormula", () => {
  const assets: FormulaAsset[] = [
    {
      platform: "macos",
      arch: "arm64",
      url: "https://github.com/marginallyuseful/soll/releases/download/1/soll-darwin-arm64.tar.gz",
      sha256: "aaaa",
    },
    {
      platform: "macos",
      arch: "x64",
      url: "https://github.com/marginallyuseful/soll/releases/download/1/soll-darwin-x64.tar.gz",
      sha256: "bbbb",
    },
    {
      platform: "linux",
      arch: "x64",
      url: "https://github.com/marginallyuseful/soll/releases/download/1/soll-linux-x64-gnu.tar.gz",
      sha256: "cccc",
    },
    {
      platform: "linux",
      arch: "arm64",
      url: "https://github.com/marginallyuseful/soll/releases/download/1/soll-linux-arm64-gnu.tar.gz",
      sha256: "dddd",
    },
  ];

  it("generates valid Ruby formula", () => {
    const formula = generateFormula("soll", "1", assets);
    expect(formula).toContain('class Soll < Formula');
    expect(formula).toContain('desc "Static import graph analyzer"');
    expect(formula).toContain('version "1"');
  });

  it("includes all platform URLs and checksums", () => {
    const formula = generateFormula("soll", "1", assets);
    expect(formula).toContain("aaaa");
    expect(formula).toContain("bbbb");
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
    expect(formula).toContain('bin.install "soll"');
  });

  it("has a test block", () => {
    const formula = generateFormula("soll", "1", assets);
    expect(formula).toContain("test do");
    expect(formula).toContain("system");
  });
});
