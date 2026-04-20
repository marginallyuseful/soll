/**
 * Test file B: Makes requests to /api/users and /api/products.
 * Should only see its own requests, not test-a's.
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
		res.end(JSON.stringify({ source: "test-b", url: req.url }));
	});
	await new Promise<void>((resolve) => server.listen(0, resolve));
	const addr = server.address();
	if (!addr || typeof addr !== "object") throw new Error("No address");
	port = addr.port;
});

afterAll(() => {
	server?.close();
});

describe("test-b requests", () => {
	it("fetches /api/users", async () => {
		const res = await fetch(`http://localhost:${port}/api/users`);
		expect(res.ok).toBe(true);
	});

	it("fetches /api/products", async () => {
		const res = await fetch(`http://localhost:${port}/api/products`);
		expect(res.ok).toBe(true);
	});

	it("reports only its own recordings", () => {
		const recordings = (globalThis as Record<string, unknown>).__sollRecordings as RecordedRequest[];
		const workerId = (globalThis as Record<string, unknown>).__sollWorkerId as string;

		// All recordings should be from this worker
		const myRecordings = recordings.filter((r) => r.workerId === workerId);
		expect(myRecordings.length).toBe(recordings.length);

		// Should have captured /api/users and /api/products
		const paths = recordings.map((r) => r.path);
		expect(paths).toContain("/api/users");
		expect(paths).toContain("/api/products");

		// Should NOT have /api/orders or /health (that's test-a's requests)
		expect(paths).not.toContain("/api/orders");
		expect(paths).not.toContain("/health");

		console.log(
			`TEST_B_RESULT=${JSON.stringify({ workerId, paths, count: recordings.length })}`,
		);
	});
});
