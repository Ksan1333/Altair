// S-04 プリセット。システムプロンプトと生成パラメータの編集。
import { open, save } from "@tauri-apps/plugin-dialog";
import { useEffect, useState } from "react";
import { Icon } from "../components/Icon";
import { useUi } from "../components/Modal";
import { PageHead, Section, SettingRow } from "../components/Page";
import { api, type GenParams, type ModelInfo, type Preset } from "../lib/api";
import { parseOptionalNumber } from "../lib/text";

type NumericKey = "temperature" | "top_p" | "top_k" | "repeat_penalty" | "num_ctx" | "seed";

const FIELDS: { key: NumericKey; label: string; step: string; hint: string }[] = [
  { key: "temperature", label: "temperature", step: "0.05", hint: "大きいほど多様に。既定 0.8 前後" },
  { key: "top_p", label: "top_p", step: "0.05", hint: "0〜1" },
  { key: "top_k", label: "top_k", step: "1", hint: "整数" },
  { key: "repeat_penalty", label: "repeat_penalty", step: "0.05", hint: "繰り返しの抑制" },
  { key: "num_ctx", label: "num_ctx", step: "1024", hint: "一度に扱える長さ。空欄は 16384。大きいほど VRAM を使う" },
  { key: "seed", label: "seed", step: "1", hint: "同じ結果を再現したいときに" },
];

const EMPTY_PARAMS: GenParams = {
  temperature: null,
  top_p: null,
  top_k: null,
  repeat_penalty: null,
  num_ctx: null,
  seed: null,
  think: null,
  num_predict: null,
};

interface Draft {
  id: string | null;
  name: string;
  systemPrompt: string;
  values: Record<NumericKey, string>;
  think: boolean | null;
  defaultForModel: string;
}

function toDraft(p: Preset | null): Draft {
  const params = p?.params ?? EMPTY_PARAMS;
  const values = Object.fromEntries(FIELDS.map((f) => [f.key, params[f.key]?.toString() ?? ""])) as Record<NumericKey, string>;
  return {
    id: p?.id ?? null,
    name: p?.name ?? "",
    systemPrompt: p?.systemPrompt ?? "",
    values,
    think: params.think ?? null,
    defaultForModel: p?.defaultForModel ?? "",
  };
}

export function PresetsScreen({ presets, models, onChanged }: { presets: Preset[]; models: ModelInfo[]; onChanged: () => void }) {
  const { confirm, toast } = useUi();
  const [draft, setDraft] = useState<Draft>(toDraft(null));
  const [selected, setSelected] = useState<string | null>(null);

  useEffect(() => {
    if (selected === null && presets.length > 0) {
      setSelected(presets[0].id);
      setDraft(toDraft(presets[0]));
    }
  }, [presets, selected]);

  function pick(p: Preset) {
    setSelected(p.id);
    setDraft(toDraft(p));
  }

  async function saveDraft() {
    const params: GenParams = { ...EMPTY_PARAMS, think: draft.think };
    for (const f of FIELDS) {
      const text = draft.values[f.key];
      const n = parseOptionalNumber(text);
      if (text.trim() !== "" && n === null) {
        toast(`${f.label} は数値で入力してください`, "error");
        return;
      }
      params[f.key] = n;
    }
    try {
      const saved = await api.presetSave(draft.id, {
        name: draft.name,
        systemPrompt: draft.systemPrompt,
        params,
        defaultForModel: draft.defaultForModel || null,
      });
      setSelected(saved.id);
      setDraft(toDraft(saved));
      onChanged();
      toast("保存しました");
    } catch (e) {
      toast(String(e), "error");
    }
  }

  async function remove() {
    if (!draft.id) return;
    const ok = await confirm({
      title: "プリセットを削除しますか？",
      body: `「${draft.name}」を削除します。使っている会話は「プリセットなし」になります。`,
      confirmLabel: "削除",
      danger: true,
    });
    if (!ok) return;
    try {
      await api.presetDelete(draft.id);
      setSelected(null);
      setDraft(toDraft(null));
      onChanged();
    } catch (e) {
      toast(String(e), "error");
    }
  }

  async function exportAll() {
    const path = await save({ defaultPath: "deneb-presets.json", filters: [{ name: "JSON", extensions: ["json"] }] });
    if (!path) return;
    await api.presetExport(path).then(() => toast("書き出しました")).catch((e) => toast(String(e), "error"));
  }

  async function importFile() {
    const path = await open({ multiple: false, filters: [{ name: "JSON", extensions: ["json"] }] });
    if (typeof path !== "string") return;
    try {
      const n = await api.presetImport(path);
      onChanged();
      toast(`${n} 件を取り込みました`);
    } catch (e) {
      toast(String(e), "error");
    }
  }

  return (
    <div className="page">
      <PageHead title="プリセット" desc="システムプロンプトと生成パラメータの組み合わせ。会話ごとに、入力欄から選べます。">
        <button className="btn small" onClick={importFile}>
          <Icon name="download" />
          JSON を取り込む
        </button>
        <button className="btn small" onClick={exportAll}>
          <Icon name="export" />
          JSON に書き出す
        </button>
      </PageHead>
      <div className="split">
        <nav className="pick-list" aria-label="プリセットの一覧">
          <button
            className="btn primary"
            onClick={() => {
              setSelected("");
              setDraft(toDraft(null));
            }}
          >
            <Icon name="add" />
            新しいプリセット
          </button>
          {presets.map((p) => (
            <button key={p.id} className="pick-item" aria-current={selected === p.id} onClick={() => pick(p)}>
              <span className="pick-title">{p.name}</span>
              {p.defaultForModel && <span className="pick-meta">{p.defaultForModel} の既定</span>}
            </button>
          ))}
        </nav>
        <div className="editor">
          <div className="editor-head">
            <h2 className={draft.name.trim() ? "editor-title break" : "editor-title draft"}>{draft.name.trim() || "新しいプリセット"}</h2>
            {draft.id && (
              <button className="icon-btn danger" aria-label="このプリセットを削除" title="削除" onClick={remove}>
                <Icon name="trash" />
              </button>
            )}
            <button className="btn primary" disabled={!draft.name.trim()} onClick={saveDraft}>
              <Icon name="check" />
              保存
            </button>
          </div>
          <div className="card stack">
            <label className="field">
              <span className="label">名前</span>
              <input className="input" value={draft.name} onChange={(e) => setDraft({ ...draft, name: e.target.value })} />
            </label>
            <label className="field">
              <span className="label">システムプロンプト</span>
              <textarea className="input" rows={8} value={draft.systemPrompt} onChange={(e) => setDraft({ ...draft, systemPrompt: e.target.value })} />
            </label>
          </div>
          <Section title="生成パラメータ" actions={<span className="sub">空欄の値はエンジンの既定に任せます</span>}>
            <div className="group">
              {FIELDS.map((f) => (
                <SettingRow key={f.key} title={<span className="mono">{f.label}</span>} desc={f.hint}>
                  <input
                    className="input mono short-input"
                    type="number"
                    step={f.step}
                    placeholder="既定"
                    aria-label={f.label}
                    value={draft.values[f.key]}
                    onChange={(e) => setDraft({ ...draft, values: { ...draft.values, [f.key]: e.target.value } })}
                  />
                </SettingRow>
              ))}
              <SettingRow title="思考" desc="思考に対応したモデルで、思考させるかどうか">
                <select
                  className="input"
                  aria-label="思考"
                  value={draft.think === null ? "" : String(draft.think)}
                  onChange={(e) => setDraft({ ...draft, think: e.target.value === "" ? null : e.target.value === "true" })}
                >
                  <option value="">モデルの既定</option>
                  <option value="true">する</option>
                  <option value="false">しない</option>
                </select>
              </SettingRow>
              <SettingRow title="既定にするモデル" desc="このモデルを選んだとき、自動でこのプリセットにする">
                <select
                  className="input wide-input"
                  aria-label="既定にするモデル"
                  value={draft.defaultForModel}
                  onChange={(e) => setDraft({ ...draft, defaultForModel: e.target.value })}
                >
                  <option value="">なし</option>
                  {draft.defaultForModel && !models.some((m) => m.name === draft.defaultForModel) && (
                    <option value={draft.defaultForModel}>{draft.defaultForModel}</option>
                  )}
                  {models.map((m) => (
                    <option key={m.name} value={m.name}>
                      {m.name}
                    </option>
                  ))}
                </select>
              </SettingRow>
            </div>
          </Section>
        </div>
      </div>
    </div>
  );
}
