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
  { name: "darwin-x64", os: "darwin", cpu: "x64" },
  { name: "linux-x64-gnu", os: "linux", cpu: "x64", libc: "glibc" },
  { name: "linux-arm64-gnu", os: "linux", cpu: "arm64", libc: "glibc" },
  { name: "linux-x64-musl", os: "linux", cpu: "x64", libc: "musl" },
  { name: "linux-arm64-musl", os: "linux", cpu: "arm64", libc: "musl" },
];

/**
 * Generate a package.json for a single platform-specific npm package.
 *
 * Each platform package contains exactly one prebuilt `.node` binary.
 * npm uses the `os`, `cpu`, and `libc` fields to install only the matching package.
 */
export function generatePlatformPackageJson(
  scope: string,
  baseName: string,
  version: string,
  target: PlatformTarget,
): Record<string, unknown> {
  const nodeFile = `${baseName}.${target.name}.node`;
  const pkg: Record<string, unknown> = {
    name: `${scope}/${baseName}-${target.name}`,
    version,
    os: [target.os],
    cpu: [target.cpu],
    main: nodeFile,
    files: [nodeFile],
    license: "LicenseRef-Proprietary",
  };
  if (target.libc) {
    pkg.libc = [target.libc];
  }
  return pkg;
}

/**
 * Generate the root package.json for the main `@soll/native` package.
 *
 * The root package declares all platform packages as `optionalDependencies`.
 * npm installs only the one matching the user's platform/arch/libc.
 */
export function generateRootPackageJson(
  scope: string,
  baseName: string,
  version: string,
  targets: readonly PlatformTarget[],
): Record<string, unknown> {
  const optionalDependencies: Record<string, string> = {};
  for (const target of targets) {
    optionalDependencies[`${scope}/${baseName}-${target.name}`] = version;
  }
  return {
    name: `${scope}/${baseName}`,
    version,
    main: "index.js",
    types: "index.d.ts",
    files: ["index.js", "index.d.ts"],
    optionalDependencies,
    license: "LicenseRef-Proprietary",
  };
}
