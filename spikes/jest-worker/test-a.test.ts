/**
 * Test file A: Makes requests to /api/orders and /health.
 * Starts its own HTTP server on a random port.
 * Should only see its own requests, not test-b's.
 */

import http from "node:http";

interface RecordedRequest {
  method: string;
  path: string;
  origin: string;
  timestamp: number;
  source: string;
}

let server: http.Server;
let port: number;

beforeAll(async () => {
  server = http.createServer((req, res) => {
    res.writeHead(200, { "Content-Type": "application/json" });
    res.end(JSON.stringify({ source: "test-a", url: req.url }));
  });
  await new Promise<void>((resolve) => server.listen(0, resolve));
  const addr = server.address();
  if (!addr || typeof addr !== "object") throw new Error("No address");
  port = addr.port;
});

afterAll(async () => {
  await new Promise<void>((resolve, reject) =>
    server.close((err) => (err ? reject(err) : resolve()))
  );
});

describe("test-a: fetch recording and identification", () => {
  it("fetches /api/orders", async () => {
    const res = await fetch(`http://localhost:${port}/api/orders`);
    expect(res.ok).toBe(true);
    const body = await res.json();
    expect(body.source).toBe("test-a");
  });

  it("fetches /health", async () => {
    const res = await fetch(`http://localhost:${port}/health`);
    expect(res.ok).toBe(true);
  });

  it("reports test file identification from expect.getState()", () => {
    const state = (expect as any).getState();
    console.log(`TEST_A_EXPECT_STATE_KEYS=${JSON.stringify(Object.keys(state))}`);
    console.log(`TEST_A_TEST_PATH=${state.testPath}`);
    expect(state.testPath).toBeDefined();
    expect(state.testPath).toContain("test-a.test.ts");
  });

  it("reports setupFiles probes", () => {
    const probes = (globalThis as Record<string, unknown>).__setupFilesProbes;
    console.log(`TEST_A_SETUP_FILES_PROBES=${JSON.stringify(probes)}`);
    // setupFiles should have been able to subscribe to diagnostics_channel
    if (probes) {
      expect((probes as any).channelSubscribed).toBe(true);
    }
  });

  it("reports setupFilesAfterFramework probes", () => {
    const probes = (globalThis as Record<string, unknown>).__afterFrameworkProbes;
    console.log(`TEST_A_AFTER_FRAMEWORK_PROBES=${JSON.stringify(probes)}`);
    if (probes) {
      expect((probes as any).channelSubscribed).toBe(true);
    }
  });

  it("checks recordings for cross-worker isolation", () => {
    // Check recordings from setupFiles
    const setupRecordings = (globalThis as Record<string, unknown>).__setupFilesRecordings as RecordedRequest[] | undefined;
    // Check recordings from setupFilesAfterFramework
    const afterRecordings = (globalThis as Record<string, unknown>).__afterFrameworkRecordings as RecordedRequest[] | undefined;

    if (setupRecordings) {
      const paths = setupRecordings.map((r) => r.path);
      console.log(`TEST_A_SETUP_RECORDINGS=${JSON.stringify(paths)}`);
      // Should contain our requests
      expect(paths).toContain("/api/orders");
      expect(paths).toContain("/health");
      // Should NOT contain test-b's requests
      expect(paths).not.toContain("/api/users");
    }

    if (afterRecordings) {
      const paths = afterRecordings.map((r) => r.path);
      console.log(`TEST_A_AFTER_RECORDINGS=${JSON.stringify(paths)}`);
      expect(paths).toContain("/api/orders");
      expect(paths).toContain("/health");
      expect(paths).not.toContain("/api/users");
    }
  });
});
