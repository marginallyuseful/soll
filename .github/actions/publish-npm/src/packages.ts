/** Product kind: "native" for Node.js bindings, "cli" for standalone binary. */
export type ProductKind = "native" | "cli";

/**
 * Repository field of every generated package.
 * npm checks it against the repository that runs the workflow when it creates provenance.
 */
const REPOSITORY = {
  type: "git",
  url: "git+https://github.com/marginallyuseful/soll.git",
};

/** Platform target metadata for npm package.json generation. */
export interface PlatformTarget {
  /** Platform name used in package name and .node filename (e.g., "darwin-arm64"). */
  name: string;
  /** npm `os` field value. */
  os: string;
  /** npm `cpu` field value. */
  cpu: string;
  /** npm `libc` field value — only set for Linux targets. */
  libc?: string;
}

/** All supported platform targets. */
export const PLATFORM_TARGETS: PlatformTarget[] = [
  { name: "darwin-arm64", os: "darwin", cpu: "arm64" },
  { name: "linux-x64-gnu", os: "linux", cpu: "x64", libc: "glibc" },
  { name: "linux-arm64-gnu", os: "linux", cpu: "arm64", libc: "glibc" },
];

/**
 * Generate a package.json for a single platform-specific npm package.
 *
 * For "native" kind, each platform package contains exactly one prebuilt `.node` binary.
 * For "cli" kind, each platform package contains the raw `soll` binary.
 * npm uses the `os`, `cpu`, and `libc` fields to install only the matching package.
 */
export function generatePlatformPackageJson(
  scope: string,
  baseName: string,
  version: string,
  target: PlatformTarget,
  kind: ProductKind = "native",
): Record<string, unknown> {
  const file = kind === "cli" ? "soll" : `${baseName}.${target.name}.node`;
  const pkg: Record<string, unknown> = {
    name: `${scope}/${baseName}-${target.name}`,
    version,
    os: [target.os],
    cpu: [target.cpu],
    main: file,
    files: [file],
    license: "LicenseRef-Proprietary",
    repository: REPOSITORY,
  };
  if (target.libc) {
    pkg.libc = [target.libc];
  }
  return pkg;
}

/**
 * Generate the root package.json for the main package (native or CLI).
 *
 * The root package declares all platform packages as `optionalDependencies`.
 * npm installs only the one matching the user's platform/arch/libc.
 *
 * For "native" kind, the root package exposes `main`/`types` pointing to the JS/TS bindings.
 * For "cli" kind, the root package exposes a `bin` entry pointing to `bin.mjs`.
 */
export function generateRootPackageJson(
  scope: string,
  baseName: string,
  version: string,
  targets: readonly PlatformTarget[],
  kind: ProductKind = "native",
): Record<string, unknown> {
  const optionalDependencies: Record<string, string> = {};
  for (const target of targets) {
    optionalDependencies[`${scope}/${baseName}-${target.name}`] = version;
  }
  if (kind === "cli") {
    return {
      name: `${scope}/${baseName}`,
      version,
      bin: { soll: "bin.mjs" },
      files: ["bin.mjs"],
      optionalDependencies,
      license: "LicenseRef-Proprietary",
      repository: REPOSITORY,
    };
  }
  return {
    name: `${scope}/${baseName}`,
    version,
    main: "index.js",
    types: "index.d.ts",
    files: ["index.js", "index.d.ts"],
    optionalDependencies,
    license: "LicenseRef-Proprietary",
    repository: REPOSITORY,
  };
}
