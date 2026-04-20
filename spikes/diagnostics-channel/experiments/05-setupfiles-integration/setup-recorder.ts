/**
 * Experiment 05: setupFiles integration
 *
 * This setupFile:
 * 1. Subscribes to diagnostics_channel to record all fetch() calls
 * 2. Identifies the current test file from Vitest's environment
 * 3. Writes recordings to a temp file at worker teardown
 *
 * Hypothesis: A single setupFiles entry activates recording without
 * any test code changes. The recorder can identify the current test
 * file and flush recordings reliably at teardown.
 */

import { subscribe } from "node:diagnostics_channel";
import { writeFileSync, mkdirSync } from "node:fs";
import path from "node:path";
import { afterAll, beforeAll } from "vitest";

interface RecordedRequest {
	method: string;
	path: string;
	origin: string;
	timestamp: number;
}

const recordings: RecordedRequest[] = [];

// Subscribe to undici diagnostics channel
subscribe("undici:request:create", (message: unknown) => {
	const msg = message as { request: { origin: string; method: string; path: string } };
	recordings.push({
		method: msg.request.method,
		path: msg.request.path,
		origin: msg.request.origin,
		timestamp: Date.now(),
	});
});

// Detect the current test file
// Vitest provides this via import.meta — but in setupFiles we can use
// the VITEST_POOL_ID and vitest's internal state
let currentTestFile = "unknown";

beforeAll(() => {
	// In Vitest workers, __vitest_worker__ is available
	const worker = (globalThis as Record<string, unknown>).__vitest_worker__ as
		| { config?: { testFile?: string }; filepath?: string }
		| undefined;
	if (worker?.filepath) {
		currentTestFile = worker.filepath;
	}
});

afterAll(() => {
	// Write recordings to a temp file for collection
	const outDir = path.join(import.meta.dirname ?? ".", ".tmp");
	mkdirSync(outDir, { recursive: true });

	const filename = path.basename(currentTestFile).replace(/\.[^.]+$/, "") + ".json";
	const outPath = path.join(outDir, filename);

	const output = {
		testFile: currentTestFile,
		workerId: `${process.pid}`,
		recordingCount: recordings.length,
		recordings: recordings.map((r) => ({
			method: r.method,
			path: r.path,
			origin: r.origin,
		})),
	};

	writeFileSync(outPath, JSON.stringify(output, null, 2));
	console.log(`SOLL_RECORDING_WRITTEN=${outPath}`);
});
