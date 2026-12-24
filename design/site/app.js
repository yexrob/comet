const $ = (s, r = document) => r.querySelector(s), $$ = (s, r = document) => [...r.querySelectorAll(s)];
const phone = $('#phone'), root = document.documentElement;
const el = html => { const t = document.createElement('template'); t.innerHTML = html.trim(); return t.content.firstChild; };
const esc = s => s.replace(/[&<>]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;' }[c]));
const mark = s => esc(s).replace(/‹(\w+):([^›]*)›/g, '<span class="$1">$2</span>').replace(/https?:\/\/[^\s<]+/g, '<a data-link="$&">$&</a>');
const lerp = (a, b, t) => a + (b - a) * t, clamp = (v, a = 0, b = 1) => Math.min(b, Math.max(a, v));
const W = () => phone.clientWidth, H = () => phone.clientHeight;
const calm = matchMedia('(prefers-reduced-motion:reduce)');
const css = n => parseFloat(getComputedStyle(phone).getPropertyValue(n)) || 0;

/* ---------- 弹簧 ---------- */
// response：大约多少秒走完；damping 1 不回弹
const springs = new Map();
function spring(key, { from, to, v = 0, response = .42, damping = .86, step, done }) {
  springs.get(key)?.stop();
  if (calm.matches) { step(to); done?.(); return; }
  const w = 2 * Math.PI / response, c = 2 * damping * w, eps = Math.max(Math.abs(to - from), .01) * .0012;
  let x = from, last = performance.now(), live = true;
  const s = { get x() { return x; }, get v() { return v; }, to, stop() { live = false; springs.delete(key); } };
  springs.set(key, s);
  const tick = now => {
    if (!live) return;
    let dt = Math.min(.04, Math.max(0, (now - last) / 1000)); last = now;
    while (dt > 0) { const h = Math.min(dt, .004); v += (w * w * (to - x) - c * v) * h; x += v * h; dt -= h; }
    if (Math.abs(to - x) < eps && Math.abs(v) < eps * 12) { s.stop(); step(to); done?.(); return; }
    step(x); requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
  return s;
}
// CSS 用的同一套弹簧曲线
function easing(damping, turns) {
  const pts = [], w = turns * 2 * Math.PI, wd = w * Math.sqrt(1 - damping * damping);
  for (let i = 0; i <= 32; i++) { const t = i / 32; pts.push((1 - Math.exp(-damping * w * t) * (Math.cos(wd * t) + damping * w / wd * Math.sin(wd * t))).toFixed(4)); }
  pts[32] = 1; return `linear(${pts.join(',')})`;
}
const curves = CSS.supports('transition-timing-function', 'linear(0,1)');
root.style.setProperty('--soft', curves ? easing(.62, 1.5) : 'cubic-bezier(.3,1.4,.5,1)');
root.style.setProperty('--firm', curves ? easing(.9, 1.3) : 'cubic-bezier(.25,.9,.3,1)');

/* ---------- 拖动 ---------- */
// start 决定要不要接；axis 锁定方向；抬手时给出速度（像素每秒）
function pan(node, { axis = 'x', start, move, end, tap, hold }) {
  node.addEventListener('pointerdown', e => {
    if (e.button || e.isPrimary === false) return;
    const x0 = e.clientX, y0 = e.clientY, z = +getComputedStyle(phone).zoom || 1; let on = false, dead = false, trail = [];
    const timer = hold && setTimeout(() => { if (!on && !dead) { dead = true; off(); hold(e); } }, 420);
    const mv = m => {
      const dx = (m.clientX - x0) / z, dy = (m.clientY - y0) / z;
      if (!on) {
        if (Math.hypot(dx, dy) < 7) return;
        clearTimeout(timer);
        const along = axis === 'both' || (axis === 'x' ? Math.abs(dx) > Math.abs(dy) : Math.abs(dy) > Math.abs(dx));
        if (!along || (start && start(e, dx, dy) === false)) { dead = true; off(); return; }
        on = true; try { node.setPointerCapture(e.pointerId); } catch {}
      }
      trail.push([m.timeStamp, dx, dy]); if (trail.length > 6) trail.shift();
      move?.(dx, dy, m);
    };
    const up = m => {
      clearTimeout(timer); off();
      if (on) {
        const a = trail[0], b = trail.at(-1), t = Math.max(8, b[0] - a[0]) / 1000, still = m.timeStamp - b[0] > 90;
        end?.(b[1], b[2], still ? 0 : (b[1] - a[1]) / t, still ? 0 : (b[2] - a[2]) / t);
        node.addEventListener('click', stopClick, { capture: true, once: true }); setTimeout(() => node.removeEventListener('click', stopClick, true), 60);
      } else if (!dead && m.type === 'pointerup') tap?.(m);
    };
    const off = () => { removeEventListener('pointermove', mv); removeEventListener('pointerup', up); removeEventListener('pointercancel', up); };
    addEventListener('pointermove', mv); addEventListener('pointerup', up); addEventListener('pointercancel', up);
  });
}
const stopClick = e => { e.stopPropagation(); e.preventDefault(); };
const box = n => { const a = n.getBoundingClientRect(), p = phone.getBoundingClientRect(), k = p.width / W(); return { x: (a.left - p.left) / k, y: (a.top - p.top) / k, w: a.width / k, h: a.height / k }; };
const buzz = (n = 6) => prefs.haptic && navigator.vibrate?.(n);

/* ---------- 外观 ---------- */
const prefs = { look: 'auto', theme: 'auto', haptic: true, trail: true };
const night = matchMedia('(prefers-color-scheme:dark)');
const isDark = () => prefs.look === 'dark' || (prefs.look === 'auto' && night.matches);
function dress() {
  root.classList.toggle('dark', isDark()); document.body.classList.toggle('dark', isDark());
  const t = prefs.theme === 'dark' || (prefs.theme === 'auto' && isDark());
  $('#term').classList.toggle('tdark', t); $('#over').classList.toggle('tdark', t); bright();
}
function bright() {
  const top = layers.at(-1), dark = top === 'desk' || top === 'over' || (top === 'term' && $('#term').classList.contains('tdark'));
  phone.classList.toggle('lit', dark || isDark());
  $('meta[name=theme-color]').content = top === 'home' ? (isDark() ? '#000000' : '#E8EAEE') : top === 'term' ? getComputedStyle($('#term')).backgroundColor : '#090a0d';
}
night.addEventListener('change', dress);

/* ---------- 首页 ---------- */
const all = () => hosts.flatMap(h => h.sessions.flatMap(s => s.tabs.map(t => ({ h, s, t }))));
const app = (t, many = t.panes?.length > 1) => `<span class="app ${t.agent} ${many ? 'many' : ''}">${glyph(t.agent)}${t.unread || t.state === 'ask' ? '<u></u>' : ''}</span>`;
const busy = '<span class="busy" role="img" aria-label="运行中"><i></i><i></i><i></i></span>';
const chev = `<span class="chev">${svg('right', 2.3)}</span>`;
const ui = { activity: false, query: '', src: '' };
const keyOf = t => { t.key ??= 't' + (keyOf.n = (keyOf.n || 0) + 1); return t.key; };
const hit = ({ h, s, t }) => (!ui.src || s.src === ui.src) && (!ui.query || [h.name, s.name, t.title, t.path, t.agent].join(' ').toLowerCase().includes(ui.query.toLowerCase()));
const row = ({ t }) => `<button class="row" data-tab="${keyOf(t)}">${app(t)}<span class="txt"><span class="t" style="display:block">${esc(t.title)} ${t.agent === 'shell' ? `<span>${esc(t.path)}</span>` : ''}</span></span>${t.state === 'work' ? busy : t.state === 'ask' ? '<span class="tag hot">等你批准</span>' : ''}${chev}</button>`;
const bigrow = ({ s, t }) => `<button class="row big" data-tab="${keyOf(t)}">${app(t)}<span class="txt"><span class="t" style="display:block">${esc(t.title)}</span><span class="s" style="display:block">${s.name}</span>${t.status ? `<span class="run">${esc(t.status)}</span>` : ''}</span><span class="meta">${t.state === 'work' ? busy : t.state === 'ask' ? '<span class="tag hot">等你批准</span>' : ''}<small>${t.time}</small></span>${chev}</button>`;
const shut = new Set();
function drawHome() {
  let html = '';
  if (ui.activity) {
    for (const [name, state] of [['需要你', 'ask'], ['运行中', 'work'], ['已完成', 'done']]) {
      const rows = all().filter(x => x.t.state === state && hit(x)); if (!rows.length) continue;
      html += `<section class="${shut.has(name) ? 'shut' : ''}" data-sec="${name}"><div class="sec"><span>${name}</span><button class="ib fold" aria-label="折叠">${svg('down', 2.2)}</button></div><div class="fold-box"><div><div class="cards">${rows.map(bigrow).join('')}</div></div></div></section>`;
    }
  } else for (const h of hosts) {
    const secs = h.sessions.map(s => [s, s.tabs.map(t => ({ h, s, t })).filter(hit)]).filter(([, r]) => r.length); if (!secs.length) continue;
    html += `<div class="host">${svg(h.icon, 1.6)}<b>${h.name}</b><em>${h.route}</em><button class="ib" data-host="${h.id}" aria-label="${h.name} 的菜单">${svg('dots')}</button></div>`;
    for (const [s, rows] of secs) html += `<section class="${shut.has(h.id + s.name) ? 'shut' : ''}" data-sec="${h.id + s.name}"><div class="sec"><span>${s.name}<i>${s.src}</i></span><button class="ib" data-new="${h.id}/${s.name}" aria-label="在 ${s.name} 新建标签">${svg('plusc', 1.7)}</button><button class="ib fold" aria-label="折叠">${svg('down', 2.2)}</button></div><div class="fold-box"><div><div class="cards">${rows.map(row).join('')}</div></div></div></section>`;
  }
  $('#list').innerHTML = `<div class="page">${html || (ui.query ? `<div class="none"><b>没有匹配“${esc(ui.query)}”的会话</b>试试目录名或电脑名</div>` : '<div class="none"><b>这里还没有会话</b>点会话名右边的加号新建一个</div>')}</div>`;
  for (const r of $$('.run')) if (r.scrollWidth > r.clientWidth + 1) { const s = r.innerHTML; r.classList.add('long'); r.innerHTML = `<span>${s}</span><span aria-hidden="true">${s}</span>`; }
  $('#eye').classList.toggle('quiet', !all().some(x => x.t.unread || x.t.state === 'ask'));
}
const tabOf = key => all().find(x => keyOf(x.t) === key);
$('#list').addEventListener('click', e => {
  const b = e.target.closest('button'); if (!b) return;
  if (b.dataset.tab) return openTab(tabOf(b.dataset.tab));
  if (b.classList.contains('fold')) { const s = b.closest('section'), k = s.dataset.sec; s.classList.toggle('shut') ? shut.add(k) : shut.delete(k); return buzz(); }
  if (b.dataset.new) { const [h, n] = b.dataset.new.split('/'); return newTab(hosts.find(x => x.id === h), n); }
  if (b.dataset.host) { const h = hosts.find(x => x.id === b.dataset.host); hostMenu(b, h); }
});
pan($('#list'), { start: () => false, hold: e => {
  const r = e.target.closest('.row'); if (!r) return; buzz(12); r.classList.add('held');
  const x = tabOf(r.dataset.tab); addEventListener('click', stopClick, { capture: true, once: true }); setTimeout(() => removeEventListener('click', stopClick, true), 700);
  menu(r, [{ icon: 'grid', label: '在标签总览中显示', go: () => { coldOver(x); } }, { icon: 'splith', label: '新建分屏', go: () => { openTab(x); setTimeout(addPane, 520); } }, '-', { icon: 'trash', label: '关闭标签', red: true, go: () => closeTab(x) }], { at: e, done: () => r.classList.remove('held') }); slideOn(e);
} });
function hostMenu(b, h) {
  menu(b, [{ icon: 'newsession', label: '新建会话', go: () => newTab(h) }, { icon: 'desktop', label: '远程桌面', go: () => openDesk(h) }, '-', { icon: 'pencil', label: '编辑电脑', go: () => openCard('form', h) }, { icon: 'reload', label: '重新连接', go: () => notice(`${h.name} 已重新连接`) }]);
}
function newTab(h, name) {
  let s = h.sessions.find(x => x.name === name); if (!s) { let n = 1; while (h.sessions.some(x => x.name === 'session-' + n)) n++; h.sessions.push(s = { name: 'session-' + n, src: h.sessions[0].src, tabs: [] }); }
  const t = { title: 'fish', path: '~/' + (name ? 'code/' + s.name : ''), agent: 'shell', state: '', time: '刚刚', panes: [pane('shell', T.shell, s.name)] };
  s.tabs.push(t); drawHome(); openTab({ h, s, t });
}
function closeTab(x) {
  const i = x.s.tabs.indexOf(x.t); if (i < 0) return;
  const gone = () => { x.s.tabs.splice(i, 1); drawHome(); };
  const r = $(`[data-tab="${keyOf(x.t)}"]`);
  if (r && layers.at(-1) === 'home') { const h = r.offsetHeight; r.style.minHeight = 0; r.animate([{ height: h + 'px', opacity: 1 }, { height: 0, opacity: 0 }], { duration: calm.matches ? 1 : 260, easing: 'cubic-bezier(.3,.8,.3,1)', fill: 'forwards' }).onfinish = gone; } else gone();
  notice(`已关闭“${x.t.title}”`, '撤销', () => { x.s.tabs.splice(i, 0, x.t); drawHome(); });
}
let noticeTimer;
function notice(text, action, go) {
  const n = $('#notice'); clearTimeout(noticeTimer); n.innerHTML = `<span>${esc(text)}</span>${action ? `<button>${action}</button>` : ''}`; n.style.paddingRight = action ? '8px' : '20px';
  if (action) $('button', n).onclick = () => { go(); n.classList.remove('on'); };
  n.classList.add('on'); noticeTimer = setTimeout(() => n.classList.remove('on'), action ? 5000 : 2200);
}

/* 眼睛：旧内容淡出，新内容淡入 */
$('#gear').innerHTML = svg('gear', 1.5); $('#find').innerHTML = svg('search', 2); $('#filter').innerHTML = svg('lines', 2);
$('#eye').innerHTML = `<span class="a">${svg('eye', 1.9)}</span><span class="b" style="opacity:0">${svg('x', 2.1)}</span>`; $('#field span').innerHTML = svg('search', 2);
function setActivity(on) {
  if (ui.activity === on) return; ui.activity = on; buzz(); $('#eye').classList.toggle('on', on); $('#eye').setAttribute('aria-pressed', on); $('#list').classList.add('swap');
  setTimeout(() => { $('#list').scrollTop = 0; drawHome(); requestAnimationFrame(() => $('#list').classList.remove('swap')); }, calm.matches ? 0 : 135);
}
$('#eye').onclick = () => bar.open ? search(false) : setActivity(!ui.activity);

/* 搜索：胶囊骑着键盘上升，同时长成搜索框 */
const bar = { p: 0, open: false };
function drawBar(p) {
  bar.p = p; const w = W(), q = clamp(p), cap = $('#cap').style, eye = $('#eye').style, lift = kb.y ? Math.max(0, kb.y - css('--bot') + 13) * (bar.open || p > 0 ? 1 : 0) : 0;
  const cw = lerp(97, w - 32 - 58, p), right = lerp(28 + 48 + 12, 16 + 48 + 10, p);
  cap.width = cw + 'px'; cap.right = right + 'px'; eye.right = lerp(28, 16, p) + 'px';
  cap.transform = eye.transform = `translateY(${-lift}px)`;
  const out = clamp(1 - q * 2.4), inn = clamp(q * 2 - 1);
  for (const b of [$('#find'), $('#filter')]) { b.style.opacity = out; b.style.filter = q && q < 1 ? `blur(${q * 8}px)` : ''; b.style.pointerEvents = q > .5 ? 'none' : ''; }
  const f = $('#field').style; f.opacity = inn; f.filter = inn < 1 ? `blur(${(1 - inn) * 5}px)` : ''; f.pointerEvents = q > .5 ? 'auto' : 'none';
  $('#eye .a').style.opacity = out; $('#eye .b').style.opacity = inn; $('#eye .a').style.filter = q ? `blur(${q * 6}px)` : '';
  $('#eye').classList.toggle('x', q > .3); $('#eye').classList.toggle('on', ui.activity && q < .3);
  $('#gear').style.opacity = 1 - q; $('#gear').style.transform = `scale(${1 - q * .25})`; $('#gear').style.pointerEvents = q > .5 ? 'none' : '';
  $('#home .edge').style.transform = `translateY(${-lift}px)`;
}
function search(on, keep) {
  bar.open = on; $('#eye').setAttribute('aria-label', on ? '关闭搜索' : '动态');
  if (on) { focusInput($('#field input'), '搜索'); } else { ui.query = ''; $('#field input').value = ''; keep || drawHome(); hideKb(); }
  spring('bar', { from: bar.p, to: on ? 1 : 0, response: .44, damping: .84, step: drawBar });
}
$('#find').onclick = () => search(true);
$('#field').onclick = () => { if (bar.open && !kb.on) focusInput($('#field input'), '搜索'); };
$('#field input').oninput = e => { ui.query = e.target.value; drawHome(); };
$('#filter').onclick = e => menu($('#cap'), [{ icon: 'plusc', label: '添加电脑', go: () => openCard('start') }, '-', { head: '只看' }, ...['', 'Rex', 'tmux', 'herdr'].map(s => ({ label: s || '全部', check: ui.src === s, go: () => { ui.src = s; $('#filter').classList.toggle('tint', !!s); drawHome(); } }))], { up: true });
$('#gear').onclick = () => openSettings();

/* ---------- 菜单：从按钮长出来的水滴 ---------- */
let shown;
function menu(anchor, items, { up, at, done, left } = {}) {
  closeMenu(true);
  const m = $('#menu'), a = at ? null : box(anchor);
  m.innerHTML = '<div class="in">' + items.map((i, n) => i === '-' ? '<hr>' : i.head ? `<h6>${i.head}</h6>` : `<button role="menuitem" class="mi ${i.red ? 'red' : ''}" data-n="${n}">${i.app ? app(i.app, false) : i.icon ? svg(i.icon, 1.8) : `<i style="width:20px;display:grid">${i.check ? svg('check', 2.4) : ''}</i>`}<span>${esc(i.label)}</span>${i.icon && i.check ? svg('check', 2.4) : ''}</button>`).join('') + '</div>';
  m.hidden = false; const inn = $('.in', m), w = left ? 268 : 250; inn.style.width = w + 'px'; const h = inn.offsetHeight, P = box(phone);
  let from = a;
  if (at) { const z = phone.getBoundingClientRect(), k = z.width / W(); from = { x: (at.clientX - z.left) / k - 24, y: (at.clientY - z.top) / k - 24, w: 48, h: 48 }; }
  const to = { w, h, x: clamp(left ? from.x - 6 : from.x + from.w - w + (from.w < 60 ? 8 : 0), 12, W() - w - 12) };
  const under = from.y + h > H() - css('--bot') - 12;
  to.y = up || under ? Math.max(css('--top'), from.y + from.h - h) : from.y - (at ? -30 : 2); if (to.y + h > H() - 12) to.y = H() - h - 12;
  const host = at ? null : anchor; if (host) { host.style.transition = 'opacity .09s'; host.style.opacity = 0; }
  const draw = p => {
    const q = clamp(p), o = Math.min(p, 1.06);
    // 先鼓成一颗横向的水滴，再摊开
    const pw = Math.min(1.05, p * 1.12), ph = Math.min(1.05, p), ww = lerp(from.w, to.w, pw), hh = lerp(Math.min(from.h, to.h), to.h, ph) + Math.sin(q * Math.PI) * 8;
    const fx = from.x + from.w / 2, tx = to.x + to.w / 2, fy = from.y + from.h / 2, ty = to.y + to.h / 2;
    m.style.width = ww + 'px'; m.style.height = hh + 'px'; m.style.transform = `translate(${lerp(fx, tx, o) - ww / 2}px,${lerp(fy, ty, o) - hh / 2}px)`;
    m.style.borderRadius = Math.min(hh / 2, lerp(30, 30, q) + (1 - q) * 40) + 'px'; m.style.opacity = clamp(p * 8);
    inn.style.transform = `translate(${(ww - w) / 2}px,${(hh - h) / 2}px) scale(${lerp(.72, 1, q)})`; inn.style.opacity = clamp((q - .25) * 1.7); inn.style.filter = q < .98 ? `blur(${(1 - q) * 10}px)` : '';
  };
  draw(0); $('#veil').style.display = 'block';
  shown = { items, draw, p: 0, host, done, go: null };
  const step = p => { shown && (shown.p = p); draw(p); };
  spring('menu', { from: 0, to: 1, response: .36, damping: .74, step });
}
function closeMenu(now, go) {
  if (!shown) return; const s = shown; shown = null; $('#veil').style.display = 'none'; s.done?.();
  const end = () => { if (!shown) $('#menu').hidden = true; };
  if (s.host) { s.host.style.transition = 'opacity .16s .1s'; s.host.style.opacity = ''; const h = s.host; setTimeout(() => h.style.transition = '', 300); }
  if (now) { springs.get('menu')?.stop(); end(); } else spring('menu', { from: s.p, to: 0, response: .27, damping: 1, step: s.draw, done: end });
  if (go) setTimeout(go, calm.matches ? 0 : 60);
}
$('#veil').addEventListener('pointerdown', () => closeMenu());
$('#menu').addEventListener('click', e => { const b = e.target.closest('.mi'); if (b && shown) { buzz(); closeMenu(false, shown.items[b.dataset.n].go); } });
// 按住不放直接滑到某一项，抬手即选
let slide; const hotAt = e => { const b = document.elementFromPoint(e.clientX, e.clientY)?.closest?.('#menu .mi'); if (b !== slide.b) { slide.b?.classList.remove('hot'); b?.classList.add('hot'); if (b) buzz(4); slide.b = b; } };
const slideOn = e => { slide = { b: null, x: e.clientX, y: e.clientY, far: false, live: true }; const mv = m => { if (Math.hypot(m.clientX - slide.x, m.clientY - slide.y) > 8) slide.far = true; if (slide.far) hotAt(m); }, up = m => { removeEventListener('pointermove', mv); removeEventListener('pointerup', up); removeEventListener('pointercancel', up); slide.live = false; const b = slide.b; if (m.type === 'pointerup' && b && shown) { swallow(); buzz(); const go = shown.items[b.dataset.n].go; closeMenu(false, go); } }; addEventListener('pointermove', mv); addEventListener('pointerup', up); addEventListener('pointercancel', up); };
const swallow = () => { addEventListener('click', stopClick, { capture: true, once: true }); setTimeout(() => removeEventListener('click', stopClick, true), 80); };
// 滑选时不让列表跟着滚
phone.addEventListener('touchmove', e => { if (slide?.live && e.cancelable) e.preventDefault(); }, { passive: false });
// 菜单按钮按住 0.22 秒就打开，不必等抬手
phone.addEventListener('pointerdown', e => { const b = e.target.closest('[data-host],#filter,.float .more,.float .m,#title,.sw2'); if (!b || shown || b.closest('#card')) return; const x = e.clientX, y = e.clientY; const t = setTimeout(() => { off(); b.click(); slideOn({ clientX: x, clientY: y }); const eat = () => { swallow(); removeEventListener('pointerup', eat, true); }; addEventListener('pointerup', eat, true); }, 220); const off = () => { clearTimeout(t); removeEventListener('pointerup', off); removeEventListener('pointercancel', off); removeEventListener('pointermove', far); }, far = m => Math.hypot(m.clientX - x, m.clientY - y) > 8 && off(); addEventListener('pointerup', off); addEventListener('pointercancel', off); addEventListener('pointermove', far); });
$('#menu').addEventListener('pointermove', e => e.pointerType === 'mouse' && !slide?.far && $$('.mi').forEach(b => b.classList.toggle('hot', b === e.target.closest('.mi'))));

/* ---------- 页面栈 ---------- */
const layers = ['home']; const nav = { n: 1 };
function drawNav(n) {
  nav.n = n; const top = $('#' + layers.at(-1)), under = $('#' + (nav.under || layers.at(-2) || 'home'));
  top.style.transform = n >= 1 ? '' : `translateX(${(1 - n) * W()}px)`; top.style.borderRadius = n >= 1 ? '' : 'var(--cr,44px)'; top.style.boxShadow = n >= 1 ? '' : '0 0 40px rgba(0,0,0,.22)';
  if (under !== top) { under.style.transform = n >= 1 ? '' : `translateX(${-n * W() * .28}px)`; under.style.setProperty('--shade', n >= 1 ? 0 : clamp(n) * .2); }
}
function push(id) {
  if (layers.at(-1) === id) { if (nav.n < 1) spring('nav', { from: nav.n, to: 1, response: .4, damping: .95, step: drawNav, done: () => drawNav(1) }); return; }
  if (nav.n < 1 && layers.length > 1) { springs.get('nav')?.stop(); drop(); } layers.push(id); nav.under = layers.at(-2); const node = $('#' + id); node.hidden = false; drawNav(0); bright();
  spring('nav', { from: 0, to: 1, response: .4, damping: .95, step: drawNav, done: () => drawNav(1) });
}
function pop(v = 0) {
  if (layers.length < 2) return; const id = layers.at(-1); hideKb();
  spring('nav', { from: nav.n, to: 0, v, response: .36, damping: .98, step: n => drawNav(Math.max(0, n)), done: () => { drop(); drawHome(); bright(); } });
}
function drop() { const id = layers.pop(); const n = $('#' + id); n.hidden = true; n.style.cssText = ''; const u = $('#' + layers.at(-1)); u.style.transform = ''; u.style.setProperty('--shade', 0); nav.n = 1; nav.under = null; if (id === 'term') { term.x.t.unread = false; } }
const swipeBack = { n0: 1, grab() { springs.get('nav')?.stop(); this.n0 = nav.n; }, move(dx) { drawNav(clamp(this.n0 - dx / W())); }, end: (dx, v) => ((1 - nav.n) * W() + v * .18 > W() * .42) ? pop(-v / W()) : spring('nav', { from: nav.n, to: 1, v: -v / W(), response: .36, damping: .95, step: n => drawNav(Math.min(1, n)), done: () => drawNav(1) }) };

/* ---------- 终端 ---------- */
const term = { x: null, pos: 0, set(x) { this.x = x; this.pos = x.t.at || 0; drawTerm(); } };
const panesOf = () => term.x.t.panes;
const prompt = p => p.agent === 'shell' ? `<div class="prompt sh"><span class="c">${p.dir}</span> <span class="g">❯</span> <span class="typed"></span></div>` : `<div class="prompt">❯ <span class="typed"></span></div><span class="o">▸▸ 自动接受修改</span> <span class="d">· ? 查看快捷键</span>`;
const paneHtml = p => `<pre><span class="out">${mark(p.text)}</span>${prompt(p)}</pre>`;
function drawTerm() {
  const { s, t } = term.x, P = t.panes;
  $('#track').innerHTML = P.map((p, i) => `<div class="pane t-scope" style="left:${i * 100}%" data-i="${i}">${paneHtml(p)}<div class="gap"></div><i class="caret"></i></div>${chatPane(p, i)}`).join(''); stamp();
  const name = p => p.agent === 'shell' ? `${P.length > 1 || t.agent === 'shell' ? 'fish' : t.title} <span>${esc(t.path)}</span>` : esc(t.title);
  $('#title .icons').innerHTML = P.map(p => app({ agent: p.agent }, P.length > 1)).join(''); $('#title .reel').innerHTML = P.map(p => `<b>${name(p)}</b>`).join('');
  $('#title small').innerHTML = `${s.name}${svg('down', 2.6)}`;
  $('#pill .panes').style.width = P.length * 34 + 4 + 'px'; $('#pill .panes').innerHTML = '<i class="blob"></i>' + P.map((p, i) => `<button data-i="${i}" aria-label="第 ${i + 1} 个分屏">${glyph(p.agent)}</button>`).join('');
  t.cells ??= tile(P.length); $('#map').innerHTML = t.cells.map(c => `<i style="${cell(c)}"></i>`).join('') + '<i class="me"></i>';
  const ask = t.state === 'ask'; $('#ask').classList.toggle('off', !ask); if (ask) $('#ask').innerHTML = `<h4>Codex 要运行一条命令</h4><code>pnpm db:migrate</code><div><button class="no">拒绝</button><button class="yes">允许一次</button></div>`;
  $$('.pane').forEach(n => { if (ask) $('.gap', n).style.height = `calc(var(--bot) + ${52 + 146}px)`; n.scrollTop = 1e6; });
  $$('#track .pane').forEach((_, i) => typed(i)); drawPos(term.pos); drawLost(); $$('.arts').forEach(n => { const w = $('.th', n).offsetWidth; if (w) n.style.setProperty('--tw', w); }); if (term.x.t.top == null) toEnd(chatNode(0)); else { const n = $('.chatv .cs'); if (n) n.scrollTop = term.x.t.top; }
}
// 小地图：左右、上下轮流对半分
function tile(n) { let c = [[0, 0, 1, 1]]; while (c.length < n) { const l = c.pop(), v = l[3] >= l[2]; c.push(v ? [l[0], l[1], l[2], l[3] / 2] : [l[0], l[1], l[2] / 2, l[3]], v ? [l[0], l[1] + l[3] / 2, l[2], l[3] / 2] : [l[0] + l[2] / 2, l[1], l[2] / 2, l[3]]); } return c; }
const cell = ([x, y, w, h]) => `left:${6 + x * 65}px;top:${6 + y * 39}px;width:${w * 65 - 1.5}px;height:${h * 39 - 1.5}px`;
let mapTimer;
function drawPos(pos, peek) {
  term.pos = pos; const n = panesOf().length, i = Math.round(clamp(pos, 0, n - 1)), a = Math.floor(clamp(pos, 0, n - 1)), b = Math.min(n - 1, a + 1), f = clamp(pos, 0, n - 1) - a;
  $('#track').style.transform = `translateX(${-pos * 100}%)`;
  $$('#title .reel b').forEach((x, k) => { const d = k - clamp(pos, 0, n - 1); x.style.transform = `translateY(${d * 100}%)`; x.style.opacity = clamp(1.2 - Math.abs(d) * 1.4); });
  $$('#title .icons .app').forEach((x, k) => { const d = Math.abs(k - clamp(pos, 0, n - 1)); x.style.opacity = clamp(1.3 - d * 1.6); x.style.transform = `scale(${1 - Math.min(d, 1) * .25})`; });
  const st = Math.sin(f * Math.PI) * .32; $('#pill .blob').style.transform = `translateX(${pos * 34}px) scale(${1 + st},${1 - st * .4})`;
  const A = term.x.t.cells[a], B = term.x.t.cells[b]; if (A && B) $('#map .me').style.cssText = cell(A.map((v, k) => lerp(v, B[k], f)));
  $$('.pane').forEach((p, k) => p.classList.toggle('focus', k === i));
  if (term.at !== i) { term.at = i; term.x.t.at = i; if (peek) { buzz(); if (kb.on?.classList?.contains('ctext')) hideKb(); } }
  drawMode();
  if (peek && n > 1) { const m = $('#map').style; m.transition = 'opacity .16s'; m.opacity = 1; clearTimeout(mapTimer); mapTimer = setTimeout(() => { m.transition = 'opacity .45s'; m.opacity = 0; }, 1200); }
}
const goPane = (i, v = 0) => spring('pager', { from: term.pos, to: i, v, response: .38, damping: .9, step: p => drawPos(p, true) });
let drag;
pan($('#pager'), {
  start: (e, dx) => { const now = springs.get('pager'); now?.stop(); drag = { from: term.pos, back: nav.n < .995 || (dx > 0 && term.pos < .02) }; if (drag.back) swipeBack.grab(); },
  move: dx => { if (drag.back) return swipeBack.move(dx); let p = drag.from - dx / W(); const n = panesOf().length - 1; if (p < 0) p *= .3; if (p > n) p = n + (p - n) * .3; drawPos(p, true); },
  end: (dx, _, v) => { if (drag.back) return swipeBack.end(dx, v); const aim = term.pos - v / W() * .16; goPane(clamp(Math.round(aim), Math.max(0, Math.round(drag.from) - 1), Math.min(panesOf().length - 1, Math.round(drag.from) + 1)), -v / W()); },
  tap: m => { const ln = m.target.closest('.pane [data-link]'); if (ln) return openLink(ln.dataset.link, ln); if (m.target.closest('.chatv')) { if (kb.on && !m.target.closest('.cbar')) { swallow(); hideKb(); } return; } if ($('#lost').classList.contains('on')) return; kb.on ? hideKb() : showKb('term'); },
});
$('#pill').addEventListener('click', e => { const b = e.target.closest('button'); if (!b) return; b.classList.contains('plus') ? addPane() : goPane(+b.dataset.i); });
$('.plus').innerHTML = svg('plus', 2.4); $('#term .back').innerHTML = svg('left', 2.3); $('#term .more').innerHTML = svg('dots');
$('#term .back').onclick = () => pop();
$('#term .more').onclick = e => menu(e.currentTarget.closest('.glass'), [{ icon: 'files', label: '全部产物', go: openArts }, { icon: 'grid', label: '标签总览', go: () => showOver() }, { icon: 'splith', label: '新建分屏', go: addPane }, { icon: 'desktop', label: '远程桌面', go: () => openDesk(term.x.h) }, '-', { icon: 'reload', label: '重新连接', go: lose }, { icon: 'trash', label: panesOf().length > 1 ? '关闭分屏' : '关闭标签', red: true, go: closePane }]);
$('#title').onclick = e => menu($('#title'), [{ head: term.x.s.name }, ...term.x.s.tabs.map(t => ({ app: t, label: t.title, go: () => swapTab(t) })), '-', { icon: 'plusc', label: '新建标签', go: () => { const { h, s } = term.x; const t = { title: 'fish', path: '~/code/' + s.name, agent: 'shell', state: '', time: '刚刚', panes: [pane('shell', T.shell, s.name)] }; s.tabs.push(t); swapTab(t); } }, { icon: 'grid', label: '全部标签', go: () => showOver() }], { left: true });
function swapTab(t) { const tr = $('#track'); tr.animate([{ opacity: 1 }, { opacity: 0 }], 90).onfinish = () => { term.set({ ...term.x, t }); tr.animate([{ opacity: 0 }, { opacity: 1 }], 160); }; }
function openTab(x) { if (bar.open) search(false, true); else hideKb(); push('term'); term.set(x); $('#track').animate([{ opacity: 0 }, { opacity: 0, offset: .45 }, { opacity: 1 }], calm.matches ? 1 : 360); }
function addPane() { const { s, t } = term.x; t.panes.push(pane('shell', T.shell, s.name)); t.cells = tile(t.panes.length); const w = $('#pill .panes').offsetWidth; drawTerm(); const n = $('#pill .panes'), to = n.style.width; n.style.width = w + 'px'; n.offsetWidth; n.style.width = to; goPane(t.panes.length - 1); buzz(); }
function closePane() {
  const { t } = term.x; if (t.panes.length === 1) { const x = term.x; pop(); setTimeout(() => closeTab(x), 420); return; }
  const i = term.at, old = t.panes[i]; const cut = () => { t.panes.splice(i, 1); t.cells = tile(t.panes.length); term.pos = Math.min(i, t.panes.length - 1); drawTerm(); };
  const node = $(`.pane[data-i="${i}"]`); node.animate([{ transform: 'none', opacity: 1 }, { transform: 'scale(.9)', opacity: 0 }], 170).onfinish = cut;
  notice('已关闭分屏', '撤销', () => { t.panes.splice(i, 0, old); t.cells = tile(t.panes.length); drawTerm(); goPane(i); });
}
$('#ask').onclick = e => { const b = e.target.closest('button'); if (!b) return; const { t } = term.x, p = t.panes[0], yes = b.className === 'yes'; buzz(14); $('#ask').classList.add('off'); t.unread = false; talkAsk(t, yes);
  p.text += yes ? '\n\n‹g:●› ‹b:pnpm db:migrate›\n  ‹d:⎿›  正在应用 0042_split_payments…' : '\n\n‹r:●› 已拒绝。告诉我想怎么改。'; t.state = yes ? 'work' : 'done'; t.running = yes; if (yes) t.status = '正在应用 0042_split_payments'; else delete t.status;
  refresh(0); setTimeout(() => $$('.gap').forEach(g => g.style.height = ''), 300);
  if (yes) setTimeout(() => { p.text += '\n  ‹d:⎿›  ‹g:✓ 迁移完成› ‹d:1,204 行，0.42s›\n\n● 两张表已经分开，订单页读取正常。'; refresh(0, t); turnEnd(t, p, 0); drawHome(); }, 1700); };
function refresh(i, t) { if (t && term.x.t !== t) return; const n = $(`.pane[data-i="${i}"]`); if (!n) return; $('.out', n).innerHTML = mark(panesOf()[i].text); n.scrollTop = 1e6; place(i); }
function lose() { const h = term.x.h; hideKb(); clearTimeout(h.timer); h.link = 'wait'; drawLost(); h.timer = setTimeout(() => { h.link = ''; drawLost(); }, 2600); }
function drawLost() { const h = term.x.h, l = $('#lost'); if (h.link) $('.glass', l).innerHTML = h.link === 'wait' ? `<b>正在重新连接 ${esc(h.name)}…</b><button>取消</button>` : `<span>已断开 ${esc(h.name)}</span><button>重试</button>`; l.classList.toggle('on', !!h.link); $('#ask').classList.toggle('mute', !!h.link); const b = $('button', l); if (b) b.onclick = () => { if (h.link === 'wait') { clearTimeout(h.timer); h.link = 'off'; drawLost(); } else lose(); }; }

/* 光标 */
const cur = () => panesOf()[term.at];
function typed(i = term.at) { const p = panesOf()[i], n = $(`.pane[data-i="${i}"] .typed`); if (!n) return; n.innerHTML = `<span>${esc(p.input.slice(0, p.at))}</span><i style="display:inline-block;width:0;height:1em"></i><span>${esc(p.input.slice(p.at))}</span>`; place(i); }
function place(i = term.at) { const n = $(`.pane[data-i="${i}"]`); if (!n) return; const m = $('.typed i', n), c = $('.caret', n); let x = 0, y = 0, k = m; while (k && k !== n) { x += k.offsetLeft; y += k.offsetTop; k = k.offsetParent; } c.style.transform = `translate(${x}px,${y - 2}px)`; }
function put(text) { const p = cur(); if (mods.shift) { mods.shift = false; drawKeys(); text = text.toUpperCase(); } if (mods.alt) { mods.alt = false; drawKeys(); notice('已发送 ⌥' + text.toUpperCase()); return; } if (mods.ctrl) { mods.ctrl = false; drawKeys(); if (text === 'c') { p.text += `\n${p.agent === 'shell' ? '‹g:❯› ' : '> '}${p.input}‹d:^C›`; p.input = ''; p.at = 0; refresh(term.at); typed(); } return; } p.input = p.input.slice(0, p.at) + text + p.input.slice(p.at); p.at += text.length; typed(); down(); }
const down = () => { const n = $('.pane.focus'); if (n) n.scrollTop = 1e6; };
const shellSays = c => ({ ls: '‹c:db›  ‹c:public›  ‹c:src›  package.json  pnpm-lock.yaml  README.md', 'git status': '位于分支 ‹p:main›\n  ‹g:修改：src/checkout/CheckoutSheet.tsx›\n  ‹g:新文件：src/checkout/ApplePayButton.tsx›', pwd: '/Users/dev/code/storefront', 'pnpm test': '‹g:✓ 148 passed› ‹d:(6.02s)›', help: '这是原型。可以试 ls、git status、pwd、pnpm test' }[c]);
function submit(text) {
  const p = cur(), i = term.at, t = term.x.t, c = (text ?? p.input).trim(); if (text === undefined) { p.input = ''; p.at = 0; } if (c) p.history.push(c); p.hi = p.history.length;
  if (p.agent === 'shell') p.text += `\n‹c:${p.dir}› ‹g:❯› ${c}` + (c ? '\n' + (shellSays(c) ?? `fish: 找不到命令：${c.split(' ')[0]}`) : '');
  else if (c) {
    if (t.state === 'ask') { $('#ask').classList.add('off'); talkAsk(t, false, true); p.text += '\n\n‹r:●› 已拒绝'; }
    talkSay(t, c, !!t.running); if (t.running) (t.queue ??= []).push(c); else turn(t, p, i, c);
  }
  refresh(i); typed(i); requestAnimationFrame(down);
}

// 一轮回答；排队的消息等这一轮结束再发
function turn(t, p, i, c) {
  p.text = p.text.replace(/\n\n‹o:✳[^\n]*$/, '') + `\n\n‹d:> ${c}›\n\n‹o:✳ 思考中…›`; t.running = true; t.state = 'work'; t.status = c; t.unread = false;
  setTimeout(() => { p.text = p.text.replace(/‹o:✳ 思考中…›$/, '● '); let n = 0; const say = '收到。我先看一下相关代码，改完会跑一遍测试再告诉你结果。';
    const go = setInterval(() => { p.text += say.slice(n, n += 2); refresh(i, t); talkReply(t, say.slice(0, n)); if (n >= say.length) { clearInterval(go); turnEnd(t, p, i); } }, 45); }, 900);
}
function turnEnd(t, p, i) { talkDone(t); t.running = false; const next = t.queue?.shift(); if (next) { talkStart(t); turn(t, p, i, next); refresh(i, t); } else { t.state = 'done'; delete t.status; if (layers.at(-1) === 'home') drawHome(); } }

/* ---------- 键盘与按键条 ---------- */
const kb = { y: 0, on: null, shift: false }, mods = {};
const kbH = () => $('#kb').offsetHeight;
$('#kb').innerHTML = `<div class="r">${[...'qwertyuiop'].map(k => `<button data-k="${k}">${k}</button>`).join('')}</div><div class="r">${[...'asdfghjkl'].map(k => `<button data-k="${k}">${k}</button>`).join('')}</div><div class="r"><button class="w" data-k="shift">${svg('shift')}</button>${[...'zxcvbnm'].map(k => `<button data-k="${k}">${k}</button>`).join('')}<button class="w" data-k="back">${svg('del')}</button></div><div class="r"><button class="w" data-k="num">123</button><button class="w" data-k="." style="background:var(--key)">.</button><button class="sp" data-k=" ">空格</button><button class="w go" data-k="enter">换行</button></div><div class="gb">${svg('globe', 1.6)}</div>`;
const shifted = s => { kb.shift = s; $$('#kb [data-k]').forEach(b => { if (b.dataset.k.length === 1 && /[a-z]/.test(b.dataset.k)) b.textContent = s ? b.dataset.k.toUpperCase() : b.dataset.k; }); $('#kb [data-k=shift]').classList.toggle('up', s); };
function drawKb(y) {
  kb.y = y; phone.style.setProperty('--kb', Math.max(0, y) + 'px'); const full = kbH(), f = clamp(y / full), isTerm = kb.for === 'term' || kb.for === 'mail';
  if (!isTerm) phone.style.setProperty('--under', '0px'); else {
    $('#pill').style.opacity = clamp(1 - f * 2.5); $('#pill').style.transform = `translateY(${-y}px) scale(${1 - f * .3})`; $('#pill').style.pointerEvents = f > .3 ? 'none' : '';
    phone.style.setProperty('--kq', f * 110 + y); phone.style.setProperty('--under', y * 1 + 'px'); drawAsk(); down();
  }
  if (bar.p > 0 || bar.open) drawBar(bar.p);
  if (kb.for?.id === 'dtext') drawRow();
  if (kb.for?.classList?.contains('ctext')) { $('#pill').style.opacity = clamp(1 - f * 2.5); $('#pill').style.pointerEvents = f > .3 ? 'none' : ''; toEnd(chatNode()); }
}
// 键盘或写消息面板升起时，批准卡片停在按键条上面 10
function drawAsk() { const f = clamp(kb.y / kbH()), rest = css('--bot') + 38; $('#ask').style.transform = f ? `translateY(${-lerp(0, kb.y + 60 + Math.max(0, mail.y ? mail.y + 7 : 0) - rest, f)}px)` : ''; $('#ask').classList.toggle('slim', mail.y > 40 || (kb.y > 60 && H() < 720)); }
function showKb(what, label = '换行') {
  kb.on = kb.for = what; const go = $('#kb .go'); go.textContent = label; go.classList.toggle('act', label !== '换行'); $('#term').classList.toggle('typing', what === 'term'); if (what.id === 'dtext') rowTo();
  spring('kb', { from: kb.y, to: kbH(), response: .4, damping: .95, step: drawKb });
}
function hideKb() { if (!kb.on) return; const was = kb.on; kb.on = null; if (was.id === 'dtext') rowTo(); $('#term').classList.remove('typing'); if (document.activeElement !== document.body) document.activeElement.blur(); if (mail.y) mailTo(0); spring('kb', { from: kb.y, to: 0, response: .36, damping: 1, step: drawKb }); }
function focusInput(input, label) { input.focus({ preventScroll: true }); showKb(input, label); }
const nums = '1234567890-/:;()$&@.,?!'; let numOn = false;
function digits(on) { numOn = on; const keys = $$('#kb [data-k]').filter(b => b.dataset.l || /^[a-z]$/.test(b.dataset.k)); keys.forEach((b, i) => { b.dataset.l ??= b.dataset.k; b.dataset.k = on ? nums[i] ?? '#' : b.dataset.l; b.textContent = b.dataset.k; }); $('#kb [data-k=num]').textContent = on ? 'ABC' : '123'; }
function typeKey(k) {
  if (k === 'shift') return shifted(!kb.shift); if (k === 'num') return digits(!numOn); const c = k.length === 1 && kb.shift ? k.toUpperCase() : k; if (kb.shift && k.length === 1) shifted(false);
  if (kb.on === 'term') { const p = cur(); if (k === 'enter') submit(); else if (k === 'back') { if (p.at) { p.input = p.input.slice(0, p.at - 1) + p.input.slice(p.at); p.at--; typed(); } } else put(c); return; }
  if (kb.on?.id === 'dtext' && deskKey(k)) return;
  const f = kb.on === 'mail' ? $('#mail textarea') : kb.on; if (!f?.setRangeText) return;
  if (k === 'enter' && f.__go) return f.__go();
  if (k === 'enter' && f.matches('.ctext')) return chatSend(f.closest('.chatv'));
  if (k === 'enter' && f.closest('.anote')) return $('.anote .csend').click();
  if (k === 'enter') { if (f.id === 'dtext') return; return kb.on === 'mail' ? f.setRangeText('\n', f.selectionStart, f.selectionEnd, 'end') : hideKb(); }
  if (k === 'back') { if (f.selectionStart === f.selectionEnd && f.selectionStart) f.setRangeText('', f.selectionStart - 1, f.selectionEnd, 'end'); else f.setRangeText('', f.selectionStart, f.selectionEnd, 'end'); } else f.setRangeText(c, f.selectionStart, f.selectionEnd, 'end');
  f.dispatchEvent(new Event('input', { bubbles: true }));
}
let rep; const stopRep = () => { clearTimeout(rep); clearInterval(rep); }; addEventListener('pointerup', stopRep); addEventListener('pointercancel', stopRep);
$('#kb').addEventListener('pointerdown', e => { e.preventDefault(); const b = e.target.closest('button'); if (!b) return; buzz(4); typeKey(b.dataset.k); if (b.dataset.k === 'back') rep = setTimeout(() => rep = setInterval(() => typeKey('back'), 55), 380); });
addEventListener('keydown', e => {
  if (e.metaKey || e.target.matches?.('input,textarea')) { if (e.key === 'Escape') hideKb(); if (e.key === 'Enter' && e.target.matches('textarea') && e.metaKey) sendMail(); return; }
  if (e.key === 'Escape') { if (shown) return closeMenu(); if (!$('#card').hidden) return closeCard(); if (!$('#sheet').hidden) return closeSheet(); if (bar.open) return search(false); }
  if (layers.at(-1) === 'term' && kb.on === 'term') { if (e.key.length === 1) { e.preventDefault(); if (e.ctrlKey) mods.ctrl = true; put(e.key); } else if (e.key === 'Enter') { e.preventDefault(); submit(); } else if (e.key === 'Backspace') typeKey('back'); else if (e.key.startsWith('Arrow')) { e.preventDefault(); arrow(e.key.slice(5).toLowerCase()); } }
});
function drawKeys() {
  const k = (id, label) => `<button data-c="${id}" class="${mods[id] ? 'lock' : ''}">${label}</button>`;
  $('#keys .slide').innerHTML = k('esc', 'esc') + k('ctrl', '⌃') + k('alt', '⌥') + k('shift', '⇧') + k('tab', svg('tab')) + ['|', '~', '/', '-', '_', '$', '&', '*'].map(c => k(c, c)).join('');
}
$('#keys').innerHTML = `<div id="mail" class="glass"><div class="in"><div class="grab"></div><textarea inputmode="none" placeholder="发消息…" aria-label="写消息"></textarea><button class="b clip" aria-label="附件">${svg('plus', 2.2)}</button><button class="b send" aria-label="发送" disabled>${svg('up', 2.3)}</button></div></div><div class="line"><div class="glass kgrp"><button data-c="cmd" aria-label="命令">${svg('cmd', 1.7)}</button><button data-c="mail" aria-label="写消息">${svg('compose', 1.7)}</button></div><div class="glass kgrp mid"><div class="slide"></div></div><div class="glass kgrp"><button id="stick" aria-label="方向摇杆"><svg viewBox="0 0 24 24" fill="currentColor"><circle cx="12" cy="12" r="3.4"/><path d="m12 2.5 2.8 3.5H9.2zM12 21.5 9.2 18h5.6zM2.5 12 6 9.2v5.6zM21.5 12 18 14.8V9.2z"/></svg></button><button data-c="kb" aria-label="收起键盘">${svg('keyboard', 1.6)}</button></div></div>`; drawKeys();
$('#keys').addEventListener('pointerdown', e => { if (!e.target.closest('textarea')) e.preventDefault(); });
$('#keys').addEventListener('click', e => {
  const c = e.target.closest('[data-c]')?.dataset.c; if (!c) return; buzz(4);
  if (c === 'kb') hideKb(); else if (c === 'mail') mailTo(mail.y > 60 ? 0 : 112);
  else if (c === 'cmd') menu(e.target.closest('.kgrp'), [{ icon: 'grid', label: '标签总览', go: () => showOver() }, { icon: 'splith', label: '新建分屏', go: addPane }, { icon: 'reload', label: '清屏', go: () => { cur().text = ''; refresh(term.at); typed(); } }], { up: true, left: true });
  else if (['ctrl', 'alt', 'shift'].includes(c)) { mods[c] = !mods[c]; drawKeys(); } else if (c === 'esc') { const p = cur(); p.input = ''; p.at = 0; typed(); } else if (c === 'tab') put('  '); else put(c);
});
/* 写消息：按键条往上拖就出来，跟着手指长 */
const mail = { y: 0 };
const drawMail = y => { mail.y = y; phone.style.setProperty('--mail', Math.max(0, y)); drawAsk(); };
function mailTo(y, v = 0) { spring('mail', { from: mail.y, to: y, v, response: .38, damping: .82, step: drawMail }); if (y) { kb.on = 'mail'; $('#mail textarea').focus({ preventScroll: true }); $('#term').classList.remove('typing'); } else if (kb.on === 'mail') { $('#mail textarea').blur(); kb.on = 'term'; $('#term').classList.add('typing'); } }
let m0; pan($('#keys'), { axis: 'y', start: e => { if (e.target.closest('#stick')) return false; springs.get('mail')?.stop(); m0 = mail.y; }, move: (_, dy) => { const y = m0 - dy; drawMail(y > 112 ? 112 + (y - 112) * .25 : y); }, end: (_, dy, __, v) => mailTo(m0 - dy - v * .15 > 56 ? 112 : 0, -v) });
$('#mail textarea').oninput = e => $('#mail .send').disabled = !e.target.value.trim();
const sendMail = () => { const a = $('#mail textarea'); if (!a.value.trim()) return; buzz(12); submit(a.value); a.value = ''; $('#mail .send').disabled = true; mailTo(0); };
$('#mail .send').onclick = sendMail; $('#mail .clip').onclick = e => menu(e.currentTarget, [{ icon: 'grid', label: '照片', go: () => notice('原型里不打开相册') }, { icon: 'compose', label: '文件', go: () => notice('原型里不打开文件') }], { up: true, left: true });
/* 摇杆：一划发一次，按住连发，越远越快 */
function arrow(d) { const p = cur(); buzz(4); if (d === 'left') p.at = Math.max(0, p.at - 1); if (d === 'right') p.at = Math.min(p.input.length, p.at + 1); if (d === 'up' || d === 'down') { p.hi = clamp((p.hi ?? p.history.length) + (d === 'up' ? -1 : 1), 0, p.history.length); p.input = p.history[p.hi] ?? ''; p.at = p.input.length; } typed(); }
function joystick(s, arrow) { const ic = $('svg', s); let dir, timer, far = 0; const beat = () => { arrow(dir); timer = setTimeout(beat, lerp(190, 45, far)); }; const off = () => { clearTimeout(timer); dir = null; s.classList.remove('on'); ic.style.transform = ''; };
  s.addEventListener('pointerdown', e => { e.preventDefault(); e.stopPropagation(); s.setPointerCapture(e.pointerId); s.classList.add('on'); const x0 = e.clientX, y0 = e.clientY; s.onpointermove = m => { const x = m.clientX - x0, y = m.clientY - y0, r = Math.hypot(x, y), k = Math.min(1, 13 / Math.max(r, 1)); ic.style.transform = `translate(${x * k}px,${y * k}px)`; far = clamp((r - 20) / 60); const d = r < 9 ? null : Math.abs(x) > Math.abs(y) ? (x > 0 ? 'right' : 'left') : y > 0 ? 'down' : 'up'; if (d !== dir) { clearTimeout(timer); dir = d; if (d) { arrow(d); timer = setTimeout(beat, 300); } } }; });
  s.addEventListener('pointerup', () => { s.onpointermove = null; off(); }); s.addEventListener('pointercancel', () => { s.onpointermove = null; off(); }); }
joystick($('#stick'), arrow);

/* ---------- 标签总览 ---------- */
function drawOver() {
  const { h, s, t } = term.x;
  const shot = (x, ses) => `<button class="shot ${x === t ? 'on' : ''}" data-tab="${keyOf(x)}"><div class="pic t-scope"><pre>${paneHtml(x.panes[x.at || 0]).slice(5, -6)}</pre></div><div class="cap2">${app(x, false)}<span>${esc(x.title)}</span></div></button>`;
  $('#over').innerHTML = `<div class="pages">${h.sessions.map(q => `<div class="sp scroll" style="position:relative"><div class="gridd">${q.tabs.map(x => shot(x, q)).join('')}<button class="shot new" data-new="${q.name}" aria-label="新建标签"><div class="pic">${svg('plus', 1.6)}</div><div class="cap2"><span>新建标签</span></div></button></div></div>`).join('')}</div>
  <header class="float"><button class="glass round x" aria-label="关闭总览">${svg('x', 2.1)}</button><div class="mid"><b></b><div class="dots">${h.sessions.length > 1 ? h.sessions.map(() => '<i></i>').join('') : ''}</div></div><button class="glass round m" aria-label="更多">${svg('dots')}</button></header><button class="glass sw2">${svg(h.icon, 1.6)}${h.name}${svg('updown', 2.2)}</button>`;
  const pages = $('.pages', $('#over')), sync = () => { const i = Math.round(pages.scrollLeft / W()); $('#over .mid b').textContent = h.sessions[i]?.name; $$('#over .dots i').forEach((d, k) => d.classList.toggle('on', k === i)); };
  pages.onscroll = sync; pages.scrollLeft = h.sessions.indexOf(s) * W(); sync();
  $('#over .x').onclick = () => zoomIn(); $('#over .m').onclick = e => menu(e.currentTarget, [{ icon: 'newsession', label: '新建会话', go: () => { let n = 1; while (h.sessions.some(x => x.name === 'session-' + n)) n++; const s2 = { name: 'session-' + n, src: s.src, tabs: [{ title: 'fish', path: '~', agent: 'shell', state: '', time: '刚刚', panes: [pane('shell', T.shell, '~')] }] }; h.sessions.push(s2); term.x = { h, s: s2, t: s2.tabs[0] }; term.set(term.x); drawOver(); } }, { icon: 'desktop', label: '远程桌面', go: () => openDesk(h) }]);
  $('#over .sw2').onclick = e => menu(e.currentTarget, hosts.map(x => ({ icon: x.icon, label: x.name, go: () => { const s2 = x.sessions.find(q => q.tabs.length); if (!s2) return; term.set({ h: x, s: s2, t: s2.tabs[0] }); $('#over .pages').animate([{ opacity: 0 }, { opacity: 1 }], 200); drawOver(); } })), { up: true });
  $$('#over .shot').forEach(b => b.onclick = () => { const q = h.sessions[Math.round(pages.scrollLeft / W())]; if (b.dataset.new) { const x = { title: 'fish', path: '~/code/' + q.name, agent: 'shell', state: '', time: '刚刚', panes: [pane('shell', T.shell, q.name)] }; q.tabs.push(x); term.set({ h, s: q, t: x }); drawOver(); return requestAnimationFrame(() => zoomIn()); } term.set(tabOf(b.dataset.tab)); $$('#over .shot').forEach(y => y.classList.toggle('on', y === b)); zoomIn(); });
}
// 终端缩成缩略图，缩略图长成终端，中途可以反向
function zoom(q) {
  zoom.q = q; const T0 = $('#term'), pic = $('#over .shot.on .pic'); if (!pic) return; const r = zoom.r, k = clamp(q, -.02, 1.02), s = lerp(1, r.w / W(), k), hh = lerp(H(), r.h / (r.w / W()), k);
  T0.style.transformOrigin = '0 0'; const cut = (H() - hh); T0.style.transform = `translate(${lerp(0, r.x, k)}px,${lerp(0, r.y, k) - lerp(0, cut, k) * s}px) scale(${s})`; T0.style.clipPath = `inset(${lerp(0, cut, k)}px 0 ${lerp(0, 0, k)}px 0 round ${lerp(44, 28 / (r.w / W()), k)}px)`;
  for (const n of ['.float', '#pill', '.edge']) $(n, T0).style.opacity = clamp(1 - q * 3); $('#ask').style.opacity = q > .02 && !$('#ask').classList.contains('off') ? clamp(1 - q * 3) : '';
  const o = $('#over'); $('.pages', o).style.transform = `scale(${lerp(.93, 1, clamp(q))})`; $('.pages', o).style.opacity = clamp(q * 1.6); pic.style.visibility = q > .995 ? '' : 'hidden';
}
const measure = () => { const g = $('#over .pages'), t = g.style.transform; g.style.transform = ''; zoom.r = box($('#over .shot.on .pic')); g.style.transform = t; };
const isOver = () => !$('#over').hidden;
function coldOver(x) { term.x = x; term.pos = x.t.at || 0; layers.push('term'); $('#term').hidden = false; $('#term').style.visibility = 'hidden'; $('#term').style.pointerEvents = 'none'; term.set(x); const o = $('#over'); o.hidden = false; o.style.zIndex = 7; drawOver(); layers.push('over'); bright(); zoom.r = null; zoom.q = 1; spring('zoom', { from: 0, to: 1, response: .42, damping: .86, step: p => { o.style.opacity = clamp(p * 1.5); o.style.transform = `scale(${lerp(.9, 1, p)})`; o.style.borderRadius = p >= 1 ? '' : '44px'; }, done: () => { o.style.cssText = ''; } }); }
function showOver(cold) {
  hideKb(); if (cold) { layers.push('term'); $('#term').hidden = false; } $('#over').hidden = false; if (cold) term.set(term.x); drawOver(); $$('.pane').forEach(p => p.scrollTop = 1e6); measure(); layers.push('over'); bright();
  $('#term').style.pointerEvents = 'none'; zoom(0); spring('zoom', { from: 0, to: 1, response: .46, damping: .88, step: zoom, done: () => { zoom(1); $('#term').style.visibility = 'hidden'; } });
}
function zoomIn() { const T0 = $('#term'); $('#over .shot.on').scrollIntoView({ block: 'nearest' }); measure(); T0.style.visibility = ''; $$('.pane').forEach(p => p.scrollTop = 1e6); zoom(zoom.q); spring('zoom', { from: Math.min(1, zoom.q), to: 0, response: .42, damping: .92, step: zoom, done: () => { T0.style.cssText = ''; $('#over').hidden = true; for (const n of ['.float', '#pill', '.edge']) $(n, T0).style.opacity = ''; $('#ask').style.opacity = ''; layers.splice(layers.indexOf('over'), 1); drawNav(1); bright(); } }); }

/* ---------- 远程桌面 ---------- */
const desk = { mw: 1440, mh: 900, tall: false, s: 1, x: 0, y: 0, px: 700, py: 380, mode: 0 };
function openDesk(h) {
  hideKb(); const d = $('#desk');
  d.innerHTML = `<div id="amb"></div><div id="mac"><div class="mb"><b>Editor</b><span>文件</span><span>编辑</span><span>显示</span><span>12月22日 周二 9:41</span></div>
  <div class="win ed"><div class="tb"><u></u><u></u><u></u>CheckoutSheet.tsx</div><pre>${mark(`‹d:38›  ‹p:export function› ‹c:CheckoutSheet›({ total, onDone }) {
‹d:39›    ‹p:const› canPay = ‹c:usePaymentRequest›(total)
‹d:40›    ‹p:const› { confirm } = ‹c:usePaymentIntent›()
‹d:41›
‹d:42›    ‹p:return› (
‹d:43›      <‹g:Sheet› open={open}>
‹d:44›        {canPay && (
‹d:45›          <‹g:ApplePayButton› onPay={confirm} />
‹d:46›        )}
‹d:47›        <‹g:CardForm› onSubmit={confirm} />
‹d:48›      </‹g:Sheet›>
‹d:49›    )
‹d:50›  }`)}</pre></div>
  <div class="win web"><div class="tb"><u></u><u></u><u></u>localhost:5173</div><div class="pay"><h3>确认订单</h3><p><span>帆布托特包</span><span>¥168</span></p><p><span>运费</span><span>¥0</span></p><p><b>合计</b><b>¥168</b></p><div class="ap"> Pay 付款</div><div class="cd">银行卡号</div></div></div>
  <div class="dock">${['claude', 'shell', 'codex', 'gemini'].map(a => `<i class="app ${a}">${glyph(a)}</i>`).join('')}</div><div id="ptr">${svg('cursor', 1.2)}</div></div>
  <header class="float"><button class="glass round back" aria-label="返回">${svg('left', 2.3)}</button><div class="mid"><b>${h.name}</b><small>${h.route}</small></div><button class="glass round more" aria-label="更多">${svg('dots')}</button></header>
  <div id="deskbar"><div class="glass two"><i></i><button aria-label="触控板模式">${svg('cursor', 1.7)}</button><button aria-label="直接触摸模式">${svg('hand', 1.6)}</button></div><div style="display:flex;gap:12px"><button class="glass round ctl" aria-label="控制键">${svg('cmd', 1.7)}</button><button class="glass round z" aria-label="缩放">${svg('zoom', 1.9)}</button><button class="glass round k" aria-label="键盘">${svg('keyboard', 1.6)}</button></div></div><input id="dtext" inputmode="none" style="position:absolute;opacity:0;pointer-events:none" aria-label="远程键盘输入"><div id="dkeys"><div class="glass kgrp mods">${MODS.map(m => `<button data-m="${m[0]}" aria-label="${m[2]}">${m[1]}</button>`).join('')}</div><div class="glass kgrp mid"><div class="slide"></div></div><div class="glass kgrp"><button class="stick" aria-label="方向摇杆">${$('#stick').innerHTML}</button><button class="dkb" aria-label="键盘">${svg('keyboard', 1.6)}</button></div></div><div id="combo" class="glass"></div>`;
  d.firstChild.nextSibling.classList.add('m'); Object.assign(desk, { mode: 0, big: false }); resize(desk.tall);
  $('.back', d).onclick = () => pop(); $('.k', d).onclick = () => kb.on ? hideKb() : focusInput($('#dtext')); $('.z', d).onclick = () => fit(!desk.big); $('.ctl', d).onclick = () => { dk.on = !dk.on; buzz(); $('.ctl', d).classList.toggle('lit2', dk.on); rowTo(); }; deskKeys(d);
  $('.more', d).onclick = e => menu(e.currentTarget, [{ head: '显示' }, { label: '铺满手机', check: desk.tall, go: () => shape(true) }, { label: 'Mac 原来的比例', check: !desk.tall, go: () => shape(false) }, '-', { icon: 'lock', label: '锁定屏幕', go: () => notice('已锁定 ' + h.name) }, { icon: 'cmd', label: '发送组合键', go: () => notice('原型里不发送组合键') }]);
  $$('.two button', d).forEach((b, i) => b.onclick = () => { desk.mode = i; $('.two i', d).style.transform = `translateX(${i * 52}px)`; buzz(); });
  push('desk');
}
// 让 Mac 换一块和手机同比例的虚拟屏：窗口重新排，不用缩放平移
function shape(tall) { const m = $('#mac'); if (desk.tall === tall) return; m.animate([{ opacity: 1, filter: 'blur(0)' }, { opacity: 0, filter: 'blur(14px)' }], 160).onfinish = () => { resize(tall); m.animate([{ opacity: 0, filter: 'blur(14px)' }, { opacity: 1, filter: 'blur(0)' }], 260); }; }
function resize(tall) { const m = $('#mac'); desk.tall = tall; desk.mw = tall ? 520 : 1440; desk.mh = tall ? Math.round(520 * (H() - css('--top') - css('--bot') - 124) / (W() - 8)) : 900; m.style.width = desk.mw + 'px'; m.style.height = desk.mh + 'px'; m.classList.toggle('tall', tall); desk.px = desk.mw * .53; desk.py = desk.mh * .47; fit(false, true); }
/* 控制键：修饰键点一下管一次，再点一下锁住；按下后中间换成这个键最常用的组合 */
const MODS = [['cmd', '⌘', 'Command'], ['alt', '⌥', 'Option'], ['ctrl', '⌃', 'Control'], ['shift', '⇧', 'Shift']];
const dk = { on: false, r: 0, m: {}, fn: false };
const KEYS = {
  '': [['esc', 'esc'], ['tab', 'tab'], ['back', '⌫'], ['fn', 'F1–12'], ['home', 'home'], ['end', 'end'], ['pgup', '上页'], ['pgdn', '下页']],
  fn: [['fn', '‹'], ...[...Array(12)].map((_, i) => ['F' + (i + 1), 'F' + (i + 1)])],
  cmd: [['tab', '⇥', '切换'], ['space', '空格', '搜索'], ['c', 'C', '复制'], ['v', 'V', '粘贴'], ['z', 'Z', '撤销'], ['a', 'A', '全选'], ['s', 'S', '存储'], ['w', 'W', '关窗口'], ['q', 'Q', '退出']],
  ctrl: [['up', '↑', '全部窗口'], ['left', '←', '左桌面'], ['right', '→', '右桌面'], ['c', 'C', '中断'], ['space', '空格', '输入法']],
  alt: [['left', '←', '前一词'], ['right', '→', '后一词'], ['back', '⌫', '删一词']],
  'cmd+shift': [['3', '3', '全屏截图'], ['4', '4', '选区截图'], ['5', '5', '截图工具'], ['z', 'Z', '重做'], ['t', 'T', '找回标签']],
  'cmd+alt': [['esc', 'esc', '强制退出'], ['d', 'D', '程序坞']], 'cmd+ctrl': [['q', 'Q', '锁屏'], ['f', 'F', '全屏'], ['space', '空格', '表情']], shift: [['tab', '⇥', '上一项'], ['enter', '⏎', '换行']],
};
const modNow = () => ['cmd', 'alt', 'ctrl', 'shift'].filter(m => dk.m[m]);
let stripId;
function strip() {
  const box = $('#dkeys .slide'), id = modNow().join('+') || (dk.fn ? 'fn' : ''); $$('#dkeys [data-m]').forEach(b => { b.classList.toggle('lock', !!dk.m[b.dataset.m]); b.classList.toggle('held2', dk.m[b.dataset.m] === 2); });
  $('#dkeys').classList.toggle('mod', modNow().length > 0);
  if (id === stripId && box.innerHTML) return; const first = !box.innerHTML; stripId = id; const list = KEYS[id] || KEYS[''];
  const fill = () => { box.innerHTML = list.map(([k, t, n]) => `<button data-d="${k}" class="${n ? 'pair' : ''}">${t}${n ? `<small>${n}</small>` : ''}</button>`).join(''); box.scrollLeft = 0; $$('button', box).forEach((b, i) => first || calm.matches || b.animate([{ opacity: 0, transform: 'translateY(10px) scale(.9)', filter: 'blur(3px)' }, { opacity: 1, transform: 'none', filter: 'blur(0)' }], { duration: 260, delay: Math.min(i, 5) * 22, fill: 'backwards', easing: 'cubic-bezier(.2,.9,.3,1.15)' })); };
  first ? fill() : box.animate([{ opacity: 1 }, { opacity: 0 }], 80).onfinish = fill;
}
const NAMES = { esc: 'esc', tab: '⇥', back: '⌫', space: '空格', ' ': '空格', enter: '⏎', up: '↑', down: '↓', left: '←', right: '→', home: '↖', end: '↘', pgup: '⇞', pgdn: '⇟' };
let comboTimer;
function combo(text, stay) { const c = $('#combo'); clearTimeout(comboTimer); c.textContent = text; c.classList.toggle('on', !!text); if (text && !stay) comboTimer = setTimeout(() => c.classList.remove('on'), 900); }
const signs = () => MODS.filter(m => dk.m[m[0]]).map(m => m[1]).join('');
// 发一个键：带上已按下的修饰键，单次的用完松开
function sendKey(k) {
  const mod = modNow().join('+'); if (mod || NAMES[k] || k[0] === 'F') combo(signs() + (NAMES[k] || k.toUpperCase())); buzz(5);
  const m = $('#mac'); $('.hud', m)?.remove(); let hud;
  if (mod === 'cmd' && k === 'tab') hud = `<div class="hud sws">${['claude', 'shell', 'codex', 'gemini'].map((x, i) => `<i class="app ${x} ${i === 1 ? 'on' : ''}">${glyph(x)}</i>`).join('')}</div>`;
  if (mod === 'cmd' && (k === 'space' || k === ' ')) hud = `<div class="hud spot">${svg('search', 1.8)}聚焦搜索</div>`;
  if (hud) { m.append(el(hud)); if (k === 'tab') { const h = $('.hud', m); setTimeout(() => h.remove(), 1500); } }
  for (const x in dk.m) if (dk.m[x] === 1) dk.m[x] = 0; strip();
}
// 系统键盘打的字：有修饰键就当组合键发，没有就照常输入
function deskKey(k) { if (modNow().length) { if (k !== 'shift' && k !== 'num') sendKey(k); return true; } if (k === 'enter') { sendKey('enter'); return true; } return false; }
function rowTo() { const to = dk.on || kb.on?.id === 'dtext' ? 1 : 0; spring('dkeys', { from: dk.r, to, response: .4, damping: .8, step: drawRow }); if (!to) { dk.m = {}; combo(''); strip(); } }
function drawRow(r = dk.r) { dk.r = r; const n = $('#dkeys'); if (!n) return; const f = clamp(kb.y / kbH()), bot = css('--bot'); n.style.transform = `translateY(${-lerp(bot + 60, kb.y + 8, f) + (1 - r) * 70}px) scale(${lerp(.92, 1, clamp(r))})`; n.style.opacity = clamp(r * 1.4 - .3); n.style.pointerEvents = r > .5 ? '' : 'none'; const b = $('#deskbar'); b.style.opacity = 1 - clamp(f * 2.5); b.style.pointerEvents = f > .4 ? 'none' : ''; if (kb.for?.id === 'dtext' && springs.has('kb')) { const a = aimDesk(desk.s); desk.x = a.x; desk.y = a.y; drawDesk(); } }
function deskKeys(d) {
  dk.on = false; dk.r = 0; dk.m = {}; dk.fn = false; stripId = null; strip(); drawRow(0);
  const row = $('#dkeys'), held = {}; row.addEventListener('pointerdown', e => { e.preventDefault(); e.stopPropagation(); });
  row.addEventListener('click', e => {
    const b = e.target.closest('button'); if (!b) return;
    if (b.dataset.m) { const m = b.dataset.m, now = e.timeStamp; dk.m[m] = !dk.m[m] ? 1 : dk.m[m] === 1 && now - held[m] < 350 ? 2 : 0; held[m] = now; buzz(dk.m[m] === 2 ? 14 : 5); dk.fn = false; strip(); return combo(signs(), true); }
    if (b.dataset.d === 'fn') { dk.fn = !dk.fn; buzz(); return strip(); } if (b.dataset.d) sendKey(b.dataset.d);
  });
  joystick($('.stick', row), sendKey); $('.dkb', row).onclick = () => kb.on ? hideKb() : focusInput($('#dtext'));
  $('#dtext').oninput = e => { const c = $('#mac .cd'); c.textContent = e.target.value || '银行卡号'; c.style.color = e.target.value ? '#1d1d20' : ''; };
}
function drawDesk() { const m = $('#mac'); if (!m) return; $('#desk').style.setProperty('--cover', clamp((css('--top') + 50 - desk.y) / 40)); m.style.transform = `translate(${desk.x}px,${desk.y}px) scale(${desk.s})`; m.style.borderRadius = desk.big ? 0 : 8 / desk.s + 'px'; $('#ptr').style.transform = `translate(${desk.px - 6}px,${desk.py - 3}px) scale(${clamp(.62 / desk.s, .8, 1.7)})`; }
function aimDesk(s) { const mw = desk.mw * s, mh = desk.mh * s, w = W(), top = css('--top') + 58, bot = H() - Math.max(css('--bot') + 62, kb.y ? kb.y + 60 : 0), room = bot - top; const x = mw <= w ? (w - mw) / 2 : clamp(w / 2 - desk.px * s, w - mw, 0), y = mh <= room ? top + (room - mh) / 2 : clamp(top + room / 2 - desk.py * s, bot - mh, top); return { x, y }; }
function fit(big, now) { desk.big = big; const s0 = desk.s, x0 = desk.x, y0 = desk.y, s1 = big ? (desk.tall ? 1.3 : .74) : (W() - 8) / desk.mw, t = aimDesk(s1), step = p => { desk.s = lerp(s0, s1, p); desk.x = lerp(x0, t.x, p); desk.y = lerp(y0, t.y, p); drawDesk(); }; now ? step(1) : spring('desk', { from: 0, to: 1, response: .44, damping: .88, step }); }
function click(x, y) { if (modNow().length) { combo(signs() + ' 点按'); for (const m in dk.m) if (dk.m[m] === 1) dk.m[m] = 0; strip(); } $('#mac .hud')?.remove(); const r = el('<i class="ripple"></i>'); r.style.left = x + 'px'; r.style.top = y + 'px'; $('#mac').append(r); setTimeout(() => r.remove(), 460); buzz(); const a = $('#mac .ap'); const b = a.getBoundingClientRect(), m = $('#mac').getBoundingClientRect(), k = m.width / desk.mw; if (x > (b.left - m.left) / k && x < (b.right - m.left) / k && y > (b.top - m.top) / k && y < (b.bottom - m.top) / k) { a.textContent = '付款成功'; a.style.background = '#1f9d4d'; } }
let d0, lastTap = 0;
pan($('#desk'), { axis: 'both', start: (e, dx) => { if (e.target.closest('button')) return false; springs.get('desk')?.stop(); d0 = { ...desk, back: e.clientX - phone.getBoundingClientRect().left < 26 && dx > 0 || nav.n < .995 }; if (d0.back) swipeBack.grab(); },
  move: (dx, dy, m) => { if (d0.back) return swipeBack.move(dx); if (desk.mode === 0) { desk.px = clamp(d0.px + dx / desk.s * .8, 0, desk.mw - 2); desk.py = clamp(d0.py + dy / desk.s * .8, 0, desk.mh - 2); if (desk.big) { const a = aimDesk(desk.s); desk.x = lerp(desk.x, a.x, .35); desk.y = lerp(desk.y, a.y, .35); } } else if (desk.big) { desk.x = clamp(d0.x + dx, W() - desk.mw * desk.s, 0); desk.y = clamp(d0.y + dy, H() - 160 - desk.mh * desk.s, css('--top') + 58); } drawDesk(); },
  end: (dx, _, v) => { if (d0.back) return swipeBack.end(dx, v); if (desk.mode === 0 && desk.big) fit(true); },
  tap: e => { if (e.target.closest('button')) return; const now = e.timeStamp; if (now - lastTap < 280) { lastTap = 0; return fit(!desk.big); } lastTap = now; if (desk.mode === 1) { const p = phone.getBoundingClientRect(), k = p.width / W(); const x = ((e.clientX - p.left) / k - desk.x) / desk.s, y = ((e.clientY - p.top) / k - desk.y) / desk.s; if (x < 0 || y < 0 || x > desk.mw || y > desk.mh) return; desk.px = x; desk.py = y; drawDesk(); } click(desk.px, desk.py); } });

/* ---------- 设置 ---------- */
const sheet = { p: 0 };
const drawSheet = p => { sheet.p = p; $('#sheet').style.transform = `translateY(${(1 - p) * 100}%)`; $('#dim').style.opacity = clamp(p) * .32; };
const sq = (icon, bg) => `<span class="sq" style="background:${bg}">${svg(icon, 1.9)}</span>`;
const G = [[['gear', '#8c9099', '通用', '', 'general'], ['globe', 'linear-gradient(#c05cff,#8a35f0)', '电脑', () => hosts.length, 'hosts'], ['wifi', '#26282c', 'Tailscale', '已连接', 'tail']], [['eye', 'linear-gradient(#4b9bff,#1c62f5)', '外观', () => ({ auto: '自动', light: '浅色', dark: '深色' }[prefs.look]), 'look'], ['pencil', 'linear-gradient(#ff8a4c,#f0457a)', '终端主题', () => ({ auto: '跟随外观', light: '纸白', dark: '石墨' }[prefs.theme]), 'theme']], [['compose', '#1d2023', '终端', '', 'term'], ['keyboard', '#8c9099', '键盘', '', 'keyboard'], ['bell', 'linear-gradient(#ff5c55,#ea2f3b)', '提醒', '打开 App 时', 'bell']], [['lock', 'linear-gradient(#3fcf6b,#1fa84b)', '隐私与安全', '', 'safe']]];
function openSettings(page) {
  const s = $('#sheet'); s.hidden = false; const rows = q => G.map(g => g.filter(r => r[2].includes(q))).filter(g => g.length).map(g => `<div class="group">${g.map(r => `<button class="set" data-pg="${r[4]}">${sq(r[0], r[1])}<span>${r[2]}</span><em>${typeof r[3] === 'function' ? r[3]() : r[3]}</em>${chev}</button>`).join('')}</div>`).join('') || '<div class="none"><b>没有这项设置</b></div>';
  s.innerHTML = `<div class="pg rootpg"><div class="scroll body">${rows('')}</div><div class="glass ss">${svg('search', 2)}<input inputmode="none" placeholder="搜索设置" aria-label="搜索设置"></div></div><div class="pg subpg" style="transform:translateX(100%)"></div><div class="hd"><button class="glass round bk" aria-label="返回" style="opacity:0;pointer-events:none">${svg('left', 2.3)}</button><b>设置</b><button class="glass round close" aria-label="关闭">${svg('x', 2.1)}</button></div>`;
  const inp = $('.ss input', s); $('.ss', s).onclick = () => focusInput(inp, '搜索'); inp.oninput = () => $('.body', s).innerHTML = rows(inp.value.trim());
  s.onclick = e => { const b = e.target.closest('[data-pg]'); if (b) sub(b.dataset.pg); }; $('.close', s).onclick = () => closeSheet(); $('.bk', s).onclick = () => { sub(null); $('.body', s).innerHTML = rows(''); };
  dragSheet($('.hd', s), $('.body', s)); spring('sheet', { from: sheet.p, to: 1, response: .44, damping: .9, step: drawSheet }); if (page) sub(page);
}
function closeSheet(v = 0) { hideKb(); spring('sheet', { from: sheet.p, to: 0, v, response: .36, damping: 1, step: p => drawSheet(Math.max(0, p)), done: () => $('#sheet').hidden = true }); }
const sheetEnd = (dy, v) => dy + v * .2 > H() * .32 ? closeSheet(-v / H()) : spring('sheet', { from: sheet.p, to: 1, v: -v / H(), response: .4, damping: .86, step: drawSheet });
function dragSheet(hd, body) {
  pan(hd, { axis: 'y', start: () => { springs.get('sheet')?.stop(); }, move: (_, dy) => drawSheet(dy > 0 ? 1 - dy / H() : 1 - dy * .08 / H()), end: (_, dy, __, v) => sheetEnd(dy, v) });
  let y0, on, last, v = 0; body.addEventListener('touchstart', e => { y0 = body.scrollTop <= 0 ? e.touches[0].clientY : null; on = false; }, { passive: true });
  body.addEventListener('touchmove', e => { if (y0 == null) return; const y = e.touches[0].clientY, dy = y - y0; if (!on && dy < 6) { if (dy < -4) y0 = null; return; } on = true; e.preventDefault(); if (last) v = (y - last[0]) / Math.max(1, e.timeStamp - last[1]) * 1000; last = [y, e.timeStamp]; drawSheet(1 - dy / H()); }, { passive: false });
  body.addEventListener('touchend', e => { if (on) sheetEnd(e.changedTouches[0].clientY - y0, v); on = false; last = null; });
}
const sw = (name, on, note = '', key = '') => `<button class="set plain" data-sw="${key}"><span>${name}${note && `<small>${note}</small>`}</span><i class="sw ${on ? 'on' : ''}"></i></button>`;
const opt = (key, v, name) => `<button class="set plain" data-opt="${key}:${v}"><span>${name}</span><i class="ok" style="opacity:${prefs[key] === v ? 1 : 0}">${svg('check', 2.4)}</i></button>`;
const val = (n, v) => `<div class="set plain"><span>${n}</span><em>${v}</em></div>`;
const pages = {
  general: ['通用', () => `<div class="group">${sw('触感反馈', prefs.haptic, '', 'haptic')}${sw('打开时回到上次的标签', prefs.s1 ??= true)}</div><div class="group">${val('语言', '跟随系统')}${val('版本', '原型 2')}</div>`],
  hosts: ['电脑', () => `<div class="group">${hosts.map(h => `<button class="set" data-edit="${h.id}">${sq(h.icon, '#8c9099')}<span>${h.name}<small>${h.route}</small></span>${chev}</button>`).join('')}</div><div class="group"><button class="set plain" data-add><span style="color:var(--blue)">添加电脑</span></button></div>`],
  tail: ['Tailscale', () => `<div class="group">${val('状态', '已连接')}${val('这台 iPhone', '100.64.0.31')}</div><div class="group">${hosts.map(h => val(h.name, h.route)).join('')}</div><p class="foot">连接由系统里的 Tailscale App 建立。能打洞时直接相连，打不通时经加密中继转发。</p>`],
  look: ['外观', () => `<div class="group">${opt('look', 'auto', '自动')}${opt('look', 'light', '浅色')}${opt('look', 'dark', '深色')}</div>`],
  theme: ['终端主题', () => `<div class="themes">${[['light', '纸白', ''], ['dark', '石墨', 'tdark']].map(([v, n, c]) => `<button class="theme ${c} ${prefs.theme === v ? 'on' : ''}" data-opt="theme:${v}"><div><pre style="font-size:10.5px">${mark('‹g:❯› git status\n位于分支 ‹p:main›\n  ‹g:+ 58› ‹o:- 3›\n‹g:✓ 12 passed›')}</pre></div>${n}</button>`).join('')}</div><div class="group">${opt('theme', 'auto', '跟随外观')}</div>`],
  term: ['终端', () => `<div class="group">${val('字体', 'JetBrains Mono')}${val('字号', '12')}</div><div class="group">${sw('光标平滑移动', prefs.s2 ??= true)}${sw('点链接时先询问', prefs.s3 ??= true)}</div>`],
  keyboard: ['键盘', () => `<div class="group">${sw('显示按键条', prefs.s4 ??= true)}${sw('Option 作为 Alt', prefs.s5 ??= true)}${val('摇杆连发速度', '中')}</div><p class="foot">按键条往上拖可以打开写消息的面板。</p>`],
  bell: ['提醒', () => `<div class="group">${sw('需要批准时', prefs.s6 ??= true)}${sw('任务完成时', prefs.s7 ??= true)}</div><p class="foot">电脑上没有安装 Comet 的服务，所以提醒只在 App 打开时出现。</p>`],
  safe: ['隐私与安全', () => `<div class="group">${sw('打开时验证面容 ID', prefs.s8 ??= false)}${sw('在切换器中隐藏内容', prefs.s9 ??= true)}</div><p class="foot">密钥和密码保存在这台 iPhone 的钥匙串里，不会同步。</p>`],
};
let subp = 0; const drawSub = p => { subp = p; const s = $('#sheet'); $('.subpg', s).style.transform = `translateX(${(1 - p) * 100}%)`; $('.rootpg', s).style.transform = `translateX(${-p * 28}%)`; const b = $('.bk', s); b.style.opacity = clamp(p * 1.6 - .5); b.style.transform = `scale(${lerp(.6, 1, clamp(p))})`; b.style.pointerEvents = p > .5 ? 'auto' : 'none'; };
function sub(id) {
  const s = $('#sheet'), t = $('.hd b', s); hideKb(); const name = id ? pages[id][0] : '设置'; t.animate([{ opacity: 1 }, { opacity: 0 }], 110).onfinish = () => { t.textContent = name; t.animate([{ opacity: 0 }, { opacity: 1 }], 160); };
  if (id) { const g = $('.subpg', s), draw = () => { g.innerHTML = `<div class="scroll">${pages[id][1]()}</div>`; }; draw(); subp = 0; g.onclick = e => { const b = e.target.closest('button'); if (!b) return; if (b.dataset.opt) { const [k, v] = b.dataset.opt.split(':'); prefs[k] = v; buzz(); dress(); draw(); } if (b.dataset.sw !== undefined) { const k = b.dataset.sw; prefs[k] = !prefs[k]; $('.sw', b).classList.toggle('on'); buzz(); } if (b.dataset.edit) { closeSheet(); setTimeout(() => openCard('form', hosts.find(h => h.id === b.dataset.edit)), 260); } if ('add' in b.dataset) { closeSheet(); setTimeout(() => openCard('start'), 260); } }; }
  spring('sub', { from: subp, to: id ? 1 : 0, response: .4, damping: .95, step: drawSub });
}
pan($('#sheet'), { start: (e, dx) => subp > .9 && dx > 0, move: dx => { springs.get('sub')?.stop(); drawSub(clamp(1 - dx / W())); }, end: (dx, _, v) => { if (dx + v * .2 > W() * .4) $('.bk', $('#sheet')).click(); else spring('sub', { from: subp, to: 1, response: .36, damping: .95, step: drawSub }); } });

/* ---------- 添加电脑：同一张卡片原地变形 ---------- */
const card = { p: 0, h: 0, stage: null, data: {} };
const drawCard = p => { card.p = p; $('#card').style.transform = `translateY(calc(${(1 - p) * 100}% + ${(1 - p) * 12}px))`; $('#dim').style.opacity = clamp(p) * .32; };
const bk = (label = '返回', i = 'left') => `<button class="glass round bk" data-go="back" aria-label="${label}">${svg(i, 2.2)}</button>`;
const stages = {
  start: () => `<h2>连接一台电脑</h2><p>在电脑上打开 Comet，扫它显示的二维码。只用终端的话，不装也能手动添加。</p><button class="cta glass" data-go="form">手动填写</button><button class="cta blue" data-go="scan">${svg('qr', 1.9)}扫码配对</button>`,
  scan: () => `${bk()}<h2>扫码配对</h2><p>对准电脑菜单栏里 Comet 的二维码。</p><div class="cam"><div class="qr">${qr()}</div><i></i><i></i><i></i><i></i></div>`,
  form: () => `${bk()}<h2>${card.edit ? '编辑电脑' : '添加电脑'}</h2><p>Tailscale 名称、IP 或域名都可以。</p><label style="margin-top:0">地址</label><div class="inp"><input inputmode="none" data-f="addr" placeholder="studio.tail1234.ts.net" value="${card.data.addr || ''}" aria-label="地址"></div><label>用户名</label><div class="inp"><input inputmode="none" data-f="user" placeholder="电脑上的登录名" value="${card.data.user || ''}" aria-label="用户名"></div><label>登录方式</label><div class="seg" data-v="${card.data.auth || 0}"><i style="width:calc(50% - 3px);transform:translateX(${(card.data.auth || 0) * 100}%)"></i><button data-seg="0">这台 iPhone 的密钥</button><button data-seg="1">密码</button></div><button class="cta blue" data-go="link" style="margin-top:22px" ${card.data.addr && card.data.user ? '' : 'disabled'}>${card.edit ? '保存' : '连接'}</button>`,
  link: () => `<h2>正在连接</h2><p>${esc(card.data.addr || '')}</p><div class="steps"><div class="now"><u>${svg('check', 3)}</u>找到电脑<em></em></div><div><u>${svg('check', 3)}</u>验证身份<em></em></div><div><u>${svg('check', 3)}</u>读取会话<em></em></div></div><button class="cta glass" data-go="back">取消</button>`,
  trust: () => `<h2>确认是这台电脑</h2><p>第一次连接，请核对它的指纹。以后指纹变了，Comet 会停下来提醒你。</p><div class="fp">SHA256:q7Vn2mXc4tRk9pLw<br>Zb8sYe1uJf6hGd3oAi5</div><button class="cta glass" data-go="back">取消</button><button class="cta blue" data-go="trusted">一致，继续</button>`,
  done: () => `<h2>已连接</h2><p>${card.data.addr === 'mac-mini' ? '可以用终端和远程桌面了。' : '找到 Rex 和 tmux。'}给它选个名字和图标。</p><div class="pick">${['desktop', 'laptop', 'studio', 'server'].map(i => `<button data-icon="${i}" class="${i === card.data.icon ? 'on' : ''}" aria-label="${i}">${svg(i, 1.6)}</button>`).join('')}</div><div class="inp"><input inputmode="none" data-f="name" value="${esc(card.data.name || '')}" placeholder="名字" aria-label="名字"></div><button class="cta blue" data-go="finish" style="margin-top:16px">完成</button>`,
};
const trailOf = { scan: 'start', form: 'start', link: 'form', trust: 'form' };
function openCard(stage, h) { card.edit = h; card.data = h ? { addr: h.name.toLowerCase().replace(/ /g, '-') + '.tail1234.ts.net', user: 'dev', name: h.name, icon: h.icon } : { icon: 'desktop' }; const c = $('#card'); c.hidden = false; c.innerHTML = ''; card.h = 0; toStage(stage, true); spring('card', { from: 0, to: 1, response: .42, damping: .84, step: drawCard }); }
function closeCard(v = 0) { hideKb(); clearTimeout(card.timer); spring('card', { from: card.p, to: 0, v, response: .34, damping: 1, step: p => drawCard(Math.max(0, p)), done: () => $('#card').hidden = true }); }
function toStage(id, now) {
  const c = $('#card'), old = $('.stage:last-child', c), n = el(`<div class="stage">${stages[id]()}</div>`); card.stage = id; clearTimeout(card.timer); hideKb(); c.append(n); const h = n.scrollHeight, from = card.h;
  $$('.inp', n).forEach(i => i.onclick = () => { focusInput($('input', i), '完成'); setTimeout(() => i.scrollIntoView({ block: 'center', behavior: 'smooth' }), 260); });
  $$('[data-f]', n).forEach(i => i.oninput = () => { card.data[i.dataset.f] = i.value; const b = $('[data-go=link]', n); if (b) b.disabled = !(card.data.addr && card.data.user); });
  if (now) { card.h = h; c.style.height = h + 'px'; } else {
    if (old) { old.style.pointerEvents = 'none'; old.animate([{ opacity: 1, filter: 'blur(0)' }, { opacity: 0, filter: 'blur(5px)' }], { duration: 150, fill: 'forwards' }).onfinish = () => old.remove(); }
    n.animate([{ opacity: 0, filter: 'blur(5px)', transform: 'translateY(14px)' }, { opacity: 1, filter: 'blur(0)', transform: 'none' }], { duration: 300, easing: 'cubic-bezier(.2,.8,.2,1)' });
    spring('cardh', { from, to: h, response: .4, damping: .8, step: y => { card.h = y; c.style.height = y + 'px'; } });
  }
  if (id === 'scan') card.timer = setTimeout(() => { $('.cam', n).classList.add('hit'); buzz(14); Object.assign(card.data, { icon: 'desktop', name: 'Mac mini', addr: 'mac-mini' }); card.timer = setTimeout(() => toStage('done'), 620); }, 2200);
  if (id === 'link') { const S = $$('.steps div', n); const ok = (i, t) => { S[i].className = 'ok'; $('em', S[i]).textContent = t; if (S[i + 1]) S[i + 1].className = 'now'; buzz(); }; const go = card.trusted; card.trusted = false;
    if (go) { ok(0, '直连 · 9 ms'); ok(1, ''); card.timer = setTimeout(() => { ok(2, '2 个会话'); card.timer = setTimeout(() => toStage('done'), 450); }, 900); } else card.timer = setTimeout(() => { ok(0, '直连 · 9 ms'); card.timer = setTimeout(() => toStage('trust'), 750); }, 900); }
}
$('#card').addEventListener('click', e => {
  const b = e.target.closest('button'); if (!b) return; const go = b.dataset.go; buzz(4);
  if (b.dataset.seg) { card.data.auth = +b.dataset.seg; $('.seg i').style.transform = `translateX(${b.dataset.seg * 100}%)`; return; }
  if (b.dataset.icon) { card.data.icon = b.dataset.icon; $$('.pick button').forEach(x => x.classList.toggle('on', x === b)); return; }
  if (go === 'back') return card.edit ? closeCard() : toStage(trailOf[card.stage] || 'start');
  if (go === 'link' && card.edit) { closeCard(); return notice('已保存'); }
  if (go === 'link' || stages[go]) { card.data.name ||= (card.data.addr || '').split('.')[0]; return toStage(go); }
  if (go === 'trusted') { card.trusted = true; return toStage('link'); }
  if (go === 'finish') { hosts.push({ id: 'h' + hosts.length, name: card.data.name || '新电脑', icon: card.data.icon, route: '直连 · 9 ms', sessions: [{ name: 'main', src: 'tmux', tabs: [{ title: 'zsh', path: '~', agent: 'shell', state: '', time: '刚刚', panes: [pane('shell', T.shell, '~')] }] }] }); drawHome(); closeCard(); setTimeout(() => $('#list').scrollTo({ top: 1e6, behavior: 'smooth' }), 260); }
});
pan($('#card'), { axis: 'y', start: () => { springs.get('card')?.stop(); }, move: (_, dy) => drawCard(dy > 0 ? 1 - dy / card.h : 1 - dy * .12 / card.h), end: (_, dy, __, v) => dy + v * .2 > card.h * .4 ? closeCard(-v / card.h) : spring('card', { from: card.p, to: 1, v: -v / card.h, response: .4, damping: .8, step: drawCard }) });
$('#phone').addEventListener('pointerdown', e => { if (e.target.closest('#sheet,#card,#kb,#menu,#veil,#notice,#art')) return; if (!$('#card').hidden && card.p > .8) { e.preventDefault(); e.stopPropagation(); addEventListener('click', stopClick, { capture: true, once: true }); setTimeout(() => removeEventListener('click', stopClick, true), 400); closeCard(); } else if (!$('#sheet').hidden && sheet.p > .8) { e.stopPropagation(); addEventListener('click', stopClick, { capture: true, once: true }); setTimeout(() => removeEventListener('click', stopClick, true), 400); closeSheet(); } }, true);

/* ---------- 玻璃边缘折射（仅 Chromium 支持；Safari 用模糊加受光边） ---------- */
if (navigator.userAgentData?.brands?.some(b => /Chrom/.test(b.brand))) {
  const lens = (id, w, h, r) => {
    const c = document.createElement('canvas'); c.width = w; c.height = h; const g = c.getContext('2d'), im = g.createImageData(w, h), band = Math.min(15, h / 3);
    for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
      const cx = clamp(x + .5, r, w - r), cy = clamp(y + .5, r, h - r), dx = x + .5 - cx, dy = y + .5 - cy, d = Math.hypot(dx, dy) || 1, edge = r - d, k = edge < band && edge > -1 ? Math.pow(1 - clamp(edge / band), 2) : 0, i = (y * w + x) * 4;
      im.data[i] = 128 - dx / d * k * 127; im.data[i + 1] = 128 - dy / d * k * 127; im.data[i + 2] = 128; im.data[i + 3] = 255;
    }
    g.putImageData(im, 0, 0);
    $('#lenses').innerHTML += `<filter id="${id}" x="0" y="0" width="${w}" height="${h}" filterUnits="userSpaceOnUse" color-interpolation-filters="sRGB"><feImage href="${c.toDataURL()}" width="${w}" height="${h}" result="m"/><feDisplacementMap in="SourceGraphic" in2="m" scale="34" xChannelSelector="R" yChannelSelector="G"/></filter>`;
  };
  lens('l48', 48, 48, 24); lens('l97', 97, 48, 24); lens('l45', 45, 45, 22.5);
  document.head.append(el('<style>#gear,#eye{--lens:url(#l48);--b:2.5px}.float .round{--lens:url(#l45);--b:2.5px}</style>'));
}

/* ---------- 开始 ---------- */
$('#status span').innerHTML = '<svg viewBox="0 0 19 12" fill="currentColor"><rect y="8" width="3.2" height="4" rx=".9"/><rect x="5" y="5.5" width="3.2" height="6.5" rx=".9"/><rect x="10" y="3" width="3.2" height="9" rx=".9"/><rect x="15" width="3.2" height="12" rx=".9"/></svg><svg viewBox="0 0 17 12" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M1.5 4.3a10 10 0 0 1 14 0M4.2 7.3a6 6 0 0 1 8.6 0"/><path d="M8.5 10.3h.01" stroke-width="2.8"/></svg><svg viewBox="0 0 27 12" fill="none"><rect x=".5" y=".5" width="22" height="11" rx="3.5" stroke="currentColor" opacity=".4"/><rect x="2" y="2" width="19" height="8" rx="2.2" fill="currentColor"/><path d="M24.3 4v4c.8-.3 1.3-1.1 1.3-2s-.5-1.7-1.3-2z" fill="currentColor" opacity=".45"/></svg>';
function start() { drawHome(); drawBar(0); dress(); }
const zoomFit = () => root.style.setProperty('--fit', Math.min(1, (innerHeight - 40) / 868)); addEventListener('resize', () => { zoomFit(); drawBar(bar.p); }); zoomFit();
const first = () => all()[0];
function home() { for (const k of [...springs.keys()]) springs.get(k)?.stop(); closeMenu(true); kb.on = null; drawKb(0); drawMail(0); bar.open = false; ui.query = ''; $('#field input').value = ''; drawBar(0); for (const n of ['term', 'desk', 'over', 'sheet', 'card']) { $('#' + n).hidden = true; $('#' + n).style.cssText = ''; } for (const n of ['.float', '#pill', '.edge']) $(n, $('#term')).style.opacity = ''; $('#ask').style.cssText = ''; $('#lost').classList.remove('on'); $('#art').hidden = true; $('#art').innerHTML = ''; sheet.p = card.p = subp = 0; $('#dim').style.opacity = 0; layers.length = 1; nav.n = 1; $('#home').style.cssText = ''; drawHome(); bright(); }
$('aside').append(el('<p style="margin-top:18px"><a href="mac.html" style="color:var(--blue);text-decoration:none">查看电脑端 ›</a></p>'));
const tour = [
  ['会话列表', () => {}], ['电脑菜单（水滴变形）', () => hostMenu($('[data-host]'), hosts[0])], ['搜索', () => search(true)], ['动态', () => setActivity(!ui.activity)],
  ['终端：左右滑分屏', () => { first().t.chat = false; openTab(first()); }], ['键盘、摇杆、写消息', () => { openTab(first()); setTimeout(() => { showKb('term'); setTimeout(() => mailTo(112), 450); }, 520); }], ['聊天模式', () => { const x = first(); x.t.chat = true; openTab(x); }], ['聊天里批准命令', () => { const x = all().find(x => x.t.agent === 'codex'); x.t.chat = true; openTab(x); }], ['看产物', () => { const x = first(); x.t.chat = true; openTab(x); setTimeout(() => openArt('web', $('.artc .th')), 700); }], ['全部产物', () => { const x = first(); x.t.chat = true; openTab(x); setTimeout(openArts, 560); }], ['批准命令', () => { const x = all().find(x => x.t.agent === 'codex'); x.t.chat = false; openTab(x); }],
  ['标签总览', () => { openTab(first()); setTimeout(showOver, 560); }], ['远程桌面：Mac 原来的比例', () => { desk.tall = false; openDesk(hosts[0]); }], ['远程桌面：铺满手机', () => { desk.tall = true; openDesk(hosts[0]); }], ['远程桌面：控制键', () => { desk.tall = true; openDesk(hosts[0]); setTimeout(() => $('#desk .ctl').click(), 520); }], ['添加电脑', () => openCard('start')], ['设置', () => openSettings()], ['深色 / 浅色', () => { prefs.look = isDark() ? 'light' : 'dark'; dress(); }, true],
];
tour.forEach(([n, go, stay]) => { const b = el(`<button>${n}</button>`); b.onclick = () => { if (!stay) home(); go(); }; $('#tour').append(b); });
window.demo = { dk, sendKey, desk, menu, zoom, tour, home, openTab, all, hosts, showKb, hideKb, mailTo, goPane, showOver, openDesk, fit, openCard, toStage, openSettings, prefs, dress, setActivity, search, lose, card, drawPos };