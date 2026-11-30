// まだ作っていない画面
export function Placeholder({ title, text }: { title: string; text: string }) {
  return (
    <div className="page">
      <header className="page-head">
        <h1>{title}</h1>
      </header>
      <p className="sub">{text}</p>
    </div>
  );
}
