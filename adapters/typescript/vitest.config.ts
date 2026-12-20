import { defineConfig } from "vitest/config";

export default defineConfig({
  test: {
    include: ["test/**/*.test.ts"],
    // dist/ is built once here; test files must not rebuild it (see the file).
    globalSetup: ["test/global-setup.ts"],
    // The tests spawn tsc, eslint and vitest in temp projects; give them room.
    testTimeout: 120_000,
    hookTimeout: 120_000,
  },
});
