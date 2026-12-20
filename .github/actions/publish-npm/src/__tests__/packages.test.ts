import { describe, it, expect } from "bun:test";
import {
  generatePlatformPackageJson,
  generateRootPackageJson,
  PLATFORM_TARGETS,
  type PlatformTarget,
} from "../packages";

const REPOSITORY = {
  type: "git",
  url: "git+https://github.com/marginallyuseful/soll.git",
};

describe("generatePlatformPackageJson", () => {
  const darwinArm64: PlatformTarget = {
    name: "darwin-arm64",
    os: "darwin",
    cpu: "arm64",
  };

  const linuxX64Gnu: PlatformTarget = {
    name: "linux-x64-gnu",
    os: "linux",
    cpu: "x64",
    libc: "glibc",
  };

  it("generates correct darwin package", () => {
    const pkg = generatePlatformPackageJson(
      "@marginallyuseful",
      "soll-native",
      "1.1.0",
      darwinArm64,
    );
    expect(pkg.name).toBe("@marginallyuseful/soll-native-darwin-arm64");
    expect(pkg.version).toBe("1.1.0");
    expect(pkg.os).toEqual(["darwin"]);
    expect(pkg.cpu).toEqual(["arm64"]);
    expect(pkg).not.toHaveProperty("libc");
    expect(pkg.main).toBe("soll-native.darwin-arm64.node");
    expect(pkg.files).toEqual(["soll-native.darwin-arm64.node"]);
  });

  it("generates correct linux glibc package with libc field", () => {
    const pkg = generatePlatformPackageJson(
      "@marginallyuseful",
      "soll-native",
      "1.2.0",
      linuxX64Gnu,
    );
    expect(pkg.name).toBe("@marginallyuseful/soll-native-linux-x64-gnu");
    expect(pkg.libc).toEqual(["glibc"]);
  });

  it("uses correct license", () => {
    const pkg = generatePlatformPackageJson(
      "@marginallyuseful",
      "soll-native",
      "1.1.0",
      darwinArm64,
    );
    expect(pkg.license).toBe("LicenseRef-Proprietary");
  });

  it("sets the repository field on native and CLI platform packages", () => {
    const native = generatePlatformPackageJson(
      "@marginallyuseful",
      "soll-native",
      "1.1.0",
      darwinArm64,
    );
    const cli = generatePlatformPackageJson(
      "@marginallyuseful",
      "soll-cli",
      "1.1.0",
      darwinArm64,
      "cli",
    );
    expect(native.repository).toEqual(REPOSITORY);
    expect(cli.repository).toEqual(REPOSITORY);
  });

  it("generates correct darwin CLI package", () => {
    const pkg = generatePlatformPackageJson(
      "@marginallyuseful",
      "soll-cli",
      "1.1.0",
      darwinArm64,
      "cli",
    );
    expect(pkg.name).toBe("@marginallyuseful/soll-cli-darwin-arm64");
    expect(pkg.version).toBe("1.1.0");
    expect(pkg.os).toEqual(["darwin"]);
    expect(pkg.cpu).toEqual(["arm64"]);
    expect(pkg).not.toHaveProperty("libc");
    expect(pkg.main).toBe("soll");
    expect(pkg.files).toEqual(["soll"]);
  });

  it("generates correct linux CLI package with libc field", () => {
    const pkg = generatePlatformPackageJson(
      "@marginallyuseful",
      "soll-cli",
      "1.2.0",
      linuxX64Gnu,
      "cli",
    );
    expect(pkg.name).toBe("@marginallyuseful/soll-cli-linux-x64-gnu");
    expect(pkg.libc).toEqual(["glibc"]);
    expect(pkg.main).toBe("soll");
    expect(pkg.files).toEqual(["soll"]);
  });
});

describe("generateRootPackageJson", () => {
  it("lists all platform packages as optional dependencies", () => {
    const pkg = generateRootPackageJson(
      "@marginallyuseful",
      "soll-native",
      "1.3.0",
      PLATFORM_TARGETS,
    );
    expect(pkg.name).toBe("@marginallyuseful/soll-native");
    expect(pkg.version).toBe("1.3.0");
    expect(pkg.optionalDependencies).toEqual({
      "@marginallyuseful/soll-native-darwin-arm64": "1.3.0",
      "@marginallyuseful/soll-native-linux-x64-gnu": "1.3.0",
      "@marginallyuseful/soll-native-linux-arm64-gnu": "1.3.0",
    });
  });

  it("sets the repository field on native and CLI root packages", () => {
    const native = generateRootPackageJson(
      "@marginallyuseful",
      "soll-native",
      "1.3.0",
      PLATFORM_TARGETS,
    );
    const cli = generateRootPackageJson(
      "@marginallyuseful",
      "soll-cli",
      "1.3.0",
      PLATFORM_TARGETS,
      "cli",
    );
    expect(native.repository).toEqual(REPOSITORY);
    expect(cli.repository).toEqual(REPOSITORY);
  });

  it("includes index.js and index.d.ts in files", () => {
    const pkg = generateRootPackageJson(
      "@marginallyuseful",
      "soll-native",
      "1.1.0",
      PLATFORM_TARGETS,
    );
    expect(pkg.main).toBe("index.js");
    expect(pkg.types).toBe("index.d.ts");
    expect(pkg.files).toContain("index.js");
    expect(pkg.files).toContain("index.d.ts");
  });

  it("generates CLI root package with bin entry", () => {
    const pkg = generateRootPackageJson(
      "@marginallyuseful",
      "soll-cli",
      "1.3.0",
      PLATFORM_TARGETS,
      "cli",
    );
    expect(pkg.name).toBe("@marginallyuseful/soll-cli");
    expect(pkg.version).toBe("1.3.0");
    expect(pkg.bin).toEqual({ soll: "bin.mjs" });
    expect(pkg.files).toEqual(["bin.mjs"]);
    expect(pkg).not.toHaveProperty("main");
    expect(pkg).not.toHaveProperty("types");
    expect(pkg.optionalDependencies).toEqual({
      "@marginallyuseful/soll-cli-darwin-arm64": "1.3.0",
      "@marginallyuseful/soll-cli-linux-x64-gnu": "1.3.0",
      "@marginallyuseful/soll-cli-linux-arm64-gnu": "1.3.0",
    });
  });

  it("generates native root package unchanged when kind is native", () => {
    const pkg = generateRootPackageJson(
      "@marginallyuseful",
      "soll-native",
      "1.1.0",
      PLATFORM_TARGETS,
      "native",
    );
    expect(pkg.main).toBe("index.js");
    expect(pkg.types).toBe("index.d.ts");
    expect(pkg.files).toContain("index.js");
    expect(pkg.files).toContain("index.d.ts");
    expect(pkg).not.toHaveProperty("bin");
  });
});

describe("PLATFORM_TARGETS", () => {
  it("has 3 targets", () => {
    expect(PLATFORM_TARGETS).toHaveLength(3);
  });

  it("covers all expected platforms", () => {
    const names = PLATFORM_TARGETS.map((t) => t.name);
    expect(names).toContain("darwin-arm64");
    expect(names).toContain("linux-x64-gnu");
    expect(names).toContain("linux-arm64-gnu");
  });
});
