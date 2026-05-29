import { defineConfig } from "vitest/config";

// Standalone test config: pure-logic unit tests (warp/effects/project helpers)
// run in the `node` environment with no DOM and no Solid JSX transform. UI
// component tests, if added later, can opt into jsdom per-file with a
// `// @vitest-environment jsdom` pragma.
export default defineConfig({
  test: {
    environment: "node",
    include: ["src/**/*.test.ts"],
  },
});
