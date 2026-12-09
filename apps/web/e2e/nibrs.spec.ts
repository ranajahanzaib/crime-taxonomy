import { expect, test } from "@playwright/test";
import { readFile } from "node:fs/promises";

function parseCsv(content: string): string[][] {
  const rows: string[][] = [];
  let row: string[] = [];
  let field = "";
  let quoted = false;

  for (let index = 0; index < content.length; index += 1) {
    const character = content[index];
    if (quoted) {
      if (character === '"' && content[index + 1] === '"') {
        field += '"';
        index += 1;
      } else if (character === '"') {
        quoted = false;
      } else {
        field += character;
      }
    } else if (character === '"' && field === "") {
      quoted = true;
    } else if (character === ",") {
      row.push(field);
      field = "";
    } else if (character === "\n") {
      row.push(field);
      rows.push(row);
      row = [];
      field = "";
    } else {
      field += character;
    }
  }

  if (row.length > 0 || field.length > 0) {
    row.push(field);
    rows.push(row);
  }
  return rows;
}

test("NIBRS CSV preserves the complete filtered source record", async ({
  page,
}) => {
  await page.goto("/nibrs");
  await expect(
    page.getByRole("heading", { name: "NIBRS offense catalog" }),
  ).toBeVisible();
  await page
    .getByRole("combobox", { name: "Filter by NIBRS group" })
    .selectOption("B");
  await page
    .getByRole("textbox", { name: "Search NIBRS classifications" })
    .fill("90Z");
  await expect(page.locator(".research-meta")).toContainText(
    "1 of 81 offense codes",
  );

  const downloadPromise = page.waitForEvent("download");
  await page.getByRole("button", { name: "Export filtered CSV" }).click();
  const download = await downloadPromise;
  expect(download.suggestedFilename()).toBe("fbi-nibrs-2025.0.csv");
  const filePath = await download.path();
  expect(filePath).not.toBeNull();

  const [header, ...records] = parseCsv(await readFile(filePath!, "utf8"));
  expect(header).toEqual([
    "namespace",
    "release",
    "code",
    "name",
    "group",
    "category",
    "crime_against",
    "federal_tribal_only",
    "converted_to",
    "definition",
    "definition_section",
    "official_definition_available",
    "source_note",
    "status",
    "source_url",
  ]);
  expect(records).toHaveLength(1);
  const exported = Object.fromEntries(
    header.map((field, index) => [field, records[0][index]]),
  );
  expect(exported).toMatchObject({
    namespace: "fbi-nibrs",
    release: "2025.0",
    code: "90Z",
    name: "All Other Offenses",
    group: "B",
    category: "All Other Offenses",
    crime_against: "",
    federal_tribal_only: "false",
    converted_to: "",
    definition:
      "All crimes that are not Group A offenses and not included in one of the specifically named Group B crime categories listed previously.",
    definition_section: "2025.0 NIBRS User Manual, §2.4",
    official_definition_available: "true",
    source_note: "",
    status: "",
    source_url:
      "https://le.fbi.gov/file-repository/nibrs-user-manual-2025-0-062625.pdf",
  });
});
