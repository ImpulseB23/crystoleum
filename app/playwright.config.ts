import { defineConfig } from "@playwright/test";

// The layout checks share one running copy of the app, so they run one at a time.
export default defineConfig({
  testDir: "tests",
  workers: 1,
  timeout: 90_000,
  reporter: "list",
});
