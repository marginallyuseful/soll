import { test, expect } from "@marginallyuseful/soll-playwright";

test.describe("docs pages", () => {
  test("docs index loads with sidebar navigation", async ({ page }) => {
    await page.goto("/docs");
    await expect(page.getByRole("link", { name: "Getting Started" }).first()).toBeVisible();
  });

  test("getting started page renders content", async ({ page }) => {
    await page.goto("/docs/getting-started");
    await expect(page.getByRole("article")).toBeVisible();
  });

  test("docs sidebar contains language sections", async ({ page }) => {
    await page.goto("/docs");
    await expect(page.getByRole("link", { name: "TypeScript" })).toBeVisible();
    await expect(page.getByRole("link", { name: "Rust" })).toBeVisible();
  });

  test("navigating from landing to docs works", async ({ page }) => {
    await page.goto("/");
    await page.getByRole("link", { name: "Get Started" }).click();
    await expect(page).toHaveURL(/\/docs\/getting-started/);
    await expect(page.getByRole("article")).toBeVisible();
  });
});
