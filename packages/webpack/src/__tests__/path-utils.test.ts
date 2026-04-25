import { describe, test, expect } from "bun:test";
import { toGitRelative, isInsideRoot, stripQuery } from "../path-utils.ts";

describe("toGitRelative", () => {
  test("converts absolute path to git-root-relative", () => {
    expect(toGitRelative("/repo/src/cart.ts", "/repo")).toBe("src/cart.ts");
  });

  test("handles nested paths", () => {
    expect(toGitRelative("/repo/src/pages/checkout.tsx", "/repo")).toBe("src/pages/checkout.tsx");
  });

  test("normalizes backslashes to forward slashes", () => {
    expect(toGitRelative("/repo\\src\\cart.ts", "/repo")).toBe("src/cart.ts");
  });

  test("returns null for paths outside git root", () => {
    expect(toGitRelative("/other/file.ts", "/repo")).toBeNull();
  });

  test("returns null for partial prefix match", () => {
    expect(toGitRelative("/repo-other/file.ts", "/repo")).toBeNull();
  });
});

describe("isInsideRoot", () => {
  test("returns true for paths inside root", () => {
    expect(isInsideRoot("/repo/src/cart.ts", "/repo")).toBe(true);
  });

  test("returns false for node_modules", () => {
    expect(isInsideRoot("/repo/node_modules/react/index.js", "/repo")).toBe(false);
  });

  test("returns false for nested node_modules", () => {
    expect(isInsideRoot("/repo/packages/app/node_modules/lib/index.js", "/repo")).toBe(false);
  });

  test("returns false for paths outside root", () => {
    expect(isInsideRoot("/other/file.ts", "/repo")).toBe(false);
  });
});

describe("stripQuery", () => {
  test("strips query string from path", () => {
    expect(stripQuery("/repo/src/App.tsx?type=style")).toBe("/repo/src/App.tsx");
  });

  test("strips query string with multiple params", () => {
    expect(stripQuery("/repo/src/image.png?width=100&height=50")).toBe("/repo/src/image.png");
  });

  test("returns path unchanged when no query string", () => {
    expect(stripQuery("/repo/src/App.tsx")).toBe("/repo/src/App.tsx");
  });

  test("handles empty query string", () => {
    expect(stripQuery("/repo/src/App.tsx?")).toBe("/repo/src/App.tsx");
  });
});
