/** A release asset for one platform/arch combination. */
export interface FormulaAsset {
  platform: "macos" | "linux";
  arch: "arm64" | "x64";
  url: string;
  sha256: string;
  /** Local file path to upload (used by publish action, not in formula). */
  localPath?: string;
}

/** Options for {@link generateFormula} (object form). */
export interface GenerateFormulaOptions {
  /** Formula name on disk and on the tap (`Formula/<name>.rb`). */
  name: string;
  /** Binary installed onto PATH. Defaults to `name`. */
  binName?: string;
  /** Version string embedded in the formula. */
  version: string;
  /** One-line description override. */
  desc?: string;
  /** Optional caveats text rendered as a `caveats do ... end` block. */
  caveats?: string;
  /** Per-platform release assets. */
  assets: FormulaAsset[];
}

/**
 * Convert a Homebrew formula name to its Ruby class name.
 *
 * Mirrors `Homebrew::Formulary.class_s`: capitalize the first letter, then
 * uppercase any letter or digit that follows `-`, `_`, `.`, or whitespace.
 * Examples: `soll` → `Soll`, `soll-pr-123` → `SollPr123`, `foo_bar.baz` →
 * `FooBarBaz`.
 *
 * Why: each preview formula needs a unique, valid Ruby class name derived
 * deterministically from its file name so Homebrew can load it.
 */
export function formulaClassName(name: string): string {
  if (name.length === 0) return "";
  const head = name[0]!.toUpperCase() + name.slice(1);
  return head.replace(/[-_.\s]([a-zA-Z0-9])/g, (_match, ch) => String(ch).toUpperCase());
}

const DEFAULT_DESC = "Static import graph analyzer";

/**
 * Generate a Homebrew formula for a Soll CLI binary.
 *
 * The formula uses platform-specific `url` and `sha256` blocks to install
 * the correct prebuilt binary for the user's OS and architecture. Both call
 * shapes are supported:
 *
 *   generateFormula("soll", "1.2.3", assets)
 *   generateFormula({ name: "soll-pr-123", binName: "soll-pr-123", version: "...", assets })
 *
 * The positional form is preserved for the production publish path; the
 * options form is used by the preview tap publish path where the formula
 * name and binary name diverge from `soll`.
 */
export function generateFormula(
  nameOrOptions: string | GenerateFormulaOptions,
  version?: string,
  assets?: FormulaAsset[],
): string {
  const opts: GenerateFormulaOptions =
    typeof nameOrOptions === "string"
      ? { name: nameOrOptions, version: version ?? "", assets: assets ?? [] }
      : nameOrOptions;

  const name = opts.name;
  const binName = opts.binName ?? name;
  const className = formulaClassName(name);
  const desc = opts.desc ?? DEFAULT_DESC;

  const macosArm64 = opts.assets.find((a) => a.platform === "macos" && a.arch === "arm64");
  const linuxX64 = opts.assets.find((a) => a.platform === "linux" && a.arch === "x64");
  const linuxArm64 = opts.assets.find((a) => a.platform === "linux" && a.arch === "arm64");

  const caveatsBlock = opts.caveats
    ? `\n  def caveats\n    <<~EOS\n${opts.caveats
        .split("\n")
        .map((line) => `      ${line}`)
        .join("\n")}\n    EOS\n  end\n`
    : "";

  return `class ${className} < Formula
  desc "${desc}"
  homepage "https://github.com/marginallyuseful/soll"
  version "${opts.version}"
  license :cannot_represent

  on_macos do
    url "${macosArm64?.url}"
    sha256 "${macosArm64?.sha256}"
  end

  on_linux do
    if Hardware::CPU.arm?
      url "${linuxArm64?.url}"
      sha256 "${linuxArm64?.sha256}"
    end
    if Hardware::CPU.intel?
      url "${linuxX64?.url}"
      sha256 "${linuxX64?.sha256}"
    end
  end

  def install
    bin.install Dir.glob("*").first => "${binName}"
  end
${caveatsBlock}
  test do
    system "#{bin}/${binName}", "--help"
  end
end
`;
}
