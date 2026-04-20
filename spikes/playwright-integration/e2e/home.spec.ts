import { test, expect } from "@playwright/test";

test("home page has correct title", async ({ page }) => {
  await page.goto("/");
  await expect(page).toHaveTitle("Spike App");
});

test("home page shows data from API", async ({ page }) => {
  await page.goto("/");
  const dataEl = page.locator("#data");
  await expect(dataEl).toContainText("a");
});
