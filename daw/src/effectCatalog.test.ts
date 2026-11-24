import { describe, expect, it } from "vitest";
import { EFFECT_CATALOG } from "./effects";
import saved from "./effectCatalog.json?raw";

// The DAW's MCP server (`lovelace-daw mcp`, `daw/src-tauri/src/mcp/`) embeds
// effectCatalog.json, because Rust cannot read effects.ts. This test keeps
// the two the same. After a change to EFFECT_CATALOG, write the file again:
//
//   UPDATE_EFFECT_CATALOG=1 pnpm vitest run src/effectCatalog.test.ts
function exported(): string {
  return `${JSON.stringify(EFFECT_CATALOG, null, 2)}\n`;
}

const env = (globalThis as { process?: { env: Record<string, string | undefined> } }).process?.env ?? {};

describe("effectCatalog.json", () => {
  it("holds the same effects as EFFECT_CATALOG in effects.ts", async () => {
    if (env.UPDATE_EFFECT_CATALOG) {
      // Typed as a plain string, so tsc does not look for Node's types, which this project does not install.
      const nodeFs: string = "node:fs";
      const fs = await import(/* @vite-ignore */ nodeFs) as { writeFileSync: (path: URL, data: string) => void };
      fs.writeFileSync(new URL("./effectCatalog.json", import.meta.url), exported());
      return;
    }
    expect(saved, "Run UPDATE_EFFECT_CATALOG=1 pnpm vitest run src/effectCatalog.test.ts").toBe(exported());
  });
});
