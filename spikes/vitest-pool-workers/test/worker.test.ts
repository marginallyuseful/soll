/**
 * Pattern 1: Direct import of worker module.
 * This is the standard @cloudflare/vitest-pool-workers pattern where
 * the test directly imports the worker's default export and calls fetch.
 */
import worker from "../src/index";

describe("Worker fetch handler", () => {
  it("returns orders", async () => {
    const request = new Request("http://localhost/api/orders");
    const response = await worker.fetch(request);
    const data = await response.json();
    expect(data).toHaveProperty("orders");
  });

  it("returns 404 for unknown routes", async () => {
    const request = new Request("http://localhost/unknown");
    const response = await worker.fetch(request);
    expect(response.status).toBe(404);
  });
});
