/**
 * Test file B: Makes requests to /api/users.
 * Starts its own HTTP server on a random port.
 * Should only see its own requests, not test-a's.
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
    res.end(JSON.stringify({ source: "test-b", url: req.url }));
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

describe("test-b: fetch recording and identification", () => {
  it("fetches /api/users", async () => {
    const res = await fetch(`http://localhost:${port}/api/users`);
    expect(res.ok).toBe(true);
    const body = await res.json();
    expect(body.source).toBe("test-b");
  });

  it("reports test file identification from expect.getState()", () => {
    const state = (expect as any).getState();
    console.log(`TEST_B_EXPECT_STATE_KEYS=${JSON.stringify(Object.keys(state))}`);
    console.log(`TEST_B_TEST_PATH=${state.testPath}`);
    expect(state.testPath).toBeDefined();
    expect(state.testPath).toContain("test-b.test.ts");
  });

  it("reports setupFiles probes", () => {
    const probes = (globalThis as Record<string, unknown>).__setupFilesProbes;
    console.log(`TEST_B_SETUP_FILES_PROBES=${JSON.stringify(probes)}`);
    if (probes) {
      expect((probes as any).channelSubscribed).toBe(true);
    }
  });

  it("reports setupFilesAfterFramework probes", () => {
    const probes = (globalThis as Record<string, unknown>).__afterFrameworkProbes;
    console.log(`TEST_B_AFTER_FRAMEWORK_PROBES=${JSON.stringify(probes)}`);
    if (probes) {
      expect((probes as any).channelSubscribed).toBe(true);
    }
  });

  it("checks recordings for cross-worker isolation", () => {
    const setupRecordings = (globalThis as Record<string, unknown>).__setupFilesRecordings as RecordedRequest[] | undefined;
    const afterRecordings = (globalThis as Record<string, unknown>).__afterFrameworkRecordings as RecordedRequest[] | undefined;

    if (setupRecordings) {
      const paths = setupRecordings.map((r) => r.path);
      console.log(`TEST_B_SETUP_RECORDINGS=${JSON.stringify(paths)}`);
      // Should contain our requests
      expect(paths).toContain("/api/users");
      // Should NOT contain test-a's requests
      expect(paths).not.toContain("/api/orders");
      expect(paths).not.toContain("/health");
    }

    if (afterRecordings) {
      const paths = afterRecordings.map((r) => r.path);
      console.log(`TEST_B_AFTER_RECORDINGS=${JSON.stringify(paths)}`);
      expect(paths).toContain("/api/users");
      expect(paths).not.toContain("/api/orders");
      expect(paths).not.toContain("/health");
    }
  });
});
