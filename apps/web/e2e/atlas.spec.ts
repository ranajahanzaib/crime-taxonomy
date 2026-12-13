import { expect, test } from "@playwright/test";
import { readFile } from "node:fs/promises";

test("atlas opens the accessible catalog and selects a classification", async ({
  page,
}) => {
  await page.goto("/");
  await expect(
    page.getByRole("heading", { name: "The classification atlas" }),
  ).toBeVisible();
  await expect(page.locator(".graph-sub")).toContainText(
    "Explore 434 IUCR codes",
  );

  await page
    .getByRole("button", { name: "Browse classifications as a table" })
    .click();
  const table = page.getByRole("table");
  await expect(table).toBeVisible();
  await expect(table.locator("tbody tr").first()).toBeVisible();
  await table.locator("tbody tr").first().click();
  await expect(page.getByText("Chicago IUCR classification")).toBeVisible();
});

test("atlas mobile panels respect the reduced-motion preference", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/");
  await expect
    .poll(() =>
      page.evaluate(
        () => matchMedia("(prefers-reduced-motion: reduce)").matches,
      ),
    )
    .toBe(true);

  const panelTransitionMs = (selector: string) =>
    page.locator(selector).evaluate((element) => {
      const duration =
        getComputedStyle(element).transitionDuration.split(",")[0];
      return Number.parseFloat(duration) * (duration.endsWith("ms") ? 1 : 1000);
    });

  for (const selector of [".side.left", ".side.right"]) {
    await expect.poll(() => panelTransitionMs(selector)).toBeLessThan(0.1);
  }

  await page.emulateMedia({ reducedMotion: "no-preference" });
  await expect
    .poll(() =>
      page.evaluate(
        () => matchMedia("(prefers-reduced-motion: reduce)").matches,
      ),
    )
    .toBe(false);
  for (const selector of [".side.left", ".side.right"]) {
    await expect.poll(() => panelTransitionMs(selector)).toBeGreaterThan(100);
  }
});

test("touch users can open, use, and close atlas controls", async ({
  browser,
}) => {
  const context = await browser.newContext({
    viewport: { width: 390, height: 844 },
    isMobile: true,
    hasTouch: true,
  });
  try {
    const page = await context.newPage();
    await page.goto("/");

    const openButton = page.getByRole("button", {
      name: "Open graph controls",
    });
    await expect(openButton).toHaveAttribute("aria-expanded", "false");
    await expect(openButton).toHaveAttribute("aria-controls", "atlas-controls");
    await openButton.tap();

    const closeButton = page.getByRole("button", {
      name: "Close graph controls",
    });
    await expect(closeButton).toHaveAttribute("aria-expanded", "true");
    const controls = page.locator("#atlas-controls");
    await expect(controls).toHaveClass(/open/);

    await controls.getByRole("button", { name: "Taxonomy tree" }).tap();
    await expect(controls.locator(".control-title .tiny").first()).toHaveText(
      "Taxonomy tree",
    );

    await closeButton.tap();
    const reopenedButton = page.getByRole("button", {
      name: "Open graph controls",
    });
    await expect(reopenedButton).toHaveAttribute("aria-expanded", "false");
    await expect(controls).not.toHaveClass(/open/);
  } finally {
    await context.close();
  }
});

test("touch selection opens the mobile inspector as a bottom sheet", async ({
  browser,
}) => {
  const context = await browser.newContext({
    viewport: { width: 390, height: 844 },
    isMobile: true,
    hasTouch: true,
  });
  try {
    const page = await context.newPage();
    await page.goto("/");
    await page
      .getByRole("button", { name: "Browse classifications as a table" })
      .tap();
    await page.getByRole("button", { name: /^Inspect IUCR 0110:/ }).tap();

    const inspector = page.locator("#classification-inspector");
    await expect(inspector).toHaveAttribute(
      "aria-label",
      "Classification inspector",
    );
    await expect(inspector).toHaveClass(/open/);
    await expect(
      inspector.getByText("Chicago IUCR classification", { exact: true }),
    ).toBeVisible();

    const geometry = await inspector.evaluate((element) => {
      const panel = element.getBoundingClientRect();
      const workspace = element.parentElement!.getBoundingClientRect();
      return {
        left: panel.left,
        top: panel.top,
        width: panel.width,
        position: getComputedStyle(element).position,
        bottom: getComputedStyle(element).bottom,
        workspaceTop: workspace.top,
        workspaceWidth: workspace.width,
      };
    });
    expect(geometry.left).toBeCloseTo(0, 0);
    expect(geometry.width).toBeCloseTo(geometry.workspaceWidth, 0);
    expect(geometry.position).toBe("fixed");
    expect(geometry.bottom).toBe("0px");
    expect(geometry.top).toBeGreaterThan(geometry.workspaceTop);

    await inspector.getByRole("button", { name: "Close inspector" }).tap();
    await expect(inspector).not.toHaveClass(/open/);
    await expect(
      inspector.getByText("Chicago IUCR classification", { exact: true }),
    ).toHaveCount(0);
  } finally {
    await context.close();
  }
});

test("tablet touch users can browse and inspect classifications from the list", async ({
  browser,
}) => {
  const context = await browser.newContext({
    viewport: { width: 768, height: 1024 },
    isMobile: true,
    hasTouch: true,
  });
  try {
    const page = await context.newPage();
    await page.goto("/");
    await expect(
      page.getByRole("heading", { name: "The classification atlas" }),
    ).toBeVisible();

    await page
      .getByRole("button", { name: "Browse classifications as a table" })
      .tap();
    const table = page.getByRole("table");
    await expect(table).toBeVisible();
    await table.getByRole("button", { name: /^Inspect IUCR 0110:/ }).tap();

    const inspector = page.locator("#classification-inspector");
    await expect(inspector).toHaveClass(/open/);
    await expect(
      inspector.getByText("Chicago IUCR classification", { exact: true }),
    ).toBeVisible();
    await expect
      .poll(() =>
        page.evaluate(
          () => document.documentElement.scrollWidth <= window.innerWidth,
        ),
      )
      .toBe(true);
  } finally {
    await context.close();
  }
});

test("relationship types have visible line-pattern and text cues", async ({
  page,
}) => {
  await page.goto("/");

  const legend = page.locator(".graph-legend");
  await expect(legend).toHaveAttribute(
    "aria-label",
    "Graph node and relationship legend",
  );
  await expect(legend).toContainText("Catalog family");
  await expect(legend).toContainText("Observed in records");
  await expect(legend.locator(".legend-line")).toHaveCSS(
    "border-top-style",
    "solid",
  );
  await expect(legend.locator(".legend-dash")).toHaveCSS(
    "border-top-style",
    "dashed",
  );
  await expect(
    page.getByRole("checkbox", { name: "Catalog hierarchy" }),
  ).toBeVisible();
  await expect(
    page.getByRole("checkbox", { name: "Observed associations" }),
  ).toBeVisible();
});

test("keyboard focus remains visible on standard interface controls", async ({
  page,
}) => {
  await page.goto("/");
  await page.keyboard.press("Tab");

  const focusedControl = page.locator(":focus-visible");
  await expect(focusedControl).toHaveCount(1);
  await expect
    .poll(() =>
      focusedControl.evaluate(
        (element) => getComputedStyle(element).outlineWidth,
      ),
    )
    .toBe("2px");
});

test("atlas table selection works with Enter and Space", async ({ page }) => {
  await page.goto("/");
  await page
    .getByRole("button", { name: "Browse classifications as a table" })
    .click();

  const firstSelection = page
    .getByRole("button", { name: /^Inspect IUCR / })
    .first();
  await expect(firstSelection).toBeVisible();
  await firstSelection.focus();
  await page.keyboard.press("Enter");
  await expect(page.getByText("Chicago IUCR classification")).toBeVisible();

  await page.getByRole("button", { name: "Close inspector" }).click();
  await firstSelection.focus();
  await page.keyboard.press("Space");
  await expect(page.getByText("Chicago IUCR classification")).toBeVisible();
});

test("atlas graph supports spatial keyboard navigation with one tab stop", async ({
  page,
}) => {
  await page.goto("/");

  const graph = page.locator(".graph-canvas");
  await expect(graph).toHaveAttribute(
    "aria-label",
    "Interactive graph of Chicago IUCR classifications and observed Chicago-published FBI code associations",
  );
  const nodes = graph.locator("[data-node-id]");
  const firstNode = nodes.first();
  const lastNode = nodes.last();
  await expect(graph).toHaveAttribute(
    "aria-describedby",
    "graph-keyboard-instructions",
  );
  await expect(firstNode).toHaveAttribute("tabindex", "0");
  await expect(graph.locator('[tabindex="0"]')).toHaveCount(1);

  const firstId = await firstNode.getAttribute("data-node-id");
  await firstNode.focus();
  await page.keyboard.press("ArrowRight");
  await expect(graph.locator(":focus")).not.toHaveAttribute(
    "data-node-id",
    firstId!,
  );
  await expect(graph.locator('[tabindex="0"]')).toHaveCount(1);

  await page.keyboard.press("End");
  await expect(lastNode).toBeFocused();
  await page.keyboard.press("Home");
  await expect(firstNode).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(
    page.getByText("IUCR primary description", { exact: true }),
  ).toBeVisible();
  await page.getByRole("button", { name: "Close inspector" }).click();
  await firstNode.focus();
  await page.keyboard.press("Space");
  await expect(
    page.getByText("IUCR primary description", { exact: true }),
  ).toBeVisible();

  const familySelect = page.getByRole("combobox", {
    name: "Classification family",
  });
  await familySelect.selectOption({ index: 1 });
  await expect(graph.locator('[tabindex="0"]')).toHaveCount(1);
  await expect(graph.locator(":focus")).toHaveCount(0);
});

test("touch pinches zoom the atlas graph within supported limits", async ({
  browser,
}) => {
  const context = await browser.newContext({
    viewport: { width: 390, height: 844 },
    isMobile: true,
    hasTouch: true,
  });
  try {
    const page = await context.newPage();
    await page.goto("/");
    const graph = page.locator(".graph-canvas");
    const graphGroup = graph.locator(":scope > g");
    const currentZoom = async () =>
      graphGroup.evaluate((element) => {
        const match = element
          .getAttribute("transform")
          ?.match(/scale\(([^)]+)\)/);
        return Number(match?.[1]);
      });

    const dispatchTouches = async (
      type: "touchstart" | "touchmove" | "touchend",
      points: number[],
    ) =>
      page.evaluate(
        ({ type, points }) => {
          const graphElement = document.querySelector(".graph-canvas")!;
          const touches = points.map(
            (x, index) =>
              new Touch({
                identifier: index,
                target: graphElement,
                clientX: x,
                clientY: 180,
              }),
          );
          graphElement.dispatchEvent(
            new TouchEvent(type, {
              bubbles: true,
              cancelable: true,
              touches: type === "touchend" ? [] : touches,
              targetTouches: type === "touchend" ? [] : touches,
              changedTouches: touches,
            }),
          );
        },
        { type, points },
      );

    expect(await currentZoom()).toBe(1);
    await dispatchTouches("touchstart", [100, 200]);
    await dispatchTouches("touchmove", [75, 225]);
    await expect.poll(currentZoom).toBeCloseTo(1.5);

    await dispatchTouches("touchmove", [25, 275]);
    await expect.poll(currentZoom).toBe(2.4);
    await dispatchTouches("touchmove", [149, 151]);
    await expect.poll(currentZoom).toBe(0.55);
    await dispatchTouches("touchend", []);
  } finally {
    await context.close();
  }
});

test("touch drag pans the atlas graph while node taps still select", async ({
  browser,
}) => {
  const context = await browser.newContext({
    viewport: { width: 390, height: 844 },
    isMobile: true,
    hasTouch: true,
  });
  try {
    const page = await context.newPage();
    await page.goto("/");
    const graph = page.locator(".graph-canvas");
    const graphGroup = graph.locator(":scope > g");
    const panOffset = async () =>
      graphGroup.evaluate((element) => {
        const match = element
          .getAttribute("transform")
          ?.match(/^translate\(([-\d.]+) ([-\d.]+)\)/);
        return { x: Number(match?.[1]), y: Number(match?.[2]) };
      });
    const dispatchTouch = async (
      type: "touchstart" | "touchmove" | "touchend",
      x: number | null,
      y: number | null,
    ) =>
      page.evaluate(
        ({ type, x, y }) => {
          const graphElement = document.querySelector(".graph-canvas")!;
          const touches =
            x === null || y === null
              ? []
              : [
                  new Touch({
                    identifier: 0,
                    target: graphElement,
                    clientX: x,
                    clientY: y,
                  }),
                ];
          graphElement.dispatchEvent(
            new TouchEvent(type, {
              bubbles: true,
              cancelable: true,
              touches,
              targetTouches: touches,
              changedTouches: touches,
            }),
          );
        },
        { type, x, y },
      );

    expect(await panOffset()).toEqual({ x: 0, y: 0 });
    await dispatchTouch("touchstart", 100, 100);
    await dispatchTouch("touchmove", 130, 145);
    await expect.poll(panOffset).toEqual({ x: 30, y: 45 });
    await dispatchTouch("touchend", null, null);

    await graph.locator("[data-node-id]").first().tap();
    await expect(page.locator("#classification-inspector")).toHaveClass(/open/);
  } finally {
    await context.close();
  }
});

test("atlas inspector exposes observed code relationships and empty states", async ({
  page,
}) => {
  await page.goto("/");
  await page
    .getByRole("button", { name: "Browse classifications as a table" })
    .click();

  await page.getByRole("button", { name: /^Inspect IUCR 0110:/ }).click();
  await expect(page.locator(".sr-only")).toContainText(
    "1 observed Chicago-published FBI code pair.",
  );
  const associations = page.getByRole("list", {
    name: "Observed associations for IUCR 0110",
  });
  const association = associations
    .getByRole("listitem")
    .filter({ hasText: "01A" });
  await expect(association).toContainText("Chicago-published FBI code");
  await expect(association).toContainText("14,367 grouped records");
  await expect(
    page.getByText(
      "These record associations describe co-occurrence; they do not establish semantic equivalence between classification systems.",
    ),
  ).toBeVisible();

  await page.getByRole("button", { name: /^Inspect IUCR 0491:/ }).click();
  await expect(
    page.getByText(
      "No grouped source records with a usable Chicago-published FBI field were observed for this IUCR code.",
    ),
  ).toBeVisible();
});

test("label density slider exposes its name and current percentage", async ({
  page,
}) => {
  await page.goto("/");

  const slider = page.getByRole("slider", { name: "Label density" });
  await expect(slider).toHaveAttribute("aria-valuetext", "38 percent");
  await slider.focus();
  await page.keyboard.press("ArrowRight");
  await expect(slider).toHaveAttribute("aria-valuetext", "39 percent");
});

test("Escape closes the atlas table and returns focus to its toggle", async ({
  page,
}) => {
  await page.goto("/");
  const tableToggle = page.getByRole("button", {
    name: "Browse classifications as a table",
  });
  await tableToggle.click();

  const firstSelection = page
    .getByRole("button", { name: /^Inspect IUCR / })
    .first();
  await firstSelection.focus();
  await page.keyboard.press("Escape");

  await expect(page.getByRole("table")).toBeHidden();
  await expect(tableToggle).toBeFocused();
});

test("atlas exports the current graph as a documented SVG", async ({
  page,
}) => {
  await page.goto("/");

  const downloadPromise = page.waitForEvent("download");
  await page.getByRole("button", { name: "Export graph as SVG" }).click();
  const download = await downloadPromise;
  expect(download.suggestedFilename()).toMatch(
    /^crime-taxonomy-atlas-.*\.svg$/,
  );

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
  expect(download.suggestedFilename()).toMatch(
    /^crime-taxonomy-atlas-.*\.png$/,
  );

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
  await expect(page.locator(".graph-sub")).toContainText(
    "Explore 2 IUCR codes",
  );
  const graph = page.locator(".graph-canvas");
  const initialNodeCount = await graph.locator("[data-node-id]").count();
  await page
    .getByRole("textbox", { name: "Search classifications" })
    .fill("1212");
  await expect(graph.locator("[data-node-id]")).toHaveCount(3);
  expect(await graph.locator("[data-node-id]").count()).toBeLessThan(
    initialNodeCount,
  );

  const downloadPromise = page.waitForEvent("download");
  await page.getByRole("button", { name: "Export graph as GraphML" }).click();
  const download = await downloadPromise;
  expect(download.suggestedFilename()).toMatch(
    /^crime-taxonomy-atlas-.*\.graphml$/,
  );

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
      [...element.children].find(
        (child) =>
          child.localName === "data" && child.getAttribute("key") === key,
      )?.textContent;
    const observedEdge = edges.find(
      (edge) => value(edge, "relationship_kind") === "observed",
    );
    return {
      root: xml.documentElement.localName,
      parseError: xml.querySelector("parsererror")?.textContent,
      nodeCount: nodes.length,
      edgeCount: edges.length,
      sourceDate: value(graphElement, "source_retrieved_at"),
      labels: nodes.map((node) => value(node, "node_label")),
      observedCount: observedEdge && value(observedEdge, "observed_records"),
      observedSemantics:
        observedEdge && value(observedEdge, "relationship_semantics"),
      hasUnfilteredNode: nodes.some(
        (node) => node.getAttribute("id") === "iucr:3434",
      ),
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
  for (const route of [
    "/explore",
    "/crosswalk",
    "/crosswalk/matrix",
    "/ambiguities",
  ]) {
    const response = await page.goto(route);
    expect(
      response?.ok(),
      `${route} should return a successful response`,
    ).toBeTruthy();
    await expect(page.getByRole("heading", { level: 1 }).first()).toBeVisible();
  }
});

test("taxonomy browser exports filtered catalog rows with source provenance", async ({
  page,
}) => {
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
  await expect(
    page.getByText("2 of 2 current IUCR catalog entries"),
  ).toBeVisible();
  await page
    .getByRole("textbox", { name: "Filter classifications" })
    .fill("1212");
  await expect(
    page.getByText("1 of 2 current IUCR catalog entries"),
  ).toBeVisible();

  const downloadPromise = page.waitForEvent("download");
  await page
    .getByRole("button", { name: "Export filtered catalog CSV" })
    .click();
  const download = await downloadPromise;
  expect(download.suggestedFilename()).toBe(
    "chicago-iucr-catalog-20260403-filtered.csv",
  );

  const filePath = await download.path();
  expect(filePath).not.toBeNull();
  const csv = await readFile(filePath!, "utf8");
  expect(csv).toContain(
    '"iucr","primary_description","secondary_description","index_code","active","source_dataset_id"',
  );
  expect(csv).toContain(
    '"1212","THEFT, ""OTHER""\nTYPE","VALUE, ""HIGH""","I","true"',
  );
  expect(csv).toContain('"iucr-test","Test catalog","data/raw/catalog.json"');
  expect(csv).toContain(
    `"${"a".repeat(64)}","https://example.test/catalog","2026-04-03T12:00:00Z"`,
  );
  expect(csv).not.toContain("3434");
});

test("crosswalk exports filtered observed pairs with provenance as JSON", async ({
  page,
}) => {
  await page.route("**/data/iucr.json", (route) =>
    route.fulfill({
      contentType: "application/json",
      body: JSON.stringify([
        {
          iucr: "0110",
          primary_description: "HOMICIDE",
          secondary_description: "FIRST DEGREE MURDER",
          index_code: "I",
          active: true,
        },
        {
          iucr: "0130",
          primary_description: "HOMICIDE",
          secondary_description: "SECOND DEGREE MURDER",
          index_code: "I",
          active: true,
        },
      ]),
    }),
  );
  await page.route("**/data/observations.json", (route) =>
    route.fulfill({
      contentType: "application/json",
      body: JSON.stringify([
        { iucr: "0110", fbi_code: "01A", year: 2020, records: 12 },
        { iucr: "0130", fbi_code: "01B", year: 2020, records: 5 },
      ]),
    }),
  );
  await page.route("**/data/manifest.json", (route) =>
    route.fulfill({
      contentType: "application/json",
      body: JSON.stringify({
        retrieved_at: "2026-05-02T09:30:00Z",
        sources: {
          chicago_iucr_catalog: {
            dataset_id: "c7ck-438e",
            title: "Chicago IUCR catalog",
            catalog_snapshot: {
              file: "data/raw/catalog.json",
              sha256: "c".repeat(64),
              source_url: "https://example.test/catalog",
            },
          },
          chicago_crime_observations: {
            dataset_id: "ijzp-q8t2",
            aggregation: "count by IUCR, Chicago FBI field, and year",
            source_snapshot: {
              file: "data/raw/observations.json",
              sha256: "d".repeat(64),
              source_url: "https://example.test/observations",
            },
          },
        },
      }),
    }),
  );

  await page.goto("/crosswalk");
  await expect(
    page.getByText("2 observed IUCR / Chicago FBI code pairs"),
  ).toBeVisible();
  await page
    .getByRole("textbox", { name: "Filter classifications" })
    .fill("01A");
  await expect(
    page.getByText("1 observed IUCR / Chicago FBI code pairs"),
  ).toBeVisible();

  const downloadPromise = page.waitForEvent("download");
  await page.getByRole("button", { name: "Export JSON" }).click();
  const download = await downloadPromise;
  expect(download.suggestedFilename()).toBe(
    "chicago-observed-crosswalk-20260502-filtered.json",
  );

  const filePath = await download.path();
  expect(filePath).not.toBeNull();
  const payload = JSON.parse(await readFile(filePath!, "utf8"));
  expect(payload.export_type).toBe("observed_crosswalk");
  expect(payload.filters.query).toBe("01A");
  expect(payload.retrieval_date).toBe("2026-05-02T09:30:00Z");
  expect(payload.provenance.catalog.dataset_id).toBe("c7ck-438e");
  expect(payload.provenance.catalog.sha256).toBe("c".repeat(64));
  expect(payload.provenance.observations.dataset_id).toBe("ijzp-q8t2");
  expect(payload.provenance.observations.sha256).toBe("d".repeat(64));
  expect(payload.items).toHaveLength(1);
  expect(payload.items[0]).toMatchObject({
    source: {
      system_id: "chicago-iucr",
      code: "0110",
      description: "FIRST DEGREE MURDER",
    },
    target: { system_id: "chicago-fbi-field", code: "01A" },
    relationship_type: "observed_association",
    observed_record_count: 12,
    evidence_type: "observed_records",
  });
  expect(payload.items[0].semantics).toContain(
    "not a semantic equivalence assertion",
  );
  expect(payload.semantics).toContain(
    "does not establish semantic equivalence",
  );
  expect(JSON.stringify(payload)).not.toContain("01B");
});

test("evidence exports filtered year groups and source provenance as CSV and JSON", async ({
  page,
}) => {
  await page.route("**/data/iucr.json", (route) =>
    route.fulfill({
      contentType: "application/json",
      body: JSON.stringify([
        {
          iucr: "0110",
          primary_description: "HOMICIDE",
          secondary_description: 'FIRST DEGREE, "MURDER"',
          index_code: "I",
          active: true,
        },
        {
          iucr: "0130",
          primary_description: "HOMICIDE",
          secondary_description: "SECOND DEGREE MURDER",
          index_code: "I",
          active: true,
        },
      ]),
    }),
  );
  await page.route("**/data/observations.json", (route) =>
    route.fulfill({
      contentType: "application/json",
      body: JSON.stringify([
        { iucr: "0110", fbi_code: "01A", year: 2020, records: 12 },
        { iucr: "0110", fbi_code: "01A", year: 2021, records: 9 },
        { iucr: "0130", fbi_code: "01B", year: 2020, records: 5 },
      ]),
    }),
  );
  await page.route("**/data/manifest.json", (route) =>
    route.fulfill({
      contentType: "application/json",
      body: JSON.stringify({
        retrieved_at: "2026-05-02T09:30:00Z",
        sources: {
          chicago_crime_observations: {
            dataset_id: "ijzp-q8t2",
            aggregation: "count by IUCR, Chicago FBI field, and year",
            source_snapshot: {
              file: "data/raw/observations.json",
              sha256: "d".repeat(64),
              source_url: "https://example.test/observations",
            },
          },
        },
      }),
    }),
  );

  await page.goto("/evidence");
  await page
    .getByRole("textbox", { name: "Filter classifications" })
    .fill("01A");
  const tableRows = page.getByRole("table").locator("tbody tr");
  await expect(tableRows).toHaveCount(2);

  const downloadPromise = page.waitForEvent("download");
  await page.getByRole("button", { name: "Export evidence CSV" }).click();
  const download = await downloadPromise;
  expect(download.suggestedFilename()).toBe(
    "chicago-observation-evidence-20260502-filtered.csv",
  );

  const filePath = await download.path();
  expect(filePath).not.toBeNull();
  const csv = await readFile(filePath!, "utf8");
  expect(csv.split("\r\n")).toHaveLength(3);
  expect(csv).toContain(
    '"iucr","primary_description","secondary_description","chicago_published_fbi_code","reporting_year","grouped_records"',
  );
  expect(csv).toContain(
    '"0110","HOMICIDE","FIRST DEGREE, ""MURDER""","01A","2020","12"',
  );
  expect(csv).toContain(
    '"0110","HOMICIDE","FIRST DEGREE, ""MURDER""","01A","2021","9"',
  );
  expect(csv).toContain(
    '"ijzp-q8t2","count by IUCR, Chicago FBI field, and year","data/raw/observations.json"',
  );
  expect(csv).toContain(
    `"${"d".repeat(64)}","https://example.test/observations","2026-05-02T09:30:00Z"`,
  );
  expect(csv).toContain("not establish semantic equivalence");
  expect(csv).not.toContain("0130");

  const jsonDownloadPromise = page.waitForEvent("download");
  await page.getByRole("button", { name: "Export JSON" }).click();
  const jsonDownload = await jsonDownloadPromise;
  expect(jsonDownload.suggestedFilename()).toBe(
    "chicago-observation-evidence-20260502-filtered.json",
  );
  const jsonPath = await jsonDownload.path();
  expect(jsonPath).not.toBeNull();
  const payload = JSON.parse(await readFile(jsonPath!, "utf8"));
  expect(payload).toMatchObject({
    export_type: "chicago_observation_evidence",
    schema_version: 1,
    filters: { query: "01A", row_limit: 2500 },
    retrieved_at: "2026-05-02T09:30:00Z",
    provenance: {
      dataset_id: "ijzp-q8t2",
      aggregation: "count by IUCR, Chicago FBI field, and year",
      snapshot_file: "data/raw/observations.json",
      sha256: "d".repeat(64),
      source_url: "https://example.test/observations",
    },
  });
  expect(payload.items).toHaveLength(2);
  expect(
    payload.items.map(
      (item: { reporting_year: number }) => item.reporting_year,
    ),
  ).toEqual([2020, 2021]);
  expect(payload.items[0]).toMatchObject({
    iucr: "0110",
    primary_description: "HOMICIDE",
    secondary_description: 'FIRST DEGREE, "MURDER"',
    chicago_published_fbi_code: "01A",
    grouped_records: 12,
    evidence_type: "observed_records",
  });
  expect(payload.semantics).toContain(
    "does not establish semantic equivalence",
  );
  expect(JSON.stringify(payload)).not.toContain("0130");
});

test("atlas remains usable across the planned viewport widths", async ({
  page,
}) => {
  await page.goto("/");
  await expect(page.locator(".graph-sub")).toContainText(
    "Explore 434 IUCR codes",
  );

  for (const width of [320, 390, 768, 1024, 1440, 1920]) {
    await page.setViewportSize({ width, height: 900 });
    await expect(
      page.getByRole("heading", { name: "The classification atlas" }),
    ).toBeVisible();
    await expect(
      page.getByRole("button", { name: "Browse classifications as a table" }),
    ).toBeVisible();
    const dimensions = await page.evaluate(() => ({
      viewport: document.documentElement.clientWidth,
      content: document.documentElement.scrollWidth,
    }));
    expect(
      dimensions.content,
      `page should not overflow at ${width}px`,
    ).toBeLessThanOrEqual(dimensions.viewport);
  }

  await page.setViewportSize({ width: 390, height: 844 });
  await page
    .getByRole("button", { name: "Browse classifications as a table" })
    .click();
  const table = page.getByRole("table");
  await expect(table).toBeVisible();
  await table.locator("tbody tr").first().click();
  await expect(page.getByText("Chicago IUCR classification")).toBeVisible();
});
