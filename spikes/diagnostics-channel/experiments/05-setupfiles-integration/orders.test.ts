/**
 * Test file that makes HTTP requests to an order API.
 * No soll-specific imports — the setupFile handles recording transparently.
 */

import { describe, it, expect, beforeAll, afterAll } from "vitest";
import http from "node:http";

let server: http.Server;
let port: number;

beforeAll(async () => {
	server = http.createServer((req, res) => {
		res.writeHead(200, { "Content-Type": "application/json" });
		res.end(JSON.stringify({ endpoint: req.url }));
	});
	await new Promise<void>((resolve) => server.listen(0, resolve));
	const addr = server.address();
	if (!addr || typeof addr !== "object") throw new Error("No address");
	port = addr.port;
});

afterAll(() => {
	server?.close();
});

describe("orders API", () => {
	it("lists orders", async () => {
		const res = await fetch(`http://localhost:${port}/api/orders`);
		expect(res.ok).toBe(true);
	});

	it("creates an order", async () => {
		const res = await fetch(`http://localhost:${port}/api/orders`, {
			method: "POST",
			body: JSON.stringify({ item: "Widget" }),
		});
		expect(res.ok).toBe(true);
	});
});
