import { expect, test } from "@playwright/test";

test("atlas opens the accessible catalog and selects a classification", async ({ page }) => {
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "The classification atlas" })).toBeVisible();
  await expect(page.locator(".graph-sub")).toContainText("Explore 434 IUCR codes");

  await page.getByRole("button", { name: "Browse classifications as a table" }).click();
  const table = page.getByRole("table");
  await expect(table).toBeVisible();
  await expect(table.locator("tbody tr").first()).toBeVisible();
  await table.locator("tbody tr").first().click();
  await expect(page.getByText("Chicago IUCR classification")).toBeVisible();
});

test("core research routes render their page heading", async ({ page }) => {
  for (const route of ["/explore", "/crosswalk", "/crosswalk/matrix", "/ambiguities"]) {
    const response = await page.goto(route);
    expect(response?.ok(), `${route} should return a successful response`).toBeTruthy();
    await expect(page.getByRole("heading", { level: 1 }).first()).toBeVisible();
  }
});
