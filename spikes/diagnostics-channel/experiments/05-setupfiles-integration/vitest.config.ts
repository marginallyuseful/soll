import { defineConfig } from "vitest/config";

export default defineConfig({
	test: {
		setupFiles: ["./experiments/05-setupfiles-integration/setup-recorder.ts"],
		include: ["./experiments/05-setupfiles-integration/*.test.ts"],
		pool: "threads",
		poolOptions: {
			threads: {
				minThreads: 2,
				maxThreads: 2,
			},
		},
	},
});
