import { defineConfig } from "vitest/config";

export default defineConfig({
	test: {
		setupFiles: ["./experiments/03-worker-isolation/setup-recorder.ts"],
		include: ["./experiments/03-worker-isolation/*.test.ts"],
		// Force separate workers per file to test isolation
		pool: "threads",
		poolOptions: {
			threads: {
				minThreads: 2,
				maxThreads: 2,
			},
		},
	},
});
