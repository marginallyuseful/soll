/**
 * Experiment 03: Test runner concurrency — per-worker isolation
 *
 * This is a Vitest setupFile that subscribes to diagnostics_channel
 * and records all fetch() calls made in the current worker.
 *
 * Hypothesis: Each Vitest worker thread gets its own diagnostics_channel
 * subscription, so recorded requests are naturally scoped to the test file
 * running in that worker. No cross-worker contamination.
 */

import { subscribe } from "node:diagnostics_channel";

interface RecordedRequest {
	origin: string;
	method: string;
	path: string;
	workerId: string;
	timestamp: number;
}

// Global store for this worker's recorded requests
const workerRecordings: RecordedRequest[] = [];

// Use threadId to identify the worker
const workerId = `worker-${process.pid}-${Date.now()}`;

subscribe("undici:request:create", (message: unknown) => {
	const msg = message as { request: { origin: string; method: string; path: string } };
	workerRecordings.push({
		origin: msg.request.origin,
		method: msg.request.method,
		path: msg.request.path,
		workerId,
		timestamp: Date.now(),
	});
});

// Expose recordings globally so test files can access them
(globalThis as Record<string, unknown>).__sollRecordings = workerRecordings;
(globalThis as Record<string, unknown>).__sollWorkerId = workerId;
