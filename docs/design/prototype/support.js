// デザインの台の .dc.html を、手元のヘッドレスの Chrome で描くための小さな代わり。
// 穴（{{ }}）・<sc-if>・<sc-for>・on* の関数・setState だけを扱う。本物の実行環境ではない。
(function () {
  'use strict';
  class DCLogic {
    constructor(props) { this.props = props || {}; this.state = undefined; }
    setState(patch) {
      const p = typeof patch === 'function' ? patch(this.state || {}, this.props) : patch;
      this.state = Object.assign({}, this.state || {}, p);
      if (window.__dcRender) window.__dcRender();
    }
    forceUpdate() { if (window.__dcRender) window.__dcRender(); }
  }
  window.DCLogic = DCLogic;

  const WHOLE = /^\s*\{\{\s*([^}]+?)\s*\}\}\s*$/;
  const HOLE = /\{\{\s*([^}]+?)\s*\}\}/g;
  const BOOL = new Set(['checked', 'disabled', 'selected', 'hidden', 'open', 'readonly', 'required']);
  function lookup(path, scope) {
    path = path.trim();
    if (path === 'true') return true;
    if (path === 'false') return false;
    if (path === 'null') return null;
    if (/^-?\d+(\.\d+)?$/.test(path)) return Number(path);
    let cur = scope;
    for (const part of path.split('.')) { if (cur == null) return undefined; cur = cur[part]; }
    return cur;
  }
  const interp = (s, scope) => s.replace(HOLE, (_, p) => { const v = lookup(p, scope); return v == null ? '' : String(v); });
  function kids(parent, scope) { for (const c of Array.from(parent.childNodes)) node(c, scope); }
  function node(n, scope) {
    if (n.nodeType === 3) { if (n.nodeValue.includes('{{')) n.nodeValue = interp(n.nodeValue, scope); return; }
    if (n.nodeType !== 1) return;
    const tag = n.tagName.toLowerCase();
    if (tag === 'sc-for') {
      const m = (n.getAttribute('list') || '').match(WHOLE);
      const list = (m && lookup(m[1], scope)) || [];
      const as = n.getAttribute('as') || 'item';
      const tmp = document.createElement('div');
      list.forEach((item, i) => {
        const s = Object.assign(Object.create(scope), { [as]: item, $index: i });
        const box = document.createElement('div');
        for (const c of Array.from(n.childNodes)) box.appendChild(c.cloneNode(true));
        kids(box, s);
        tmp.append(...Array.from(box.childNodes));
      });
      n.replaceWith(...Array.from(tmp.childNodes));
      return;
    }
    if (tag === 'sc-if') {
      const m = (n.getAttribute('value') || '').match(WHOLE);
      if (m && lookup(m[1], scope)) {
        const box = document.createElement('div');
        box.append(...Array.from(n.childNodes));
        kids(box, scope);
        n.replaceWith(...Array.from(box.childNodes));
      } else n.remove();
      return;
    }
    for (const a of Array.from(n.attributes)) {
      if (!a.value.includes('{{')) continue;
      const m = a.value.match(WHOLE);
      if (m) {
        const v = lookup(m[1], scope);
        if (a.name.startsWith('on') && typeof v === 'function') { const ev = a.name.slice(2); n.removeAttribute(a.name); n.addEventListener(ev === 'doubleclick' ? 'dblclick' : ev, v); continue; }
        if (BOOL.has(a.name)) { if (v) n.setAttribute(a.name, ''); else n.removeAttribute(a.name); if (a.name === 'checked') n.checked = !!v; continue; }
        n.setAttribute(a.name, v == null ? '' : String(v));
      } else n.setAttribute(a.name, interp(a.value, scope));
    }
    kids(n, scope);
  }
  function boot() {
    const script = document.querySelector('script[data-dc-script]');
    const decl = JSON.parse(script.getAttribute('data-props') || '{}');
    const props = {};
    for (const [k, v] of Object.entries(decl)) if (!k.startsWith('$') && v && 'default' in v) props[k] = v.default;
    new URLSearchParams(location.search).forEach((v, k) => { props[k] = v === 'true' ? true : v === 'false' ? false : v; });
    const Component = new Function('DCLogic', script.textContent + '\n;return Component;')(DCLogic);
    const inst = new Component(props);
    inst.props = props;
    const xdc = document.querySelector('x-dc');
    const helmet = xdc.querySelector('helmet');
    if (helmet) { for (const c of Array.from(helmet.childNodes)) document.head.appendChild(c); helmet.remove(); }
    const template = xdc.cloneNode(true);
    const host = document.createElement('div');
    host.id = 'dc-host';
    xdc.replaceWith(host);
    window.__dcRender = () => {
      const fresh = template.cloneNode(true);
      kids(fresh, inst.renderVals());
      host.replaceChildren(...Array.from(fresh.childNodes));
    };
    window.__dcRender();
    if (inst.componentDidMount) inst.componentDidMount();
    document.documentElement.setAttribute('data-dc-ready', '1');
  }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', boot); else boot();
})();
