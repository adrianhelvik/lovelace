import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { EFFECT_CATALOG } from "./effects";

// The DAW's MCP server (`lovelace-daw mcp`, `daw/src-tauri/src/mcp/`) embeds
// effectCatalog.json, because Rust cannot read effects.ts. This test keeps
// the two the same. After a change to EFFECT_CATALOG, write the file again:
//
//   UPDATE_EFFECT_CATALOG=1 pnpm vitest run src/effectCatalog.test.ts
const FILE = fileURLToPath(new URL("./effectCatalog.json", import.meta.url));

function exported(): string {
  return `${JSON.stringify(EFFECT_CATALOG, null, 2)}\n`;
}

describe("effectCatalog.json", () => {
  it("holds the same effects as EFFECT_CATALOG in effects.ts", () => {
    if (process.env.UPDATE_EFFECT_CATALOG) writeFileSync(FILE, exported());
    expect(readFileSync(FILE, "utf8"), "Run UPDATE_EFFECT_CATALOG=1 pnpm vitest run src/effectCatalog.test.ts").toBe(exported());
  });
});
