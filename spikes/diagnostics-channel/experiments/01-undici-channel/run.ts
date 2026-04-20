/**
 * Experiment 01: undici diagnostics channel
 *
 * Hypothesis: subscribing to undici:request:create captures all fetch() calls
 * in Node 24, providing origin, method, and path.
 *
 * Tests:
 * - fetch() fires undici:request:create
 * - Payload contains origin, method, path
 * - Multiple sequential fetches all captured
 * - Streaming responses captured
 */

import { subscribe } from "node:diagnostics_channel";
import http from "node:http";

interface RecordedRequest {
	origin: string;
	method: string;
	path: string;
}

const recorded: RecordedRequest[] = [];

// Start a test server
const server = http.createServer((req, res) => {
	const url = new URL(req.url ?? "/", "http://localhost");
	if (url.pathname === "/api/orders") {
		res.writeHead(200, { "Content-Type": "application/json" });
		res.end(JSON.stringify({ orders: [] }));
	} else if (url.pathname === "/api/stream") {
		res.writeHead(200, { "Content-Type": "text/plain", "Transfer-Encoding": "chunked" });
		res.write("chunk1\n");
		setTimeout(() => {
			res.write("chunk2\n");
			res.end();
		}, 50);
	} else if (url.pathname === "/health") {
		res.writeHead(200);
		res.end("ok");
	} else {
		res.writeHead(404);
		res.end();
	}
});

async function run() {
	await new Promise<void>((resolve) => server.listen(0, resolve));
	const addr = server.address();
	if (!addr || typeof addr !== "object") throw new Error("No address");
	const port = addr.port;
	const base = `http://localhost:${port}`;

	// Subscribe to undici diagnostics channel
	subscribe("undici:request:create", (message: unknown) => {
		const msg = message as { request: { origin: string; method: string; path: string } };
		recorded.push({
			origin: msg.request.origin,
			method: msg.request.method,
			path: msg.request.path,
		});
	});

	// Test 1: Basic fetch
	await fetch(`${base}/health`);

	// Test 2: JSON fetch
	await fetch(`${base}/api/orders`);

	// Test 3: POST fetch
	await fetch(`${base}/api/orders`, {
		method: "POST",
		body: JSON.stringify({ item: "Widget" }),
		headers: { "Content-Type": "application/json" },
	});

	// Test 4: Streaming response
	const streamResp = await fetch(`${base}/api/stream`);
	await streamResp.text(); // consume full body

	server.close();

	// Validate
	const results = {
		totalCaptured: recorded.length,
		expectedCount: 4,
		requests: recorded.map((r) => ({
			origin: r.origin,
			method: r.method,
			path: r.path,
			originMatch: r.origin === base,
		})),
		allOriginsMatch: recorded.every((r) => r.origin === base),
		methodsCorrect:
			recorded[0]?.method === "GET" &&
			recorded[1]?.method === "GET" &&
			recorded[2]?.method === "POST" &&
			recorded[3]?.method === "GET",
		pathsCorrect:
			recorded[0]?.path === "/health" &&
			recorded[1]?.path === "/api/orders" &&
			recorded[2]?.path === "/api/orders" &&
			recorded[3]?.path === "/api/stream",
		streamingCaptured: recorded.some((r) => r.path === "/api/stream"),
	};

	console.log(JSON.stringify(results, null, 2));
}

run().catch((err) => {
	console.error(err);
	process.exit(1);
});
