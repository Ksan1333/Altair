// Deneb のロゴ（設定の「見た目」で選んだアイコン B・A・C）。ナビ・ロック画面・空の会話に出す。
import { logoSrc, useLook } from "../lib/look";

export function AppLogo({ className, label }: { className: string; label?: string }) {
  const { icon } = useLook();
  return <img className={className} src={logoSrc(icon)} alt={label ?? ""} title={label} />;
}
