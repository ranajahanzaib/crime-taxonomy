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

test("atlas table selection works with Enter and Space", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Browse classifications as a table" }).click();

  const firstSelection = page.getByRole("button", { name: /^Inspect IUCR / }).first();
  await expect(firstSelection).toBeVisible();
  await firstSelection.focus();
  await page.keyboard.press("Enter");
  await expect(page.getByText("Chicago IUCR classification")).toBeVisible();

  await page.getByRole("button", { name: "Close inspector" }).click();
  await firstSelection.focus();
  await page.keyboard.press("Space");
  await expect(page.getByText("Chicago IUCR classification")).toBeVisible();
});

test("core research routes render their page heading", async ({ page }) => {
  for (const route of ["/explore", "/crosswalk", "/crosswalk/matrix", "/ambiguities"]) {
    const response = await page.goto(route);
    expect(response?.ok(), `${route} should return a successful response`).toBeTruthy();
    await expect(page.getByRole("heading", { level: 1 }).first()).toBeVisible();
  }
});

test("atlas remains usable across the planned viewport widths", async ({ page }) => {
  await page.goto("/");
  await expect(page.locator(".graph-sub")).toContainText("Explore 434 IUCR codes");

  for (const width of [390, 768, 1024, 1440, 1920]) {
    await page.setViewportSize({ width, height: 900 });
    await expect(page.getByRole("heading", { name: "The classification atlas" })).toBeVisible();
    await expect(page.getByRole("button", { name: "Browse classifications as a table" })).toBeVisible();
    const dimensions = await page.evaluate(() => ({
      viewport: document.documentElement.clientWidth,
      content: document.documentElement.scrollWidth,
    }));
    expect(dimensions.content, `page should not overflow at ${width}px`).toBeLessThanOrEqual(dimensions.viewport);
  }

  await page.setViewportSize({ width: 390, height: 844 });
  await page.getByRole("button", { name: "Browse classifications as a table" }).click();
  const table = page.getByRole("table");
  await expect(table).toBeVisible();
  await table.locator("tbody tr").first().click();
  await expect(page.getByText("Chicago IUCR classification")).toBeVisible();
});
