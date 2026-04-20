/**
 * Experiment 04: Bun compatibility
 *
 * Hypothesis: Bun does not support diagnostics_channel for HTTP.
 * A globalThis.fetch wrapper injected via --preload can capture all fetch() calls.
 *
 * Tests:
 * - Confirm diagnostics_channel does NOT fire for Bun's fetch
 * - Verify a fetch wrapper captures calls
 * - Verify the wrapper doesn't perturb behavior (status, body, headers preserved)
 */

import http from "node:http";

interface RecordedRequest {
	method: string;
	url: string;
	timestamp: number;
}

const recorded: RecordedRequest[] = [];
let diagnosticsChannelFired = false;

// Try diagnostics_channel — expected to NOT work in Bun
try {
	const dc = await import("node:diagnostics_channel");
	dc.subscribe("undici:request:create", () => {
		diagnosticsChannelFired = true;
	});
} catch {
	// Expected in Bun
}

// Install a fetch wrapper
const originalFetch = globalThis.fetch;
globalThis.fetch = async function wrappedFetch(
	input: RequestInfo | URL,
	init?: RequestInit,
): Promise<Response> {
	const url = typeof input === "string" ? input : input instanceof URL ? input.toString() : input.url;
	const method = init?.method ?? "GET";
	recorded.push({ method, url, timestamp: Date.now() });
	return originalFetch(input, init);
};

// Start a test server
const server = http.createServer((req, res) => {
	res.writeHead(200, {
		"Content-Type": "application/json",
		"X-Custom-Header": "test-value",
	});
	res.end(JSON.stringify({ ok: true, url: req.url, method: req.method }));
});

async function run() {
	await new Promise<void>((resolve) => server.listen(0, resolve));
	const addr = server.address();
	if (!addr || typeof addr !== "object") throw new Error("No address");
	const port = addr.port;
	const base = `http://localhost:${port}`;

	// Test 1: GET
	const r1 = await fetch(`${base}/api/orders`);
	const b1 = await r1.json() as Record<string, unknown>;

	// Test 2: POST
	const r2 = await fetch(`${base}/api/orders`, {
		method: "POST",
		body: JSON.stringify({ item: "Widget" }),
		headers: { "Content-Type": "application/json" },
	});
	const b2 = await r2.json() as Record<string, unknown>;

	// Test 3: Check response properties preserved
	const r3 = await fetch(`${base}/api/check`);

	server.close();

	const results = {
		runtime: typeof Bun !== "undefined" ? "bun" : "node",
		runtimeVersion: typeof Bun !== "undefined" ? (Bun as { version: string }).version : process.version,
		diagnosticsChannelFired,
		wrapperCaptured: recorded.length,
		expectedCaptures: 3,
		requests: recorded.map((r) => ({ method: r.method, url: r.url })),
		// Verify no perturbation
		r1StatusOk: r1.status === 200,
		r1BodyPreserved: b1.ok === true && b1.url === "/api/orders",
		r2MethodCorrect: b2.method === "POST",
		r3CustomHeader: r3.headers.get("X-Custom-Header") === "test-value",
		allResponsesOk: r1.ok && r2.ok && r3.ok,
	};

	console.log(JSON.stringify(results, null, 2));
}

declare const Bun: undefined | { version: string };

run().catch((err) => {
	console.error(err);
	process.exit(1);
});
