import { describe, test, expect } from "bun:test";
import {
  isInScope,
  isHmrUrl,
  stripOrigin,
  DEFAULT_HMR_PATTERNS,
} from "-/packages/playwright/src/url-filter.ts";

describe("isInScope", () => {
  test("localhost is always in-scope", () => {
    expect(isInScope("http://localhost:3000/api/orders", new Set())).toBe(true);
  });

  test("127.0.0.1 is always in-scope", () => {
    expect(isInScope("http://127.0.0.1:3000/api/orders", new Set())).toBe(true);
  });

  test("[::1] is always in-scope", () => {
    expect(isInScope("http://[::1]:3000/api/orders", new Set())).toBe(true);
  });

  test("configured origins are in-scope", () => {
    const origins = new Set(["http://api.local:4000"]);
    expect(isInScope("http://api.local:4000/api/orders", origins)).toBe(true);
  });

  test("external origins are out-of-scope", () => {
    expect(isInScope("https://cdn.example.com/lib.js", new Set())).toBe(false);
  });

  test("different port on configured host is out-of-scope", () => {
    const origins = new Set(["http://api.local:4000"]);
    expect(isInScope("http://api.local:5000/api/orders", origins)).toBe(false);
  });
});

describe("isHmrUrl", () => {
  test("filters Vite HMR URLs", () => {
    expect(isHmrUrl("/@vite/client", DEFAULT_HMR_PATTERNS)).toBe(true);
    expect(isHmrUrl("/@react-refresh", DEFAULT_HMR_PATTERNS)).toBe(true);
  });

  test("filters node_modules URLs", () => {
    expect(isHmrUrl("/node_modules/.vite/chunk.js", DEFAULT_HMR_PATTERNS)).toBe(true);
  });

  test("filters Next.js HMR/data URLs but not static chunks", () => {
    expect(isHmrUrl("/_next/data/build-id/page.json", DEFAULT_HMR_PATTERNS)).toBe(true);
    expect(isHmrUrl("/_next/image?url=foo", DEFAULT_HMR_PATTERNS)).toBe(true);
    expect(isHmrUrl("/_next/webpack-hmr", DEFAULT_HMR_PATTERNS)).toBe(true);
    expect(isHmrUrl("/_next/static/chunks/main.js", DEFAULT_HMR_PATTERNS)).toBe(false);
  });

  test("filters hot-update URLs", () => {
    expect(isHmrUrl("/assets/chunk.abc123.hot-update.js", DEFAULT_HMR_PATTERNS)).toBe(true);
  });

  test("filters favicon", () => {
    expect(isHmrUrl("/favicon.ico", DEFAULT_HMR_PATTERNS)).toBe(true);
  });

  test("allows normal asset URLs", () => {
    expect(isHmrUrl("/assets/checkout-a1b2.js", DEFAULT_HMR_PATTERNS)).toBe(false);
    expect(isHmrUrl("/src/App.tsx", DEFAULT_HMR_PATTERNS)).toBe(false);
  });
});

describe("stripOrigin", () => {
  test("strips origin from URL", () => {
    expect(stripOrigin("http://localhost:3000/assets/checkout-a1b2.js")).toBe(
      "/assets/checkout-a1b2.js",
    );
  });

  test("preserves path-only URLs", () => {
    expect(stripOrigin("http://localhost:3000/")).toBe("/");
  });
});
