import { expect, test } from "@playwright/test";

type Sample = {
  graphReadyMs: number;
  layoutSwitchMs: number;
  classificationCount: number;
  graphNodeCount: number;
  iucrNodeCount: number;
  edgeCount: number;
  hardwareConcurrency: number;
  devicePixelRatio: number;
};

const sampleCount = 5;
const viewport = { width: 1440, height: 900 };

const summary = (values: number[]) => {
  const ordered = [...values].sort((a, b) => a - b);
  return {
    median_ms: Math.round(ordered[Math.floor(ordered.length / 2)] * 10) / 10,
    p95_ms: Math.round(ordered[Math.ceil(ordered.length * 0.95) - 1] * 10) / 10,
  };
};

test("atlas benchmark records graph readiness and layout timings", async ({
  browser,
}) => {
  test.setTimeout(120_000);
  const samples: Sample[] = [];

  for (let index = 0; index < sampleCount; index += 1) {
    const context = await browser.newContext({ viewport });
    try {
      const page = await context.newPage();
      await page.addInitScript(() => {
        performance.mark("atlas-benchmark-start");
      });
      await page.goto("/");
      await page.waitForFunction(() => {
        const text = document.querySelector(".graph-sub")?.textContent ?? "";
        const match = text.match(/Explore ([\d,]+) IUCR codes/);
        const classifications = Number(match?.[1]?.replaceAll(",", ""));
        return (
          classifications > 0 &&
          document.querySelectorAll('.graph-canvas [data-node-id^="iucr:"]')
            .length >= classifications
        );
      });

      const beforeLayout = await page.evaluate(() => {
        const start = performance.getEntriesByName("atlas-benchmark-start")[0];
        const text = document.querySelector(".graph-sub")?.textContent ?? "";
        const match = text.match(/Explore ([\d,]+) IUCR codes/);
        return {
          graphReadyMs: performance.now() - start.startTime,
          classificationCount: Number(match?.[1]?.replaceAll(",", "")),
          graphNodeCount: document.querySelectorAll(
            ".graph-canvas [data-node-id]",
          ).length,
          iucrNodeCount: document.querySelectorAll(
            '.graph-canvas [data-node-id^="iucr:"]',
          ).length,
          edgeCount: document.querySelectorAll(".graph-canvas path").length,
          hardwareConcurrency: navigator.hardwareConcurrency,
          devicePixelRatio: window.devicePixelRatio,
        };
      });

      const layoutLabel = page.locator(".control-title .tiny").first();
      await page.evaluate(() => performance.mark("atlas-layout-start"));
      await page.getByRole("button", { name: "Taxonomy tree" }).click();
      await expect(layoutLabel).toHaveText("Taxonomy tree");
      const layoutSwitchMs = await page.evaluate(
        () =>
          performance.now() -
          performance.getEntriesByName("atlas-layout-start")[0].startTime,
      );

      samples.push({
        ...beforeLayout,
        graphReadyMs: Math.round(beforeLayout.graphReadyMs * 10) / 10,
        layoutSwitchMs: Math.round(layoutSwitchMs * 10) / 10,
      });
    } finally {
      await context.close();
    }
  }

  expect(samples).toHaveLength(sampleCount);
  expect(
    samples.every(
      (sample) => sample.iucrNodeCount === sample.classificationCount,
    ),
  ).toBe(true);
  expect(samples.every((sample) => sample.edgeCount > 0)).toBe(true);

  console.log(
    `[atlas-benchmark] ${JSON.stringify({
      schema_version: 1,
      measured_at: new Date().toISOString(),
      browser: `Chromium ${browser.version()}`,
      platform: process.platform,
      architecture: process.arch,
      viewport,
      samples: sampleCount,
      catalog_classifications: samples[0].classificationCount,
      graph_nodes: samples[0].graphNodeCount,
      iucr_nodes: samples[0].iucrNodeCount,
      graph_edges: samples[0].edgeCount,
      hardware_concurrency: samples[0].hardwareConcurrency,
      device_pixel_ratio: samples[0].devicePixelRatio,
      graph_ready: summary(samples.map((sample) => sample.graphReadyMs)),
      layout_switch: summary(samples.map((sample) => sample.layoutSwitchMs)),
    })}`,
  );
});
