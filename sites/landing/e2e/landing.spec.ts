import { test, expect } from "@marginallyuseful/soll-playwright";

test.describe("landing page", () => {
  test("renders hero section with title and tagline", async ({ page }) => {
    await page.goto("/");
    await expect(page.locator("h1")).toContainText("SOLL");
    await expect(
      page.getByText("Static Import Graph Analyzer", { exact: true }),
    ).toBeVisible();
  });

  test("shows supported languages in hero", async ({ page }) => {
    await page.goto("/");
    await expect(page.getByText("TypeScript · Rust · Kotlin · PHP")).toBeVisible();
  });

  test("renders feature cards", async ({ page }) => {
    await page.goto("/");
    await expect(page.getByText("No False Negatives")).toBeVisible();
    await expect(page.getByText("Millisecond Analysis")).toBeVisible();
    await expect(page.getByText("Explainable Decisions")).toBeVisible();
  });

  test("has working Get Started link", async ({ page }) => {
    await page.goto("/");
    const link = page.getByRole("link", { name: "Get Started" });
    await expect(link).toHaveAttribute("href", "/docs/getting-started");
  });

  test("has working GitHub link in hero", async ({ page }) => {
    await page.goto("/");
    const link = page.getByRole("link", { name: "GitHub" }).first();
    await expect(link).toHaveAttribute("href", "https://github.com/marginallyuseful/soll");
  });

  test("renders code example section", async ({ page }) => {
    await page.goto("/");
    await expect(page.getByText("FIND AFFECTED FILES")).toBeVisible();
    await expect(page.getByText("cargo install soll")).toBeVisible();
  });

  test("renders footer with documentation links", async ({ page }) => {
    await page.goto("/");
    const footer = page.locator("footer");
    await expect(footer.getByText("Documentation")).toBeVisible();
    await expect(footer.getByText("Languages")).toBeVisible();
    await expect(footer.getByText("Community")).toBeVisible();
  });
});
