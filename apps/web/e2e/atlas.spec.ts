import { expect, test } from "@playwright/test";
import { readFile } from "node:fs/promises";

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

test("atlas graph supports spatial keyboard navigation with one tab stop", async ({ page }) => {
  await page.goto("/");

  const graph = page.locator(".graph-canvas");
  await expect(graph).toHaveAttribute("aria-label", "Interactive graph of Chicago IUCR classifications and observed Chicago-published FBI code associations");
  const nodes = graph.locator("[data-node-id]");
  const firstNode = nodes.first();
  const lastNode = nodes.last();
  await expect(graph).toHaveAttribute("aria-describedby", "graph-keyboard-instructions");
  await expect(firstNode).toHaveAttribute("tabindex", "0");
  await expect(graph.locator('[tabindex="0"]')).toHaveCount(1);

  const firstId = await firstNode.getAttribute("data-node-id");
  await firstNode.focus();
  await page.keyboard.press("ArrowRight");
  await expect(graph.locator(":focus")).not.toHaveAttribute("data-node-id", firstId!);
  await expect(graph.locator('[tabindex="0"]')).toHaveCount(1);

  await page.keyboard.press("End");
  await expect(lastNode).toBeFocused();
  await page.keyboard.press("Home");
  await expect(firstNode).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByText("IUCR primary description", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Close inspector" }).click();
  await firstNode.focus();
  await page.keyboard.press("Space");
  await expect(page.getByText("IUCR primary description", { exact: true })).toBeVisible();

  const familySelect = page.getByRole("combobox", { name: "Classification family" });
  await familySelect.selectOption({ index: 1 });
  await expect(graph.locator('[tabindex="0"]')).toHaveCount(1);
  await expect(graph.locator(":focus")).toHaveCount(0);
});

test("atlas inspector exposes observed code relationships and empty states", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Browse classifications as a table" }).click();

  await page.getByRole("button", { name: /^Inspect IUCR 0110:/ }).click();
  await expect(page.locator(".sr-only")).toContainText("1 observed Chicago-published FBI code pair.");
  const associations = page.getByRole("list", { name: "Observed associations for IUCR 0110" });
  const association = associations.getByRole("listitem").filter({ hasText: "01A" });
  await expect(association).toContainText("Chicago-published FBI code");
  await expect(association).toContainText("14,367 grouped records");
  await expect(page.getByText("These record associations describe co-occurrence; they do not establish semantic equivalence between classification systems.")).toBeVisible();

  await page.getByRole("button", { name: /^Inspect IUCR 0491:/ }).click();
  await expect(page.getByText("No grouped source records with a usable Chicago-published FBI field were observed for this IUCR code.")).toBeVisible();
});

test("label density slider exposes its name and current percentage", async ({ page }) => {
  await page.goto("/");

  const slider = page.getByRole("slider", { name: "Label density" });
  await expect(slider).toHaveAttribute("aria-valuetext", "38 percent");
  await slider.focus();
  await page.keyboard.press("ArrowRight");
  await expect(slider).toHaveAttribute("aria-valuetext", "39 percent");
});

test("Escape closes the atlas table and returns focus to its toggle", async ({ page }) => {
  await page.goto("/");
  const tableToggle = page.getByRole("button", { name: "Browse classifications as a table" });
  await tableToggle.click();

  const firstSelection = page.getByRole("button", { name: /^Inspect IUCR / }).first();
  await firstSelection.focus();
  await page.keyboard.press("Escape");

  await expect(page.getByRole("table")).toBeHidden();
  await expect(tableToggle).toBeFocused();
});

test("atlas exports the current graph as a documented SVG", async ({ page }) => {
  await page.goto("/");

  const downloadPromise = page.waitForEvent("download");
  await page.getByRole("button", { name: "Export graph as SVG" }).click();
  const download = await downloadPromise;
  expect(download.suggestedFilename()).toMatch(/^crime-taxonomy-atlas-.*\.svg$/);

  const filePath = await download.path();
  expect(filePath).not.toBeNull();
  const svg = await readFile(filePath!, "utf8");
  expect(svg).toContain("Crime Taxonomy classification atlas");
  expect(svg).toContain("Source snapshot retrieved");
  expect(svg).toContain("Observed co-occurrence · not equivalence");
  const parsed = await page.evaluate((contents) => {
    const document = new DOMParser().parseFromString(contents, "image/svg+xml");
    return {
      root: document.documentElement.localName,
      parseError: document.querySelector("parsererror")?.textContent,
    };
  }, svg);
  expect(parsed.root).toBe("svg");
  expect(parsed.parseError).toBeUndefined();
});

test("atlas exports a high-resolution PNG", async ({ page }) => {
  await page.goto("/");

  const downloadPromise = page.waitForEvent("download");
  await page.getByRole("button", { name: "Export graph as PNG" }).click();
  const download = await downloadPromise;
  expect(download.suggestedFilename()).toMatch(/^crime-taxonomy-atlas-.*\.png$/);

  const filePath = await download.path();
  expect(filePath).not.toBeNull();
  const png = await readFile(filePath!);
  expect([...png.subarray(0, 8)]).toEqual([137, 80, 78, 71, 13, 10, 26, 10]);
  expect(png.readUInt32BE(16)).toBe(3120);
  expect(png.readUInt32BE(20)).toBe(2280);
  expect(png.length).toBeGreaterThan(10_000);
});

test("atlas exports the filtered graph as valid GraphML", async ({ page }) => {
  await page.route("**/data/iucr.json", (route) =>
    route.fulfill({
      contentType: "application/json",
      body: JSON.stringify([
        {
          iucr: "1212",
          primary_description: "THEFT & <PROPERTY>",
          secondary_description: 'ENTRY "FORCIBLE"',
          index_code: "I",
          active: true,
        },
        {
          iucr: "3434",
          primary_description: "ROBBERY",
          secondary_description: "STRONG ARM",
          index_code: "N",
          active: true,
        },
      ]),
    }),
  );
  await page.route("**/data/observations.json", (route) =>
    route.fulfill({
      contentType: "application/json",
      body: JSON.stringify([
        { iucr: "1212", fbi_code: "01A", year: 2020, records: 17 },
      ]),
    }),
  );
  await page.route("**/data/manifest.json", (route) =>
    route.fulfill({
      contentType: "application/json",
      body: JSON.stringify({ retrieved_at: "2026-04-03T12:00:00Z" }),
    }),
  );

  await page.goto("/");
  await expect(page.locator(".graph-sub")).toContainText("Explore 2 IUCR codes");
  const graph = page.locator(".graph-canvas");
  const initialNodeCount = await graph.locator("[data-node-id]").count();
  await page.getByRole("textbox", { name: "Search classifications" }).fill("1212");
  await expect(graph.locator("[data-node-id]")).toHaveCount(3);
  expect(await graph.locator("[data-node-id]").count()).toBeLessThan(initialNodeCount);

  const downloadPromise = page.waitForEvent("download");
  await page.getByRole("button", { name: "Export graph as GraphML" }).click();
  const download = await downloadPromise;
  expect(download.suggestedFilename()).toMatch(/^crime-taxonomy-atlas-.*\.graphml$/);

  const filePath = await download.path();
  expect(filePath).not.toBeNull();
  const graphMl = await readFile(filePath!, "utf8");
  expect(graphMl).toContain("THEFT &amp; &lt;PROPERTY&gt;");
  const parsed = await page.evaluate((contents) => {
    const xml = new DOMParser().parseFromString(contents, "application/xml");
    const namespace = "http://graphml.graphdrawing.org/xmlns";
    const graphElement = xml.getElementsByTagNameNS(namespace, "graph")[0];
    const nodes = [...xml.getElementsByTagNameNS(namespace, "node")];
    const edges = [...xml.getElementsByTagNameNS(namespace, "edge")];
    const value = (element: Element, key: string) =>
      [...element.children].find((child) => child.localName === "data" && child.getAttribute("key") === key)?.textContent;
    const observedEdge = edges.find((edge) => value(edge, "relationship_kind") === "observed");
    return {
      root: xml.documentElement.localName,
      parseError: xml.querySelector("parsererror")?.textContent,
      nodeCount: nodes.length,
      edgeCount: edges.length,
      sourceDate: value(graphElement, "source_retrieved_at"),
      labels: nodes.map((node) => value(node, "node_label")),
      observedCount: observedEdge && value(observedEdge, "observed_records"),
      observedSemantics: observedEdge && value(observedEdge, "relationship_semantics"),
      hasUnfilteredNode: nodes.some((node) => node.getAttribute("id") === "iucr:3434"),
    };
  }, graphMl);
  expect(parsed.root).toBe("graphml");
  expect(parsed.parseError).toBeUndefined();
  expect(parsed.nodeCount).toBe(3);
  expect(parsed.edgeCount).toBe(2);
  expect(parsed.sourceDate).toBe("2026-04-03T12:00:00Z");
  expect(parsed.labels).toContain('THEFT & <PROPERTY> — ENTRY "FORCIBLE"');
  expect(parsed.observedCount).toBe("17");
  expect(parsed.observedSemantics).toContain("not semantic equivalence");
  expect(parsed.hasUnfilteredNode).toBe(false);
});

test("core research routes render their page heading", async ({ page }) => {
  for (const route of ["/explore", "/crosswalk", "/crosswalk/matrix", "/ambiguities"]) {
    const response = await page.goto(route);
    expect(response?.ok(), `${route} should return a successful response`).toBeTruthy();
    await expect(page.getByRole("heading", { level: 1 }).first()).toBeVisible();
  }
});

test("taxonomy browser exports filtered catalog rows with source provenance", async ({ page }) => {
  await page.route("**/data/iucr.json", (route) =>
    route.fulfill({
      contentType: "application/json",
      body: JSON.stringify([
        {
          iucr: "1212",
          primary_description: 'THEFT, "OTHER"\nTYPE',
          secondary_description: 'VALUE, "HIGH"',
          index_code: "I",
          active: true,
        },
        {
          iucr: "3434",
          primary_description: "BATTERY",
          secondary_description: "SIMPLE",
          index_code: "N",
          active: false,
        },
      ]),
    }),
  );
  await page.route("**/data/observations.json", (route) =>
    route.fulfill({ contentType: "application/json", body: "[]" }),
  );
  await page.route("**/data/manifest.json", (route) =>
    route.fulfill({
      contentType: "application/json",
      body: JSON.stringify({
        retrieved_at: "2026-04-03T12:00:00Z",
        sources: {
          chicago_iucr_catalog: {
            dataset_id: "iucr-test",
            title: "Test catalog",
            catalog_snapshot: {
              file: "data/raw/catalog.json",
              sha256: "a".repeat(64),
              source_url: "https://example.test/catalog",
            },
          },
        },
      }),
    }),
  );

  await page.goto("/explore");
  await expect(page.getByText("2 of 2 current IUCR catalog entries")).toBeVisible();
  await page.getByRole("textbox", { name: "Filter classifications" }).fill("1212");
  await expect(page.getByText("1 of 2 current IUCR catalog entries")).toBeVisible();

  const downloadPromise = page.waitForEvent("download");
  await page.getByRole("button", { name: "Export filtered catalog CSV" }).click();
  const download = await downloadPromise;
  expect(download.suggestedFilename()).toBe("chicago-iucr-catalog-20260403-filtered.csv");

  const filePath = await download.path();
  expect(filePath).not.toBeNull();
  const csv = await readFile(filePath!, "utf8");
  expect(csv).toContain('"iucr","primary_description","secondary_description","index_code","active","source_dataset_id"');
  expect(csv).toContain('"1212","THEFT, ""OTHER""\nTYPE","VALUE, ""HIGH""","I","true"');
  expect(csv).toContain('"iucr-test","Test catalog","data/raw/catalog.json"');
  expect(csv).toContain(`"${"a".repeat(64)}","https://example.test/catalog","2026-04-03T12:00:00Z"`);
  expect(csv).not.toContain("3434");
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
