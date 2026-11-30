import { describe, expect, it } from "vitest";
import { ApiError, api } from "./api";

function fakeFetch(status: number, body: string) {
  const calls: { input: string; init?: RequestInit }[] = [];
  const fetcher = async (input: string, init?: RequestInit) => {
    calls.push({ input, init });
    return new Response(body, { status });
  };
  return { calls, fetcher };
}

describe("API を呼ぶ", () => {
  it("読むだけの呼び出しには X-Altair を付けない", async () => {
    const { calls, fetcher } = fakeFetch(200, '{"ok":true}');
    expect(await api("/api/me", {}, fetcher)).toEqual({ ok: true });
    expect(calls[0].init?.method).toBe("GET");
    expect(calls[0].init?.headers).toEqual({});
    expect(calls[0].init?.credentials).toBe("same-origin");
  });

  it("状態を変える呼び出しには X-Altair と JSON を付ける", async () => {
    const { calls, fetcher } = fakeFetch(200, '{"home":"simple"}');
    await api("/api/settings/look", { method: "PUT", body: { home: "simple" } }, fetcher);
    expect(calls[0].init?.headers).toEqual({ "X-Altair": "1", "Content-Type": "application/json" });
    expect(calls[0].init?.body).toBe('{"home":"simple"}');
  });

  it("断られたら、サーバーの日本語の理由で ApiError にする", async () => {
    const { fetcher } = fakeFetch(401, '{"error":{"code":"unauthorized","message":"ペアリングしてください"}}');
    const err = await api("/api/me", {}, fetcher).catch((e: unknown) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect(err).toMatchObject({ status: 401, code: "unauthorized", message: "ペアリングしてください" });
  });

  it("理由のない失敗と、つながらないときも日本語で伝える", async () => {
    const { fetcher } = fakeFetch(502, "Bad Gateway");
    await expect(api("/api/me", {}, fetcher)).rejects.toMatchObject({ status: 502, message: "Altair が答えませんでした（502）" });
    const offline = async () => {
      throw new TypeError("Failed to fetch");
    };
    await expect(api("/api/me", {}, offline)).rejects.toMatchObject({ status: 0, code: "offline" });
  });
});
