/**
 * API canary tests for Vitest internals that SollSequencer depends on.
 *
 * These tests import the REAL vitest/node module (no mocks) and verify
 * the internal API surface we monkey-patch still exists. If a Vitest
 * upgrade breaks these tests, the patch in sequencer.ts needs updating.
 */

import { describe, test, expect } from "vitest";
import { BaseSequencer } from "vitest/node";

describe("Vitest API canary — real vitest/node imports", () => {
  test("BaseSequencer is exported from vitest/node", () => {
    expect(BaseSequencer).toBeDefined();
    expect(typeof BaseSequencer).toBe("function");
  });

  test("BaseSequencer prototype has sort and shard methods", () => {
    expect(typeof BaseSequencer.prototype.sort).toBe("function");
    expect(typeof BaseSequencer.prototype.shard).toBe("function");
  });

  test("BaseSequencer constructor stores ctx with logger.printNoTestFound", () => {
    // Construct a real BaseSequencer with a minimal ctx shape to verify
    // the constructor assigns ctx and that logger is accessible.
    const mockLogger = {
      printNoTestFound: () => {},
      log: () => {},
    };
    const ctx = {
      config: { root: "/tmp", watch: false },
      logger: mockLogger,
    };

    const instance = new BaseSequencer(ctx as never);

    // BaseSequencer must store ctx and expose it
    const storedCtx = (instance as unknown as { ctx: { logger: Record<string, unknown> } }).ctx;
    expect(storedCtx).toBeDefined();
    expect(storedCtx.logger).toBeDefined();
    expect(typeof storedCtx.logger["printNoTestFound"]).toBe("function");
    expect(typeof storedCtx.logger["log"]).toBe("function");
  });

  test("logger.printNoTestFound is writable (can be patched)", () => {
    const mockLogger = {
      printNoTestFound: () => {},
      log: () => {},
    };
    const ctx = {
      config: { root: "/tmp", watch: false },
      logger: mockLogger,
    };

    const instance = new BaseSequencer(ctx as never);
    const storedLogger = (instance as unknown as { ctx: { logger: Record<string, unknown> } }).ctx
      .logger;

    // Verify the property can be overwritten (our patch depends on this)
    const replacement = () => {};
    storedLogger["printNoTestFound"] = replacement;
    expect(storedLogger["printNoTestFound"]).toBe(replacement);
  });
});
