/**
 * Spike B: Test three approaches to intercept Miniflare.dispatchFetch().
 *
 * For each approach we verify:
 *  - Does interception fire?
 *  - Is the URL available and correct?
 *  - Does the worker still respond correctly?
 *  - Can we associate the call with the current test file?
 */
import { describe, it, before, after } from "node:test";
import assert from "node:assert/strict";
import { Miniflare } from "miniflare";
import { resolve, relative } from "node:path";
import { writeFile } from "node:fs/promises";

const WORKER_DIR = resolve(import.meta.dirname, "../worker-app");
const RESULTS_PATH = resolve(import.meta.dirname, "../result-intercept.json");

/** Shared results collector */
const experimentResults = {
  approach1_monkeypatch: { success: false, error: null, recordings: [], findings: [] },
  approach2_instance_wrapper: { success: false, error: null, recordings: [], findings: [] },
  approach3_proxy: { success: false, error: null, recordings: [], findings: [] },
  summary: [],
};

/** Create a fresh Miniflare instance pointing at our worker */
function createMiniflare() {
  return new Miniflare({
    modules: true,
    scriptPath: resolve(WORKER_DIR, "dist/index.js"),
    compatibilityDate: "2024-12-01",
  });
}

// ─── Approach 1: Monkey-patch prototype ───

describe("Approach 1: Monkey-patch prototype", () => {
  const recordings = [];
  let mf;
  let originalDispatchFetch;

  before(() => {
    // Save original
    originalDispatchFetch = Miniflare.prototype.dispatchFetch;

    // Monkey-patch
    Miniflare.prototype.dispatchFetch = function (url, ...args) {
      recordings.push({
        url: typeof url === "string" ? url : url.url ?? String(url),
        timestamp: Date.now(),
        testFile: relative(process.cwd(), import.meta.filename),
      });
      return originalDispatchFetch.call(this, url, ...args);
    };

    mf = createMiniflare();
  });

  after(async () => {
    // Restore
    Miniflare.prototype.dispatchFetch = originalDispatchFetch;
    await mf.dispose();

    experimentResults.approach1_monkeypatch.recordings = recordings;
    experimentResults.approach1_monkeypatch.success = recordings.length > 0;
  });

  it("diagnoses why prototype patching may fail", () => {
    // Check if dispatchFetch is an own property on the instance
    const hasOwn = Object.hasOwn(mf, "dispatchFetch");
    const onProto = "dispatchFetch" in Miniflare.prototype;
    const protoDescriptor = Object.getOwnPropertyDescriptor(
      Miniflare.prototype,
      "dispatchFetch"
    );
    const instanceDescriptor = Object.getOwnPropertyDescriptor(
      mf,
      "dispatchFetch"
    );

    experimentResults.approach1_monkeypatch.findings.push(
      `dispatchFetch is own property on instance: ${hasOwn}`,
      `dispatchFetch exists on prototype chain: ${onProto}`,
      `prototype descriptor: ${JSON.stringify(protoDescriptor ?? "none")}`,
      `instance descriptor: ${JSON.stringify(instanceDescriptor ?? "none")}`,
    );

    // The key insight: if it's an own property, prototype patching won't intercept it
    if (hasOwn) {
      experimentResults.approach1_monkeypatch.findings.push(
        "REASON: dispatchFetch is defined as an own property on each instance, " +
          "so prototype patching is bypassed by JavaScript's property lookup order."
      );
    }
  });

  it("checks if interception works (may fail)", async () => {
    const resp = await mf.dispatchFetch("http://localhost/api/users");
    const body = await resp.json();

    // Worker should still work regardless
    assert.equal(resp.status, 200);
    assert.ok(body.users);
    assert.equal(body.users.length, 3);

    const last = recordings[recordings.length - 1];
    const intercepted = !!last;

    experimentResults.approach1_monkeypatch.findings.push(
      `Intercept fired: ${intercepted ? "YES" : "NO"}`,
      `Worker responded correctly: ${body.users.length === 3}`,
    );

    if (intercepted) {
      experimentResults.approach1_monkeypatch.findings.push(
        `URL correct: ${last.url === "http://localhost/api/users"}`,
        `Test file tracked: ${last.testFile}`,
      );
    } else {
      experimentResults.approach1_monkeypatch.findings.push(
        "FAIL: Prototype monkey-patching does NOT intercept dispatchFetch calls.",
      );
    }

    // Record the actual result, don't assert on interception
    experimentResults.approach1_monkeypatch.success = intercepted;
  });
});

// ─── Approach 2: Instance wrapper ───

describe("Approach 2: Instance wrapper", () => {
  const recordings = [];
  let mf;

  function wrapMiniflare(instance) {
    const original = instance.dispatchFetch.bind(instance);
    instance.dispatchFetch = (url, ...args) => {
      recordings.push({
        url: typeof url === "string" ? url : url.url ?? String(url),
        timestamp: Date.now(),
        testFile: relative(process.cwd(), import.meta.filename),
      });
      return original(url, ...args);
    };
    return instance;
  }

  before(() => {
    mf = wrapMiniflare(createMiniflare());
  });

  after(async () => {
    await mf.dispose();
    experimentResults.approach2_instance_wrapper.recordings = recordings;
    experimentResults.approach2_instance_wrapper.success = recordings.length > 0;
  });

  it("intercepts /api/users", async () => {
    const resp = await mf.dispatchFetch("http://localhost/api/users");
    const body = await resp.json();

    assert.equal(resp.status, 200);
    assert.ok(body.users);
    assert.equal(body.users.length, 3);

    const last = recordings[recordings.length - 1];
    assert.ok(last, "recording should exist");
    assert.equal(last.url, "http://localhost/api/users");

    experimentResults.approach2_instance_wrapper.findings.push(
      "Intercept fired: YES",
      `URL correct: ${last.url === "http://localhost/api/users"}`,
      `Worker responded correctly: ${body.users.length === 3}`,
      `Test file tracked: ${last.testFile}`,
    );
  });

  it("intercepts /api/orders", async () => {
    const resp = await mf.dispatchFetch("http://localhost/api/orders");
    const body = await resp.json();

    assert.equal(resp.status, 200);
    assert.ok(body.orders);
    assert.equal(body.orders.length, 3);
  });

  it("intercepts /api/health", async () => {
    const resp = await mf.dispatchFetch("http://localhost/api/health");
    const body = await resp.json();

    assert.equal(body.status, "ok");
    assert.equal(recordings.length, 3, "should have recorded 3 calls");
  });
});

// ─── Approach 3: Proxy ───

describe("Approach 3: Proxy", () => {
  const recordings = [];
  let mf;
  let proxy;

  before(() => {
    mf = createMiniflare();
    proxy = new Proxy(mf, {
      get(target, prop, receiver) {
        if (prop === "dispatchFetch") {
          return (url, ...args) => {
            recordings.push({
              url: typeof url === "string" ? url : url.url ?? String(url),
              timestamp: Date.now(),
              testFile: relative(process.cwd(), import.meta.filename),
            });
            return target.dispatchFetch(url, ...args);
          };
        }
        const value = Reflect.get(target, prop, receiver);
        if (typeof value === "function") {
          return value.bind(target);
        }
        return value;
      },
    });
  });

  after(async () => {
    await mf.dispose();
    experimentResults.approach3_proxy.recordings = recordings;
    experimentResults.approach3_proxy.success = recordings.length > 0;
  });

  it("intercepts /api/users", async () => {
    const resp = await proxy.dispatchFetch("http://localhost/api/users");
    const body = await resp.json();

    assert.equal(resp.status, 200);
    assert.ok(body.users);
    assert.equal(body.users.length, 3);

    const last = recordings[recordings.length - 1];
    assert.ok(last, "recording should exist");
    assert.equal(last.url, "http://localhost/api/users");

    experimentResults.approach3_proxy.findings.push(
      "Intercept fired: YES",
      `URL correct: ${last.url === "http://localhost/api/users"}`,
      `Worker responded correctly: ${body.users.length === 3}`,
      `Test file tracked: ${last.testFile}`,
    );
  });

  it("intercepts /api/orders", async () => {
    const resp = await proxy.dispatchFetch("http://localhost/api/orders");
    const body = await resp.json();

    assert.equal(resp.status, 200);
    assert.ok(body.orders);
    assert.equal(body.orders.length, 3);
  });

  it("intercepts /api/health", async () => {
    const resp = await proxy.dispatchFetch("http://localhost/api/health");
    const body = await resp.json();

    assert.equal(body.status, "ok");
    assert.equal(recordings.length, 3, "should have recorded 3 calls");
  });
});

// ─── Write results after all tests ───

describe("Write results", () => {
  it("writes result-intercept.json", async () => {
    // Summarize
    const approaches = [
      { name: "Approach 1: Monkey-patch prototype", key: "approach1_monkeypatch" },
      { name: "Approach 2: Instance wrapper", key: "approach2_instance_wrapper" },
      { name: "Approach 3: Proxy", key: "approach3_proxy" },
    ];

    for (const { name, key } of approaches) {
      const r = experimentResults[key];
      experimentResults.summary.push({
        approach: name,
        success: r.success,
        recordingCount: r.recordings.length,
        findings: r.findings,
      });
    }

    await writeFile(RESULTS_PATH, JSON.stringify(experimentResults, null, 2));
    console.log(`\nResults written to ${RESULTS_PATH}`);
  });
});
