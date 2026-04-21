/**
 * Same as worker.test.ts but with named import syntax to test if
 * the default import is causing the resolution failure.
 */
import { handleOrders } from "../src/routes/orders";

describe("Named import test", () => {
  it("calls handleOrders", () => {
    const response = handleOrders();
    expect(response).toBeDefined();
  });
});
