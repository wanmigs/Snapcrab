// Shared helpers for all Snapcrab windows.
const T = window.__TAURI__;
const inv = (cmd, args) => T.core.invoke(cmd, args);
const win = T.window.getCurrentWindow();
const fileSrc = (p) => T.core.convertFileSrc(p) + '?v=' + Date.now();
const $ = (s, el = document) => el.querySelector(s);
const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);

function toast(msg, ms = 1800) {
  let t = $('#toast');
  if (!t) { t = document.createElement('div'); t.id = 'toast'; document.body.appendChild(t); }
  t.textContent = msg; t.classList.add('show');
  clearTimeout(t._h); t._h = setTimeout(() => t.classList.remove('show'), ms);
}

// Native file drag-out (into Slack, Finder, mail...). Videos get a generated drag icon.
function dragIcon() {
  const c = document.createElement('canvas'); c.width = c.height = 64;
  const g = c.getContext('2d');
  g.fillStyle = '#e0457b'; g.beginPath(); g.roundRect(4, 4, 56, 56, 12); g.fill();
  g.fillStyle = '#fff'; g.beginPath(); g.moveTo(24, 18); g.lineTo(46, 32); g.lineTo(24, 46); g.fill();
  return c.toDataURL('image/png');
}
function startDrag(path, kind, onDropped) {
  const ch = new T.core.Channel();
  ch.onmessage = (e) => { if (e.result === 'Dropped' && onDropped) onDropped(); };
  inv('plugin:drag|start_drag', { item: [path], image: kind === 'image' ? path : dragIcon(), onEvent: ch }).catch((e) => toast(String(e)));
}
// Call on mousedown; starts a native drag once the pointer moves a few px.
function dragOnMove(ev, path, kind, onDropped) {
  const x0 = ev.clientX, y0 = ev.clientY;
  const mv = (e) => {
    if (Math.hypot(e.clientX - x0, e.clientY - y0) > 5) { up(); startDrag(path, kind, onDropped); }
  };
  const up = () => { removeEventListener('mousemove', mv); removeEventListener('mouseup', up); };
  addEventListener('mousemove', mv); addEventListener('mouseup', up);
}

function mediaEl(item, cls = '') {
  return item.kind === 'video'
    ? `<video class="${cls}" src="${fileSrc(item.path)}" muted loop autoplay playsinline></video>`
    : `<img class="${cls}" src="${fileSrc(item.path)}" draggable="false">`;
}
