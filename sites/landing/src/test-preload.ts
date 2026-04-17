import { GlobalRegistrator } from "@happy-dom/global-registrator";

// Register happy-dom globals BEFORE any testing library imports so that
// @testing-library/dom can detect `document` at module evaluation time.
GlobalRegistrator.register();

// Extend bun:test expect with jest-dom matchers after DOM is ready.
const { expect, afterEach } = await import("bun:test");
const matchers = await import("@testing-library/jest-dom/matchers");
const { cleanup } = await import("@testing-library/react");

expect.extend(matchers);

afterEach(() => {
  cleanup();
});
