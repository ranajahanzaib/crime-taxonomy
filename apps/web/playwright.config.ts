import { defineConfig, devices } from "@playwright/test";
import path from "node:path";

const localWranglerDir = path.resolve(process.cwd(), "../../.wrangler");

export default defineConfig({
  testDir: "./e2e",
  fullyParallel: true,
  reporter: "list",
  use: {
    baseURL: "http://127.0.0.1:3001",
    trace: "retain-on-failure",
  },
  projects: [{ name: "chromium", use: { ...devices["Desktop Chrome"] } }],
  webServer: {
    command:
      "../../node_modules/.bin/wrangler dev --config ../../wrangler.jsonc --local --port 3001",
    url: "http://127.0.0.1:3001",
    reuseExistingServer: !process.env.CI,
    timeout: 120_000,
    env: {
      PORT: "3001",
      XDG_CONFIG_HOME: path.join(localWranglerDir, "config"),
      XDG_CACHE_HOME: path.join(localWranglerDir, "cache"),
      WRANGLER_LOG_PATH: path.join(localWranglerDir, "logs"),
    },
  },
});
