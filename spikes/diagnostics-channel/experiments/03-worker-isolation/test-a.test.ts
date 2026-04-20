/**
 * Test file A: Makes requests to /api/orders and /health.
 * Should only see its own requests, not test-b's.
 */

import { describe, it, expect, beforeAll, afterAll } from "vitest";
import http from "node:http";

interface RecordedRequest {
	origin: string;
	method: string;
	path: string;
	workerId: string;
	timestamp: number;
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

afterAll(() => {
	server?.close();
});

describe("test-a requests", () => {
	it("fetches /api/orders", async () => {
		const res = await fetch(`http://localhost:${port}/api/orders`);
		expect(res.ok).toBe(true);
	});

	it("fetches /health", async () => {
		const res = await fetch(`http://localhost:${port}/health`);
		expect(res.ok).toBe(true);
	});

	it("reports only its own recordings", () => {
		const recordings = (globalThis as Record<string, unknown>).__sollRecordings as RecordedRequest[];
		const workerId = (globalThis as Record<string, unknown>).__sollWorkerId as string;

		// All recordings should be from this worker
		const myRecordings = recordings.filter((r) => r.workerId === workerId);
		expect(myRecordings.length).toBe(recordings.length);

		// Should have captured /api/orders and /health
		const paths = recordings.map((r) => r.path);
		expect(paths).toContain("/api/orders");
		expect(paths).toContain("/health");

		// Should NOT have /api/users (that's test-b's request)
		expect(paths).not.toContain("/api/users");

		// Export for the run script to collect
		console.log(
			`TEST_A_RESULT=${JSON.stringify({ workerId, paths, count: recordings.length })}`,
		);
	});
});
