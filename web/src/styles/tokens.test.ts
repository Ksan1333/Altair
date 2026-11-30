import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { expect, it } from "vitest";

// 色と形の決まりの正は docs/design/tokens.css。web/src にはその写しを置く（docs/design/README.md）。食い違ったら写し直す
it("tokens.css は docs/design の写しと同じ", () => {
  const read = (rel: string) => readFileSync(fileURLToPath(new URL(rel, import.meta.url)), "utf8").replace(/\r\n/g, "\n");
  expect(read("./tokens.css")).toBe(read("../../../docs/design/tokens.css"));
});
