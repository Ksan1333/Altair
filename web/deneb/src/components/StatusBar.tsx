// 窓の下の状態の帯（28px）。Deneb の性格（外部とつながらない）を、飾りでなく今の事実で出し続ける。
// 左から: 外との通信（ふだんは「外部とつながっていません」）、推論エンジン、VRAM（NVIDIA のときだけ）。
import { useEffect, useState } from "react";
import { api, onNetActivity, type EngineInfo, type EngineKind, type GpuStatus, type NetKind } from "../lib/api";

const NET_LABEL: Record<NetKind, string> = {
  huggingface: "Hugging Face と通信しています",
  github: "Ollama の配布元（GitHub）と通信しています",
  "model-pull": "Ollama がモデルを取っています",
};

const NET_TITLE: Record<NetKind, string> = {
  huggingface: "モデルを探すために、Hugging Face の検索を使っています。会話の内容は送りません",
  github: "Ollama を入れるために、公式の配布元（GitHub Releases）から取っています",
  "model-pull": "モデルを取っているのは Ollama です。Deneb 自身は外と通信していません",
};

/** 今、外と通信している処理の種類 */
function useNetActivity(): NetKind[] {
  const [kinds, setKinds] = useState<NetKind[]>([]);
  useEffect(() => {
    let alive = true;
    api
      .netActivity()
      .then((k) => alive && setKinds(k))
      .catch(() => {});
    const off = onNetActivity(setKinds);
    return () => {
      alive = false;
      off();
    };
  }, []);
  return kinds;
}

/** VRAM の使っている量と全体（NVIDIA のときだけ分かる）。窓が隠れている間は見に行かない */
function useVram(): GpuStatus["detected"] {
  const [gpu, setGpu] = useState<GpuStatus["detected"]>(null);
  useEffect(() => {
    let timer: ReturnType<typeof setInterval> | undefined;
    const read = () =>
      api
        .gpuInfo()
        .then((g) => setGpu(g.detected))
        .catch(() => setGpu(null));
    const arm = () => {
      clearInterval(timer);
      timer = document.hidden ? undefined : setInterval(read, 10_000);
    };
    const onVisibility = () => {
      if (!document.hidden) read();
      arm();
    };
    read();
    arm();
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, []);
  return gpu;
}

const gb = (bytes: number) => (bytes / 1024 ** 3).toFixed(1);

interface Props {
  engineKind: EngineKind;
  engine: EngineInfo | null;
  /** 必要なときに起動する設定で、まだ起動していない */
  engineIdle: boolean;
  engineStarting: boolean;
}

export function StatusBar({ engineKind, engine, engineIdle, engineStarting }: Props) {
  const net = useNetActivity();
  const vram = useVram();
  const name = engineKind === "ollama" ? "Ollama" : "llama.cpp server";

  let engineText: string;
  let engineTone: "good" | "bad" | "idle";
  if (engine) {
    engineText = `${name} 動いています`;
    engineTone = "good";
  } else if (engineStarting) {
    engineText = `${name} を起動しています`;
    engineTone = "idle";
  } else if (engineIdle) {
    engineText = `${name} は使うときに起動します`;
    engineTone = "idle";
  } else {
    engineText = `${name} につながりません`;
    engineTone = "bad";
  }

  const first = net[0];
  return (
    <footer className="statusbar" aria-label="状態">
      <span
        className={first ? "status-item net on" : "status-item net"}
        role="status"
        title={first ? NET_TITLE[first] : "Deneb は外と通信していません。会話はこの PC の中だけにあります"}
      >
        <span className="status-dot" aria-hidden="true" />
        {first ? NET_LABEL[first] + (net.length > 1 ? `（ほかに ${net.length - 1} 件）` : "") : "外部とつながっていません"}
      </span>
      <span className={`status-item engine tone-${engineTone}`} title={engine?.version ? `${name} ${engine.version}` : undefined}>
        <span className="status-dot" aria-hidden="true" />
        {engineText}
      </span>
      {vram && (
        <span className="status-item num" title={vram.name}>
          VRAM {gb(vram.vramTotal - vram.vramFree)} / {gb(vram.vramTotal)} GB
        </span>
      )}
    </footer>
  );
}
