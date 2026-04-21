/**
 * Pattern 2: cloudflare:workers protocol import.
 * Some tests use the `cloudflare:workers` virtual module to get the worker
 * exports at runtime via the pool, without a direct import to worker source.
 * soll should NOT be able to trace this to the worker source.
 */
import { exports } from "cloudflare:workers";

describe("Worker via cloudflare:workers", () => {
  it("returns orders via pool-injected exports", async () => {
    const worker = exports as { fetch: (req: Request) => Promise<Response> };
    const request = new Request("http://localhost/api/orders");
    const response = await worker.fetch(request);
    const data = await response.json();
    expect(data).toHaveProperty("orders");
  });
});
