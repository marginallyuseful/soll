import { test, expect } from "@playwright/test";

test("API returns JSON data", async ({ request }) => {
  const response = await request.get("/api/data");
  expect(response.ok()).toBe(true);
  const body = await response.json();
  expect(body).toEqual({ items: ["a", "b", "c"] });
});
