import { describe, expect, it } from "vitest";
import { parseLiveFrame } from "./liveFrame";

describe("parseLiveFrame", () => {
  it("作業と承認の両方を読む", () => {
    expect(parseLiveFrame('{"tasks":12,"approvals":34}')).toEqual({ tasks: 12, approvals: 34 });
  });

  it("変わった側だけを読む", () => {
    expect(parseLiveFrame('{"tasks":12}')).toEqual({ tasks: 12 });
    expect(parseLiveFrame('{"approvals":34}')).toEqual({ approvals: 34 });
  });

  it("壊れた JSON と空のものは読まない", () => {
    expect(parseLiveFrame("12")).toBeNull();
    expect(parseLiveFrame("{}")).toBeNull();
    expect(parseLiveFrame("{")).toBeNull();
    expect(parseLiveFrame('{"tasks":"12"}')).toBeNull();
  });
});
