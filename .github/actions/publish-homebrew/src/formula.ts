/** A release asset for one platform/arch combination. */
export interface FormulaAsset {
  platform: "macos" | "linux";
  arch: "arm64" | "x64";
  url: string;
  sha256: string;
}

/**
 * Generate a Homebrew formula for the Soll CLI binary.
 *
 * The formula uses platform-specific `url` and `sha256` blocks to install
 * the correct prebuilt binary for the user's OS and architecture.
 */
export function generateFormula(
  name: string,
  version: string,
  assets: FormulaAsset[],
): string {
  const className = name.charAt(0).toUpperCase() + name.slice(1);

  const macosArm64 = assets.find(
    (a) => a.platform === "macos" && a.arch === "arm64",
  );
  const macosX64 = assets.find(
    (a) => a.platform === "macos" && a.arch === "x64",
  );
  const linuxX64 = assets.find(
    (a) => a.platform === "linux" && a.arch === "x64",
  );
  const linuxArm64 = assets.find(
    (a) => a.platform === "linux" && a.arch === "arm64",
  );

  return `class ${className} < Formula
  desc "Static import graph analyzer"
  homepage "https://github.com/marginallyuseful/soll"
  version "${version}"
  license :cannot_represent

  on_macos do
    if Hardware::CPU.arm?
      url "${macosArm64?.url}"
      sha256 "${macosArm64?.sha256}"
    end
    if Hardware::CPU.intel?
      url "${macosX64?.url}"
      sha256 "${macosX64?.sha256}"
    end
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
    bin.install "${name}"
  end

  test do
    system "#{bin}/${name}", "--help"
  end
end
`;
}
