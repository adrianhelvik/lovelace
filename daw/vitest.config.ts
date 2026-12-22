import { defineConfig } from "vitest/config";
import solid from "vite-plugin-solid";

// Pure-logic unit tests (warp/effects/project helpers) live in `*.test.ts`
// and run in the `node` environment with no DOM. UI component tests live in
// `*.test.tsx`, get the Solid JSX transform from the plugin below, and opt
// into jsdom per-file with a `// @vitest-environment jsdom` pragma.
export default defineConfig({
  plugins: [solid()],
  resolve: {
    // Component tests must load the browser (client) build of solid-js —
    // without this, vitest's node-leaning resolution picks the SSR build and
    // components silently render nothing.
    conditions: ["browser", "development"],
  },
  test: {
    // Node has an empty `localStorage` of its own, which hides the one in jsdom.
    execArgv: ["--no-experimental-webstorage"],
    environment: "node",
    include: ["src/**/*.test.ts", "src/**/*.test.tsx"],
    // Workflow tests render the whole App in jsdom and take a few seconds
    // alone, so the 5 s default fails them when every file runs at once.
    testTimeout: 20_000,
  },
});
