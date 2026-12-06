// 窓のいちばん上の帯（Windows のタイトルバーの代わり）。Ksan1333 の PC アプリで共通の形（KsanHub・InstaVault・Notoha・Deneb）。
// 高さ 40px。左にアプリのアイコン（16px）と名前、右に最小化・最大化（元に戻す）・閉じる（幅 46px。閉じるは乗せると赤）。
// 空いている所をつかむと窓を動かせ、ダブルクリックで最大化・元に戻す。窓が裏にあるときは文字を薄くする。
// 縁での大きさ変更・影・画面の端へのスナップは Tauri（decorations: false）がそのまま付ける。
// 色は CSS 変数 --tb-bg・--tb-fg・--tb-muted で、各アプリのテーマから渡す（titlebar.css）。
import { useEffect, useState, type MouseEvent, type ReactNode } from 'react'
import type { Window as TauriWindow } from '@tauri-apps/api/window'
import './titlebar.css'

/** Tauri の窓（ブラウザで開いたときは無い）。窓の部品は使うときに読み込む */
async function currentWindow(): Promise<TauriWindow | null> {
  if (!('__TAURI_INTERNALS__' in window)) return null
  try {
    return (await import('@tauri-apps/api/window')).getCurrentWindow()
  } catch {
    return null
  }
}

export function TitleBar({ name, logo }: { name: string; logo: ReactNode }) {
  const [win, setWin] = useState<TauriWindow | null>(null)
  const [maximized, setMaximized] = useState(false)
  const [active, setActive] = useState(() => document.hasFocus())

  useEffect(() => {
    let gone = false
    currentWindow().then((w) => { if (!gone) setWin(w) })
    return () => { gone = true }
  }, [])

  useEffect(() => {
    const onFocus = () => setActive(true)
    const onBlur = () => setActive(false)
    window.addEventListener('focus', onFocus)
    window.addEventListener('blur', onBlur)
    if (!win) return () => { window.removeEventListener('focus', onFocus); window.removeEventListener('blur', onBlur) }
    let off: (() => void) | undefined
    let gone = false
    const check = () => { win.isMaximized().then((m) => { if (!gone) setMaximized(m) }).catch(() => {}) }
    check()
    win.onResized(check).then((f) => { if (gone) f(); else off = f }).catch(() => {})
    return () => {
      gone = true
      off?.()
      window.removeEventListener('focus', onFocus)
      window.removeEventListener('blur', onBlur)
    }
  }, [win])

  // 空いている所をつかんだら窓を動かす。2 回目の押しは最大化・元に戻す
  const grab = (event: MouseEvent<HTMLElement>) => {
    if (!win || event.button !== 0) return
    if (event.target instanceof Element && event.target.closest('button, a, input, select')) return
    event.preventDefault()
    if (event.detail === 2) win.toggleMaximize().catch(() => {})
    else win.startDragging().catch(() => {})
  }

  return (
    <header className={`ksan-titlebar${active ? '' : ' inactive'}`} onMouseDown={grab}>
      <div className="ksan-tb-brand">
        <span className="ksan-tb-logo" aria-hidden="true">{logo}</span>
        <span className="ksan-tb-name">{name}</span>
      </div>
      {win && (
        <div className="ksan-tb-controls">
          <button type="button" className="ksan-tb-ctl" aria-label="最小化" title="最小化" onClick={() => win.minimize().catch(() => {})}>
            <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
              <path d="M0 5.5h10" stroke="currentColor" strokeWidth="1" />
            </svg>
          </button>
          <button
            type="button"
            className="ksan-tb-ctl"
            aria-label={maximized ? '元に戻す' : '最大化'}
            title={maximized ? '元に戻す' : '最大化'}
            onClick={() => win.toggleMaximize().catch(() => {})}
          >
            {maximized ? (
              <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="1">
                <path d="M2.5 2.5V.5h7v7h-2" />
                <rect x=".5" y="2.5" width="7" height="7" />
              </svg>
            ) : (
              <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="1">
                <rect x=".5" y=".5" width="9" height="9" />
              </svg>
            )}
          </button>
          <button type="button" className="ksan-tb-ctl close" aria-label="閉じる" title="閉じる" onClick={() => win.close().catch(() => {})}>
            <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
              <path d="M.5.5l9 9M9.5.5l-9 9" stroke="currentColor" strokeWidth="1.1" />
            </svg>
          </button>
        </div>
      )}
    </header>
  )
}
