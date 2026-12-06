import { describe, expect, it } from "vitest";
import { strictest } from "./MultiRepoPicker";

describe("複数のリポジトリ", () => {
  it("送り先はいちばん厳しいものにそろえる", () => {
    expect(strictest(["open", "local", "open"])).toBe("local");
    expect(strictest(["open", "no_retention"])).toBe("no_retention");
    expect(strictest(["open"])).toBe("open");
    expect(strictest([])).toBe("open");
  });
});
