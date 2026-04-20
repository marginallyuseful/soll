/**
 * Experiment 02: http/https diagnostics channel
 *
 * Hypothesis: subscribing to http.client.request.start captures http.request()
 * calls, covering legacy HTTP clients (axios, got, supertest, node-fetch v2).
 *
 * Tests:
 * - http.request() fires the diagnostics channel
 * - Payload contains useful request metadata
 * - Both http.request() and http.get() captured
 */

import { subscribe } from "node:diagnostics_channel";
import http from "node:http";

interface RecordedHttpRequest {
	method: string;
	path: string;
	host: string;
	channelName: string;
}

const recorded: RecordedHttpRequest[] = [];

// Start a test server
const server = http.createServer((req, res) => {
	res.writeHead(200, { "Content-Type": "text/plain" });
	res.end(`ok: ${req.method} ${req.url}`);
});

// Discover available http diagnostics channels
const availableChannels: string[] = [];

// Try both possible channel naming conventions
const channelCandidates = [
	"http.client.request.start",
	"http.client.request.created",
	"undici:request:create",
];

async function run() {
	await new Promise<void>((resolve) => server.listen(0, resolve));
	const addr = server.address();
	if (!addr || typeof addr !== "object") throw new Error("No address");
	const port = addr.port;

	// Subscribe to all candidate channels to see which fire
	for (const ch of channelCandidates) {
		try {
			subscribe(ch, (message: unknown) => {
				availableChannels.push(ch);
				// Try to extract request info from the message
				const msg = message as Record<string, unknown>;
				const req = (msg.request ?? msg) as Record<string, unknown>;
				recorded.push({
					method: String(req.method ?? "unknown"),
					path: String(req.path ?? req.url ?? "unknown"),
					host: String(req.host ?? req.origin ?? "unknown"),
					channelName: ch,
				});
			});
		} catch {
			// Channel might not exist
		}
	}

	// Test 1: http.get() — legacy API
	await new Promise<void>((resolve, reject) => {
		http
			.get(`http://localhost:${port}/legacy-get`, (res) => {
				let data = "";
				res.on("data", (chunk: Buffer) => (data += chunk.toString()));
				res.on("end", () => resolve());
			})
			.on("error", reject);
	});

	// Test 2: http.request() with POST — legacy API
	await new Promise<void>((resolve, reject) => {
		const req = http.request(
			{
				hostname: "localhost",
				port,
				path: "/legacy-post",
				method: "POST",
				headers: { "Content-Type": "application/json" },
			},
			(res) => {
				let data = "";
				res.on("data", (chunk: Buffer) => (data += chunk.toString()));
				res.on("end", () => resolve());
			},
		);
		req.on("error", reject);
		req.write(JSON.stringify({ test: true }));
		req.end();
	});

	// Test 3: fetch() — modern API (uses undici under the hood)
	await fetch(`http://localhost:${port}/modern-fetch`);

	server.close();

	// Small delay to let async channel events process
	await new Promise((resolve) => setTimeout(resolve, 50));

	const results = {
		nodeVersion: process.version,
		availableChannels: [...new Set(availableChannels)],
		totalRecorded: recorded.length,
		records: recorded,
		httpGetCaptured: recorded.some(
			(r) => r.path.includes("/legacy-get") || r.path.includes("legacy-get"),
		),
		httpRequestCaptured: recorded.some(
			(r) => r.path.includes("/legacy-post") || r.path.includes("legacy-post"),
		),
		fetchCaptured: recorded.some(
			(r) => r.path.includes("/modern-fetch") || r.path.includes("modern-fetch"),
		),
	};

	console.log(JSON.stringify(results, null, 2));
}

run().catch((err) => {
	console.error(err);
	process.exit(1);
});
