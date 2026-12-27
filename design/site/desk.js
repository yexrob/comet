/* 远程桌面的新设计：只看一个窗口、铺满手机、弱网手感。
   网络是模拟的。S 和 D 是 Mac 上的真实状态，手机只看得到晚到的画面（shot 和 seen），新设计在它上面先动（P） */
(() => {
  const NET = { good: { rtt: 8, loss: 0, mbps: 60 }, weak: { rtt: 180, loss: .03, mbps: 1.2 }, off: null };
  let net = 'good', feel = 'new', netBy = 'me';
  const now = () => performance.now(), late = ms => new Promise(r => setTimeout(r, ms)), weak = () => net === 'weak', fresh2 = () => feel === 'new', rtt = () => NET[net]?.rtt || 0;
  // 一帧多少 kbit、最多几帧：现在不管网络都按满尺寸送，新设计在弱网下动的时候先送一半尺寸
  const plan = () => weak() && fresh2() ? { kb: 26, fps: 30 } : { kb: 90, fps: 60 };

  /* ---------- Mac 上的真实状态 ---------- */
  const BORN = JSON.stringify(WINS), S = {}, shot = {}, P = {}, K = {};
  const up = [], down = [], held = [], frames = [], taps = [], shipped = [], refused = new Set();
  // at 是光标在哪（搜索框 'q'，或第几行），add 是每一行后面打上去的字，tapped 数点了几次能打字的地方
  const fresh = id => ({ x: 0, y: 0, jump: 0, t: 0, sent: new Set(ORDERS.filter(o => o.sent).map(o => o.n)), todo: new Set([0, 1, 3]), q: '', chip: 0, at: { code: 16, notes: 0 }[id] ?? null, add: {}, tapped: 0, sel: null });
  const T = { w: 520 };                                // 铺满手机时那块屏的宽度（点）
  const view = { m: 'win', id: 'orders', open: [], order: [], last: 'win:orders', h: hosts[0], own: new Set(), known: new Set(), fit: new Set(), soon: '' };
  // z 是从下到上的次序，f 是位置，on 是搬到手机屏上的窗口（最后一个在最前）
  let D, seen, era = 0, asked = -1;
  function reset() {
    era++; for (const i in WINS) delete WINS[i]; Object.assign(WINS, JSON.parse(BORN)); for (const o of [S, shot, P, K]) for (const i in o) delete o[i]; for (const i in WINS) S[i] = fresh(i);
    D = seen = { z: Object.keys(WINS).reverse(), f: Object.fromEntries(Object.keys(WINS).map(i => [i, WINS[i].f])), on: [], locked: false };
    T.w = 520; Object.assign(view, { m: 'win', id: 'orders', open: [], order: [], last: 'win:orders', soon: '' }); view.own.clear(); view.known.clear(); view.fit.clear(); shipped.length = 0; refused.clear(); asked = -1; mine = draft = null;
  }
  const frontOf = (d, m = view.m) => (m === 'tall' ? d.on : d.z).at(-1), last2 = (l, i) => [...l.filter(x => x !== i), i];
  function raise(d, i, m = view.m) {
    if (m !== 'tall') return { ...d, z: last2(d.z, i) };
    return { ...d, on: last2(d.on, i), z: last2(d.z, i) };
  }
  function born(id) {
    if (!WINS[id]) { const n2 = D.z.length; WINS[id] = { app: id, title: APPS[id].name, f: [300 + n2 * 24, 60 + n2 * 18, 700, 520], min: 420 }; S[id] = fresh(id); D = { ...D, z: [...D.z, id], f: { ...D.f, [id]: WINS[id].f } }; view.order.push(id); }
    D = { ...raise(D, id), hop: '' }; dirty = true; drawMini();
  }

  const textOf = s => s.at === 'q' ? s.q : s.at != null ? s.add[s.at] || '' : '';
  function paint(w, s) {
    const c = w.c ??= $('.wct', w), p = w.s || {}, id = w.dataset.w; w.s = s; if (!c) return;
    if (p.x !== s.x || p.y !== s.y) c.style.transform = `translate3d(${-s.x}px,${-s.y}px,0)`;
    if (id === 'orders') {
      if (p.sent !== s.sent || p.q !== s.q || p.chip !== s.chip || p.at !== s.at) {
        let left = 0; const q = s.q.trim().toLowerCase();
        for (const r of w.rows ??= $$('.ord', w)) {
          const sent = s.sent.has(+r.dataset.row); if (!sent) left++;
          if (r.classList.contains('sent') !== sent || !w.once) { r.classList.toggle('sent', sent); r.lastElementChild.textContent = sent ? '已发货' : '发货'; }
          r.classList.toggle('off', !((!s.chip || (s.chip === 1) !== sent) && (!q || (r.dataset.sku + r.textContent).toLowerCase().includes(q))));
        }
        w.once = true; $('.left', w).textContent = left; $('.tx', w).textContent = s.q; $('.sf', w).classList.toggle('on', s.at === 'q');
        $$('.chips button', w).forEach((b, i) => b.classList.toggle('on', i === s.chip));
      }
      if (!p.ask !== !s.ask) $('.wask', w).hidden = !s.ask; if (!p.load !== !s.load) w.classList.toggle('load', !!s.load);
    }
    if (id === 'notes' && p.todo !== s.todo) $$('.td', w).forEach((b, i) => b.classList.toggle('on', s.todo.has(i)));
    if ((id === 'notes' || id === 'code') && (p.add !== s.add || p.at !== s.at || p.sel !== s.sel)) {
      let more2 = 0; const [a, b] = s.sel ? [...s.sel].sort((x, y) => x - y) : [-1, -2];
      for (const e of w.eds ??= $$('.ed', w)) {
        const i = +e.dataset.n, t = s.add[i] || '', n0 = id === 'code' ? i + 1 + more2 : 0, key = [t, s.at === i, n0].join('|'), line = e.parentNode;
        if (e.key !== key) { e.key = key; if (n0) line.firstChild.textContent = n0; e.innerHTML = t.split('\n').map((l, j) => (j ? '\n' + (n0 ? `<u>${n0 + j}</u>` : '') : '') + esc(l)).join('') + (s.at === i ? '<i class="cr2"></i>' : ''); }
        line.classList.toggle('sel', i >= a && i <= b); more2 += t.split('\n').length - 1;
      }
    }
  }

  /* ---------- 画什么、多大 ---------- */
  let A;                                               // 手机上留给画面的地方
  const areas = () => { const top = css('--top'), bot = Math.max(css('--bot'), 10); A = { win: { x: 6, y: top + 58, w: W() - 12, h: H() - top - 58 - bot - 62, r: 20 }, tall: { x: 0, y: top, w: W(), h: H() - top, r: 0 } }; };
  const own = id => view.own.has(id);                  // 保持 Mac 上的大小
  // 改成手机的形状：不窄于应用肯缩到的宽度，也不高过 Mac 的屏幕
  const fitted = id => { const w = Math.max(Math.round(A.win.w), WINS[id].min); return own(id) ? { w: WINS[id].f[2], h: WINS[id].f[3] } : { w, h: Math.min(870, Math.round(A.win.h * w / A.win.w)) }; };
  const tallSize = () => ({ w: T.w, h: Math.round(T.w * A.tall.h / A.tall.w) });
  // 手机屏上只看得见最前面那个窗口，它占满整块；下面留给手机画的那一条
  function spots(d) {
    const s = tallSize(), b = s.h - 104 * s.w / W(), i = d.on.at(-1); return i ? { [i]: [0, 0, Math.max(s.w, WINS[i]?.min || 0), b] } : {};
  }
  // 把窗口摆到一块屏幕上，手机的画面和右边的小 Mac 都用它
  function lay(n2, m, d) {
    const ws = $('.ws', n2), pos = m === 'tall' ? spots(d) : d.f, order = m === 'tall' ? d.on : d.z, top = order.at(-1);
    for (const w of $$('.mwin', ws)) if (!order.includes(w.dataset.w)) w.remove();
    order.forEach((id, i) => { let w = $('.w-' + id, ws); if (!w) ws.append(w = el(winHtml(id))); const r = pos[id]; w.style.cssText = rect(r || [10, 86, 500, 400]) + `z-index:${i + 1};` + (r ? '' : 'visibility:hidden;'); w.classList.toggle('dim', id !== top); });
    for (const a of $$('.mdock [data-app]', n2)) a.classList.toggle('hop', a.dataset.app === d.hop);
    const a = WINS[top]?.app || 'files', b = $('.mbar', n2); if (b.dataset.app !== a) b.replaceWith(el(menuBar(a, m === 'tall'))); $('.mbar', n2).style.visibility = m === 'tall' && top ? 'hidden' : '';  // 全屏的窗口上面没有菜单栏
  }
  function screen2(m, d) {
    const s = m === 'tall' ? tallSize() : { w: 1440, h: 900 }, n2 = el(`<div class="scr" style="width:${s.w}px;height:${s.h}px">${menuBar('files', m === 'tall')}<div class="ws"></div>${m === 'tall' ? '' : dockHtml(50)}</div>`); lay(n2, m, d); return n2;
  }
  const full = () => {
    if (view.m === 'whole') return { x: desk.x, y: desk.y, w: 1440 * desk.s, h: 900 * desk.s, r: desk.big ? 0 : 8 };
    const a = A[view.m], h = Math.min(a.h, a.w * V.h / V.w * eye.z), y = a.y + (a.h - h) / 2; if (view.m === 'tall') return { ...a, y, h };
    return { ...a, y, h: Math.max(90, Math.min(h, H() - Math.max(kb.y + 62, dk.r * (css('--bot') + 116)) - y)) };  // 键盘和按键条起来时，画面让到它们上面
  };

  /* ---------- 网络 ---------- */
  let n = 0, done = 0, lane = 0, wire = 0, lastAt = 0, next = 0, hold = 0, moving = 0, speed = 0, sharp = 0, dirty = false, cutAt = 0, stalled = false, back = false, lag = 0;
  const calmNet = () => { up.length = down.length = held.length = frames.length = 0; for (const t of taps.splice(0)) { clearTimeout(t.wait); t.r.remove(); } lane = wire = lastAt = next = hold = moving = speed = sharp = lag = 0; stalled = back = false; };
  function send(m) {
    const q = NET[net], t = now(), old = feel === 'now', scroll = m.kind === 'scroll'; m.t = t; m.n = ++n;
    if (!q) { if (old) held.push(m); return m; }
    let d = q.rtt / 2 * (1 + Math.random() * .15); const lost2 = Math.random() < q.loss;
    // 丢了一个：等一个来回才知道，再补一次。滚动走数据报，每次带的是总量，丢了有下一个
    if (lost2 && !old && scroll) return m; if (lost2) d += q.rtt * 1.1;
    m.at = t + d;
    // 现在滚动和点按排同一条队，前面的没到，后面的都等着
    if (old || !scroll) { m.at = Math.max(m.at, lane); lane = m.at; }
    let i = up.length; while (i && up[i - 1].at > m.at) i--; up.splice(i, 0, m); return m;
  }
  const winEl = id => $('.w-' + id, cam);
  function limits(id) { const w = winEl(id); if (!w) return { x: 0, y: 0, h: 1 }; const c = w.c ??= $('.wct', w), sc = c.parentNode; return { x: id === 'code' ? Math.max(0, c.scrollWidth - sc.clientWidth) : 0, y: Math.max(0, c.offsetHeight - sc.clientHeight), h: sc.clientHeight }; }
  // Mac 上这一点此刻是什么：按 Mac 自己滚到的位置算
  function under(m) {
    const w = winEl(m.w), c = w.c, sc = c.parentNode, b = c.getBoundingClientRect(), z = b.width / c.offsetWidth, s = S[m.w], inside = (e, o, x, y) => { const r = e.getBoundingClientRect(); return r.width && x >= (r.left - o.left) / z && x <= (r.right - o.left) / z && y >= (r.top - o.top) / z && y <= (r.bottom - o.top) / z; };
    if (s.ask) { const a = $('.wask', w), was = a.hidden; a.hidden = false; const hit = $$('button', a).find(e => inside(e, w.getBoundingClientRect(), m.vx, m.vy)); a.hidden = was; return hit; }
    return m.vy < sc.offsetTop ? null : $$('[data-act]', c).find(e => inside(e, b, m.vx - sc.offsetLeft + s.x, m.vy - sc.offsetTop + s.y));
  }
  function press(s, hit) {
    const a = hit?.dataset.act, i = +hit?.dataset.n; if (s.sel) s = { ...s, sel: null };
    if (a === 'line') return { ...s, at: i, tapped: s.tapped + 1 };
    if (a === 'field') return { ...s, at: 'q', tapped: s.tapped + 1 };
    if (s.at === 'q') s = { ...s, at: null };
    if (a === 'ship' && !s.sent.has(i)) { shipped.push(i); return { ...s, sent: new Set(s.sent).add(i) }; }
    if (a === 'todo') { const t = new Set(s.todo); t.delete(i) || t.add(i); return { ...s, todo: t }; }
    if (a === 'chip') return { ...s, chip: i, y: 0, jump: s.jump + 1 };
    if (a === 'ask') { asked = i; if (!i) return { ...s, ask: false }; const e = era; setTimeout(() => { if (e !== era) return; S.orders = { ...S.orders, load: false }; dirty = true; miniPaint('orders'); }, 1500); return { ...fresh('orders'), sent: s.sent, jump: s.jump + 1, tapped: s.tapped, load: true }; }
    return s;
  }
  function apply(m) {
    const s = S[m.w]; let t = s; done = Math.max(done, m.n);
    if (m.kind === 'front') D = raise(D, m.w);
    if (m.kind === 'move') D = { ...D, f: { ...D.f, [m.w]: [m.x, m.y, ...D.f[m.w].slice(2)] } };
    if (m.kind === 'open') { const e = era; D = { ...D, hop: m.app }; dirty = true; setTimeout(() => e === era && born(m.app), 620); return; }
    if (m.kind === 'scroll' && s && (m.jump ?? s.jump) === s.jump && !(m.abs && m.n < (s.sn || 0))) { const l = limits(m.w), x = clamp(m.abs ? m.x : s.x + m.dx, 0, l.x), y = clamp(m.abs ? m.y : s.y + m.dy, 0, l.y), at2 = now(); if (x === s.x && y === s.y) return; speed = Math.hypot(x - s.x, y - s.y) / Math.max(8, at2 - moving) * 1000; moving = at2; t = { ...s, x, y, t: m.t, sn: m.n }; }
    const behind = m.kind === 'tap' && view.m !== 'win' && frontOf(D) !== m.w; if (behind) D = raise(D, m.w);
    if (m.kind === 'tap' && !behind) { if (m.act !== undefined && !m.saw !== !s.ask) refused.add(m.n); else t = press(s, m.act === undefined ? under(m) : m.act); }
    if (m.kind === 'text') t = m.to === 'q' ? { ...s, q: m.v, y: 0, jump: s.q === m.v ? s.jump : s.jump + 1, at: 'q' } : { ...s, add: { ...s.add, [m.to]: m.v }, at: m.to };
    if (m.kind === 'sel') t = { ...s, sel: m.sel };
    if (s) { S[m.w] = t; miniPaint(m.w); } dirty = true; if (!s || behind || ['front', 'move'].includes(m.kind)) drawMini();
  }
  function capture(t) {
    if (t < next || t < hold) return; const q = NET[net], p = plan(); let soft = false, cost = p.kb;
    // 快速滚动时先送小一些的画面，一慢下来就送清楚的
    if (dirty) { dirty = false; soft = weak() && t - moving < 90 && (!fresh2() || speed > 90); if (weak() && fresh2() && !soft) cost = 60; sharp = soft ? t + (fresh2() ? 60 : 220) : 0; }
    else if (sharp && t > sharp) { sharp = 0; cost = 60; } else return;
    const ms = cost / q.mbps; wire = Math.max(wire, t) + ms;
    let at2 = wire + q.rtt / 2 * (1 + Math.random() * .1) + 9; if (Math.random() < q.loss * (feel === 'now' ? 2.4 : 1)) at2 += q.rtt;
    lastAt = at2 = Math.max(at2, lastAt); next = Math.max(t + 1000 / p.fps - 3, wire - ms);
    const s = {}; for (const id of view.m === 'whole' ? D.z : view.m === 'tall' ? D.on : [view.id]) s[id] = S[id];
    down.push({ at: at2, s, d: D, n: done, look, soft, kb: cost });
  }

  /* ---------- 手机这边 ---------- */
  const SORRY = '正在重连，请稍后再试', DRAG = .0022;      // 惯性每毫秒掉多少
  let cam, old, frame, V = { w: 1, h: 1 }, k = 1, R = { x: 0, y: 0, w: 1, h: 1, r: 0 }, waiting = false, ready, fling, aim, moved = '', again = 0, beat = 0, auto = false, draft = null, mine = null, look = 0;
  // eye：两指放大了几倍、露出的左上角在哪；vel：手指此刻的速度（点每毫秒）
  const eye = { z: 1, x: 0, y: 0 }, vel = { x: 0, y: 0, t: 0 };
  const cover = () => Math.max(0, kb.y + 62 * clamp(kb.y / 120)), vis = () => Math.min(R.h, H() - cover() - R.y);   // 键盘盖住多高、画面还露出多高
  const room = () => ({ x: Math.max(0, V.w * k - R.w), y: Math.max(0, V.h * k - vis()) });
  function place(r) {
    R = r; k = r.w / V.w * eye.z; const m = room(); eye.x = clamp(eye.x, 0, m.x); eye.y = clamp(eye.y, 0, m.y);
    frame.style.cssText = `width:${r.w}px;height:${r.h}px;transform:translate3d(${r.x}px,${r.y}px,0);border-radius:${r.r}px`; cam.style.transform = `translate3d(${-eye.x}px,${-eye.y}px,0) scale(${k})`;
    old.style.transform = `scale(${Math.max(r.w / old.w, r.h / old.h)})`;
  }
  function draw(id) { const w = winEl(id), s = shot[id]; if (!w || !s) return; if (!fresh2()) { paint(w, s); return veil(w, null); } const p = P[id]; paint(w, { ...s, x: p.x, y: p.y }); veil(w, K[id]); }
  // 滚到了还没送来的地方：先铺一层淡淡的行，画面到了再揭开
  function veil(w, s) {
    if (!w.v) { w.v = [el('<i class="miss"></i>'), el('<i class="miss"></i>')]; w.c.append(...w.v); }
    const [lo, hi] = s || [0, 1e5]; if (w.lo !== lo) { w.lo = lo; w.v[0].hidden = lo < 1; w.v[0].style.clipPath = `inset(0 0 calc(100% - ${lo}px) 0)`; } if (w.hi !== hi) { w.hi = hi; w.v[1].hidden = hi > 9e4; w.v[1].style.clipPath = `inset(${hi}px 0 0 0)`; }
  }

  // 手机看到的画面上，这一点是哪个窗口、窗口里的什么
  const holds = (r, x, y) => !!r && x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3], byFinger = () => view.m !== 'whole' || desk.mode === 1;
  const point = (x, y) => byFinger() ? [(x - R.x + eye.x) / k, (y - R.y + eye.y) / k] : [desk.px, desk.py];
  function winAt(X, Y) { if (view.m === 'win') return view.id; const pos = view.m === 'tall' ? spots(seen) : seen.f; return [...(view.m === 'tall' ? seen.on : seen.z)].reverse().find(i => holds(pos[i], X, Y)); }
  const nodeAt = (x, y) => { const p = phone.getBoundingClientRect(), z = p.width / W(); return document.elementsFromPoint(p.left + x * z, p.top + y * z).find(e => cam.contains(e)); };
  function hit(x, y, node) {
    const [X, Y] = point(x, y), id = winAt(X, Y); if (!byFinger()) { x = R.x + X * k; y = R.y + Y * k; node = nodeAt(x, y); }
    const f = !id ? [0, 0] : view.m === 'win' ? [0, 0] : view.m === 'tall' ? spots(seen)[id] : seen.f[id]; return { x, y, X, Y, id, node, vx: X - f[0], vy: Y - f[1] };
  }
  const front = () => view.m === 'win' ? view.id : frontOf(seen);      // 打的字、按的键给谁

  /* ---------- 滚动：手机上当场动 ---------- */
  let acc; const bouncing = () => springs.has('edgex') || springs.has('edgey');
  // 拉过头时越拉越紧，最多露出 90
  const stretch = (o, d) => d * (1 - 1 / (o * .55 / d + 1)), slack = (r, d) => d / .55 * (1 / (1 - Math.min(r / d, .97)) - 1);
  function tug(y, d, m) { const e = 90 / k, a = (y < 0 ? -slack(-y, e) : y > m ? m + slack(y - m, e) : y) + d; return a < 0 ? -stretch(-a, e) : a > m ? m + stretch(a - m, e) : a; }
  // 放大了，或者键盘挡着一截：手指先挪画面，到边了再滚里面的内容
  function peek(dx, dy) { if (view.m === 'whole') return [dx, dy]; const m = room(), x = clamp(eye.x + dx, 0, m.x), y = clamp(eye.y + dy, 0, m.y), rest = [dx - x + eye.x, dy - y + eye.y]; if (x !== eye.x || y !== eye.y) { eye.x = x; eye.y = y; place(R); } return rest; }
  function scrollBy(dx, dy) {
    if (waiting) return; [dx, dy] = peek(dx, dy); const id = aim; if (!id || !P[id] || (!dx && !dy)) return; dx /= k; dy /= k;
    if (!fresh2()) { acc ??= { w: id, dx: 0, dy: 0 }; acc.dx += dx; acc.dy += dy; return; }
    const p = P[id], l = limits(id), t = now(), q = Math.max(4, t - vel.t), a = q > 80 ? 1 : .5; if (!l.x) dx = 0;
    vel.x = lerp(vel.x, dx / q, a); vel.y = lerp(vel.y, dy / q, a); vel.t = t; p.x = tug(p.x, dx, l.x); p.y = tug(p.y, dy, l.y); moved = id; again = 0; draw(id);
  }
  // 告诉 Mac 滚到哪。画面回来要一个来回，所以报的是“那时候会滚到哪”；停下后报准确的位置，报三次，防丢
  function flush(t) {
    if (acc) { send({ kind: 'scroll', ...acc }); acc = null; } if (!moved || stalled || t < beat) return;
    const p = P[moved], l = limits(moved), ms = rtt() + 60, run = !fling && !bouncing() && t - vel.t < 50, v = fling || vel, on2 = x => fling ? x / DRAG * (1 - Math.exp(-DRAG * ms)) : run ? x * ms : 0;
    // 一次最多往前报半屏，前后两张画面才接得上
    const step = (a, b) => clamp(a, b - l.h * .45, b + l.h * .45), told = p.told || p; p.told = { x: step(clamp(p.x + on2(v.x), 0, l.x), told.x), y: step(clamp(p.y + on2(v.y), 0, l.y), told.y) };
    send({ kind: 'scroll', abs: true, w: moved, ...p.told, jump: p.jump }); const rest = !fling && !run && !bouncing(); again = rest ? again + 1 : 0; beat = t + (rest ? 60 : weak() ? 30 : 12); if (again > 2) moved = '';
  }
  function coast(dt) {
    const id = fling.id, p = P[id]; if (!p) return fling = null; const l = limits(id), f = Math.exp(-DRAG * dt); fling.x *= f; fling.y *= f;
    const [dx, dy] = peek(fling.x * dt * k, fling.y * dt * k); p.x += l.x ? dx / k : 0; p.y += dy / k; moved = id; again = 0; draw(id);
    if (p.y < 0 || p.y > l.y || p.x < 0 || p.x > l.x) { const v = fling; fling = null; settle(id, v); } else if (Math.hypot(fling.x, fling.y) < .014) fling = null;
  }
  // 拉过头了弹回来；甩到头时带着原来的速度冲出去一点再回来
  function settle(id, v) { const p = P[id], l = limits(id); if (p) for (const a of 'xy') { const to = clamp(p[a], 0, l[a]); if (p[a] !== to) spring('edge' + a, { from: p[a] - to, to: 0, v: v ? clamp(v[a] * 1000, -3600, 3600) : 0, response: .42, damping: 1, step: q => { p[a] = to + q; moved = id; again = 0; draw(id); } }); } }
  const calmEdge = () => { for (const a of ['edgex', 'edgey', 'eye']) springs.get(a)?.stop(); };
  const touch = {
    // 还看得出在动，这一下才算按停；只剩一点尾巴就当作点按，不能吃掉
    grab(x, y) {
      const p = P[aim], l = p && limits(aim), out = p ? Math.max(-p.y, p.y - l.y, -p.x, p.x - l.x) : 0, was = out > 3 || !!fling && Math.hypot(fling.x, fling.y) > .06; calmEdge(); if (out > 0 && !was) { p.x = clamp(p.x, 0, l.x); p.y = clamp(p.y, 0, l.y); draw(aim); }
      fling = null; vel.x = vel.y = 0; aim = winAt(...point(x, y)); return was;
    },
    drag(dx, dy) { scrollBy(-dx, -dy); },
    lift(vx, vy) { if (!fresh2() || !P[aim]) return; const p = P[aim], l = limits(aim), out = p.y < 0 || p.y > l.y || p.x < 0 || p.x > l.x; if (Math.hypot(vx, vy) > 80 && !out) fling = { id: aim, x: -vx / k / 1000, y: -vy / k / 1000 }; else settle(aim); },
  };

  /* ---------- 点按 ---------- */
  function ring(x, y) { const r = el('<i class="rg"></i>'); r.style.left = x + 'px'; r.style.top = y + 'px'; $('#wring').append(r); return r; }
  const bye = (r, how, wait = 0) => setTimeout(() => { r.classList.remove('pend'); r.classList.add(how); setTimeout(() => r.remove(), how === 'no' ? 400 : 220); }, wait);
  function tapAt(x, y, node) {
    if (waiting) return;
    if (view.m === 'whole' && desk.mode === 1) { const [X, Y] = point(x, y), [px, py] = [clamp(X, 0, 1438), clamp(Y, 0, 898)]; Object.assign(desk, { px, py }); if (!desk.big) { buzz(); return fit(true); } drawDesk(); }   // 直接触摸时，没放大先放大到这里
    const h = hit(x, y, node), icon = h.node?.closest?.('.mdock [data-app]')?.dataset.app, top = icon && [...seen.z].reverse().find(i => WINS[i]?.app === icon);
    if (view.m !== 'win' && h.Y < 30 && !stalled) { const p = phone.getBoundingClientRect(), z = p.width / W(); return appMenus(null, { at: { clientX: p.left + h.x * z, clientY: p.top + h.y * z } }); }
    const go = () => icon ? send(top ? { kind: 'front', w: top } : { kind: 'open', app: icon }) : fresh2() ? send({ kind: 'tap', w: h.id, saw: shot[h.id]?.ask, act: h.node?.closest?.('[data-act]') || null }) : send({ kind: 'tap', w: h.id, vx: h.vx, vy: h.vy });
    if (!fresh2()) { if (h.id || icon) go(); return; }
    buzz(); const r = ring(h.x, h.y); if (stalled) { bye(r, 'no', 120); return nudge(); } if (!h.id && !icon) return bye(r, 'ok', 180);
    const t = { r, t: now(), wait: setTimeout(() => r.classList.add('pend'), 250) }; taps.push(t); t.n = go().n;
  }
  // 按住：抬手时没动过是右键，动了就是拖
  function grip(x, y, node) {
    buzz(14); const h = hit(x, y, node), r = ring(h.x, h.y); r.classList.add('hold'); if (stalled) { bye(r, 'no', 160); nudge(); return { move() {}, end() {} }; }
    const line = h.node?.closest?.('[data-act=line]'), bar2 = view.m === 'whole' && h.id && h.vy < 50, f0 = seen.f[h.id]; let far = false, last, at2 = 0, to;
    return {
      move(a, b) {
        if (!far && Math.hypot(a - x, b - y) < 8) return; if (!far && bar2 && frontOf(seen) !== h.id) send({ kind: 'front', w: h.id }); far = true; r.style.left = h.x + a - x + 'px'; r.style.top = h.y + b - y + 'px';
        const X = h.X + (a - x) / k, Y = h.Y + (b - y) / k; if (view.m === 'whole') { desk.px = clamp(X, 0, 1438); desk.py = clamp(Y, 0, 898); drawDesk(); }
        if (bar2) { to = { kind: 'move', w: h.id, x: Math.round(clamp(f0[0] + X - h.X, 60 - f0[2], 1400)), y: Math.round(clamp(f0[1] + Y - h.Y, 30, 860)) }; if (now() - at2 > 24) { at2 = now(); send(to); } }
        else if (line) { const l = nodeAt(h.x + a - x, h.y + b - y)?.closest?.('[data-act=line]'); if (l && l !== last) { last = l; send({ kind: 'sel', w: h.id, sel: [+line.dataset.n, +l.dataset.n] }); } }
      },
      end(off2) { bye(r, 'ok'); if (off2) return; if (!far) ctx(h); else if (to) send({ ...to }); },
    };
  }
  const RIGHT = { web: ['后退', '重新载入', '-', '拷贝', '在新标签页打开', '-', '检查'], code: ['转到定义', '查找所有引用', '重新命名', '-', '剪切', '拷贝', '粘贴'], notes: ['剪切', '拷贝', '粘贴', '-', '查询', '共享…'], files: ['打开', '显示简介', '重新命名', '-', '拷贝', '!移到废纸篓'], cal: ['新建日程', '前往今天', '-', '显示简介'] };
  function ctx(h) {
    const list = h.id ? RIGHT[WINS[h.id].app] || ['拷贝', '粘贴'] : ['新建文件夹', '更换墙纸…', '-', '显示选项'], p = phone.getBoundingClientRect(), z = p.width / W();
    menu(null, list.map(l => l === '-' ? l : { label: l.replace('!', ''), red: l[0] === '!', go: () => tip('check', `Mac 上点了“${l.replace('!', '')}”`) }), { at: { clientX: p.left + h.x * z, clientY: p.top + h.y * z } }); $$('#menu .mi').forEach(m => m.firstElementChild.remove());
  }

  /* ---------- 画面到了 ---------- */
  function arrive(f, t) {
    frames.push({ t, kb: f.kb }); const same = f.look === look, typing2 = kb.on?.id === 'dtext';
    if (same) {
      frame.classList.toggle('soft', f.soft);
      if (f.d !== seen) { const was = seen; seen = f.d; if (view.m !== 'win') lay(cam, view.m, seen); if (view.m === 'tall') { view.id = frontOf(seen) || view.id; if (mine === view.id) mine = null; if (WINS[view.soon] && seen.on.includes(view.soon)) view.soon = ''; tray(); } if (was.locked !== seen.locked) locked(seen.locked); }
      if (stalled && fresh2()) { stalled = false; frame.classList.remove('dead'); lost(''); head(); if (back) tip('check', '已重新连接'); back = false; }
    }
    for (const id in f.s) {
      const s = f.s[id], was = shot[id]; shot[id] = s; const w = same && winEl(id); if (!w) continue; const p = P[id] ??= { x: s.x, y: s.y, jump: s.jump }, c = w.c ??= $('.wct', w), hi = s.y + c.parentNode.clientHeight, had = K[id];
      if (p.jump !== s.jump) { calmEdge(); Object.assign(p, { x: s.x, y: s.y, jump: s.jump, told: null }); fling = null; K[id] = [s.y, hi]; }
      // 接得上就拼起来；接不上时，留着手机正在看的那一截
      else if (had && s.y <= had[1] && hi >= had[0]) K[id] = [Math.min(s.y, had[0]), Math.max(hi, had[1])]; else if (!had || !(p.y >= had[0] - 1 && p.y < had[1])) K[id] = [s.y, hi];
      if (s.t && s.t !== was?.t) lag = t - s.t; draw(id);
      if (!fresh2() || !was || id !== front()) continue;
      if (s.tapped !== was.tapped && s.at != null) { const kept = draft?.n === Infinity && draft.id === id && draft.at === s.at; auto = true; $('#dtext').value = kept ? draft.v : textOf(s); focusInput($('#dtext'), s.at === 'q' ? '搜索' : '换行'); if (kept) resend(); }
      else if (auto && was.at != null && s.at == null) { auto = false; hideKb(); }
      if (typing2 && (s.at !== was.at || s.add !== was.add)) follow();
    }
    while (taps.length && taps[0].n <= f.n) { const p = taps.shift(), took = t - p.t; clearTimeout(p.wait); if (refused.delete(p.n)) { bye(p.r, 'no'); buzz(14); tip('reload', '画面刚变过，再点一次'); } else bye(p.r, 'ok', Math.max(0, 170 - took)); }
    if (draft && !draft.n) resend(); else if (draft && f.n >= draft.n) { draft = null; cap(''); }
    if (same && waiting) { waiting = false; cam.parentNode.classList.remove('pend'); } if (same) { if (view.m === 'win') view.known.add(view.id); ready?.(); ready = null; }
  }

  /* ---------- 打字：没确认的字先放在键盘上面 ---------- */
  let capTimer, capAt = 0;
  function cap(text, note = '') {
    const c = $('#wcap'); clearTimeout(capTimer); if (!c) return; if (!text) { capAt = 0; return c.classList.remove('on'); }
    $('b', c).textContent = text; $('i', c).textContent = note; c.classList.toggle('kept', !!note); if (c.classList.contains('on')) return;
    capAt ||= now(); const show2 = () => c.classList.add('on'), left = 110 - (now() - capAt); note || left <= 0 ? show2() : capTimer = setTimeout(show2, left);
  }
  const tail = s => { const l = s.split('\n').at(-1); return !s ? '⌫' : !l ? '⏎' : l.length > 20 ? '…' + l.slice(-19) : l; };
  // 每次送的是这一处打过的全部字，所以丢了、断了都能原样再送一遍
  function typing() {
    const id = front(), s = shot[id], f = $('#dtext'); if (!s) return; const at2 = fresh2() ? s.at : S[id].at; if (at2 == null) { f.value = ''; if (fresh2()) tip('keyboard', '先点一下要打字的地方'); return; }
    if (at2 === 'q' && f.value.includes('\n')) f.value = f.value.replace(/\n/g, ''); const v = f.value; if (stalled && fresh2()) { draft = { id, at: at2, v, n: 0 }; return cap(tail(v), '连上后送出'); }
    const m = send({ kind: 'text', w: id, to: at2, v }); if (fresh2()) { draft = { id, at: at2, v, n: m.n }; cap(tail(v)); }
  }
  function resend() { const { id, at: a, v } = draft; if (shot[id]?.at !== a) { cap(tail(v), '点一下输入框再送出'); draft.n = Infinity; return; } draft.n = send({ kind: 'text', w: id, to: a, v }).n; cap(tail(v)); }
  // 光标在画面里多高的地方；画面要抬多高，它才不被键盘挡住
  function caretAt() { const id = front(), w = id && winEl(id), s = shot[id], e = w && s?.at != null && $(s.at === 'q' ? '.sf' : '.cr2', w); if (!e) return null; const a = e.getBoundingClientRect(), b = cam.getBoundingClientRect(), z = b.width / V.w; return { y: (a.top - b.top) / z, h: a.height / z }; }
  function lift() { const c = cover() && caretAt(); if (!c) return Math.min(eye.y, room().y); const bottom = (c.y + c.h) * k + 58 - vis(); return clamp(clamp(eye.y, bottom, Math.max(bottom, c.y * k - 18)), 0, room().y); }
  function follow() { if (springs.has('kb') || view.m === 'whole') return; const y = lift(); if (Math.abs(y - eye.y) > 1) spring('eye', { from: eye.y, to: y, response: .34, damping: 1, step: q => { eye.y = q; place(R); } }); }

  /* ---------- 断线 ---------- */
  function lost(html, card) { const l = $('#wlost'); if (!l) return; if (html) $('.glass', l).innerHTML = html; l.classList.toggle('card', !!card); l.classList.toggle('on', !!html); }
  function nudge() { const l = $('#wlost'); l.classList.remove('nudge'); void l.offsetWidth; l.classList.add('nudge'); buzz(14); }
  let tipTimer; function tip(icon, text) { const t = $('#wtip'); if (!t) return; clearTimeout(tipTimer); t.innerHTML = svg(icon, 2) + text; t.classList.add('on'); tipTimer = setTimeout(() => t.classList.remove('on'), 2400); }
  // 手动再连一次：转一下，还不行就直说
  function retry() { const b = $('#wlost button'); if (!b || b.disabled) return; buzz(); b.disabled = true; b.innerHTML = '<u></u>'; setTimeout(() => { if (!b.isConnected) return; b.disabled = false; b.textContent = '重试'; if (net === 'off') { stall.say = now(); $('#wlost small').textContent = '还是连不上，会接着试'; nudge(); } }, 800); }
  function stall(t) {
    const gone = t - cutAt; if (!fresh2()) { if (gone > 6500 && !stalled) { stalled = true; head(); lost('<b>连接断开，正在重连…</b>', true); } return; }
    if (gone < 1000) return;
    if (!stalled) {
      stalled = true; stall.say = 0; head(); frame.classList.add('dead'); lost('<span><b>画面停住了</b><small></small></span><button>重试</button>'); $('#wlost button').onclick = retry; const gone2 = taps.splice(0); for (const p of gone2) { clearTimeout(p.wait); bye(p.r, 'no'); }
      if (gone2.length) tip('x', '刚才的点按没有送到'); if (draft) { draft.n = 0; cap(tail(draft.v), '连上后送出'); }
    }
    const s = Math.floor(gone / 1000); if (stall.s !== s && t - stall.say > 1800) { stall.s = s; $('#wlost small').textContent = `停在 ${s} 秒前，正在重连`; }
  }
  let burst = 0;
  function setNet(v, by = 'me') {
    netBy = by; if (v === net) return; const was = net, t = now(); net = v; seg('net', v);
    if (v === 'off') { cutAt = t; stall.s = -1; const lostUp = up.splice(0); down.length = 0; if (!fresh2()) held.push(...lostUp); }
    else if (was === 'off') {
      lane = wire = lastAt = next = 0; dirty = true; const q = NET[v];
      if (!fresh2()) { const wait = stalled ? 480 : q.rtt; held.forEach((m, i) => up.push({ ...m, at: t + wait + i * 40 })); burst = held.filter(m => m.kind === 'tap').length; held.length = 0; if (stalled) setTimeout(() => { stalled = false; lost(''); head(); }, 420); }
      // 等新画面真的到了，才说连上了
      else { hold = t + (stalled ? q.rtt * 2 + 220 : q.rtt / 2); back = stalled; if (P[view.id]) { moved = view.id; again = 0; } if (!stalled && draft) resend(); }
    }
    head(); drawPickHead();
  }

  let on = false, last = 0, meterAt = 0;
  function loop(t) {
    if ($('#win').hidden) { on = false; return; } requestAnimationFrame(loop); const dt = Math.min(40, t - last); last = t; t = now();
    if (fling) coast(dt); if (acc || moved) flush(t); while (up.length && up[0].at <= t) apply(up.shift());
    if (NET[net]) capture(t); else stall(t); while (down.length && down[0].at <= t) arrive(down.shift(), t); if (t > meterAt) { meterAt = t + 220; meter(t); }
  }
  const wake = () => { if (!on) { on = true; last = now(); requestAnimationFrame(loop); } };

  /* ---------- 选择窗口 ---------- */
  const cut = (html, w0, h0, bw, bh, r) => { const z = Math.min(bw / w0, bh / h0), w = w0 * z, h = h0 * z; return `<div class="cut" inert style="left:${(bw - w) / 2}px;top:${(bh - h) / 2}px;width:${w}px;height:${h}px;border-radius:${r}px"><div style="position:absolute;width:${w0}px;height:${h0}px;transform:scale(${z});transform-origin:0 0">${html}</div></div>`; };
  const route = () => net === 'off' ? '断开了，正在重连' : weak() ? '网络较弱 · 180 ms' : view.h.route, hears = q => s => !q || s.toLowerCase().includes(q);
  // 铺满手机时搬过去的窗口：正在用的这个，和上一个
  const onPhone = (d, id) => { const prev = d.on.length ? null : d.z.filter(i => i !== id).at(-1); return raise(prev ? raise(d, prev, 'tall') : d, id, 'tall'); };
  let query = '';
  function drawPick(slow) {
    areas(); const c = (W() - 50) / 2, ok = hears(query), list = $('#pick .scroll'), t = tallSize(); view.order = [...view.order, ...[...D.z].reverse().filter(i => !view.order.includes(i))].filter(i => WINS[i]);
    const wins = view.order.filter(i => ok(WINS[i].title + APPS[WINS[i].app].name)), apps = SHUT.filter(i => !Object.values(WINS).some(w => w.app === i) && ok(APPS[i].name)), sel = m => view.last === m ? ' on' : '';
    const whole = (m, name, small, pic) => `<div class="tl sc2${sel(m)}" role="button" tabindex="0" data-m="${m}"><div class="pc">${pic}</div><span><b>${name}</b><small>${small}</small></span></div>`;
    const card2 = i => { const [, , w, h] = WINS[i].f; return `<div class="tl${sel('win:' + i)}" role="button" tabindex="0" data-m="win" data-id="${i}"><div class="pc">${cut(winHtml(i, rect([0, 0, w, h])), w, h, c, 118, 11)}</div><div class="cp">${aic(WINS[i].app, 26)}<span><b>${WINS[i].title}</b><small>${APPS[WINS[i].app].name}</small></span></div></div>`; };
    list.innerHTML = `${query ? '' : `<div class="g2">${whole('tall', '铺满手机', '字够大', cut(screen2('tall', onPhone({ ...D, on: [] }, view.id)).outerHTML, t.w, t.h, 44, 72, 7))}${whole('whole', '整个桌面', '原来的比例', cut(screen2('whole', D).outerHTML, 1440, 900, 78, 72, 6))}</div>`}${wins.length ? `<h3>打开的窗口</h3><div class="g2">${wins.map(card2).join('')}</div>` : ''}${apps.length ? `<h3>其他应用</h3><div class="g4">${apps.map(i => `<button class="ap2" data-app="${i}">${aic(i, 58)}${APPS[i].name}</button>`).join('')}</div>` : ''}${wins.length + apps.length ? '' : `<p class="nope">没有找到“${esc(query)}”</p>`}`;
    for (const w of $$('.mwin', list)) paint(w, S[w.dataset.w]);
    if (slow) $$('.tl', list).forEach((b, i) => { b.classList.add('pend'); setTimeout(() => net !== 'off' && b.classList.remove('pend'), weak() ? 260 + i * 190 : 30 + i * 22); });
  }
  const drawPickHead = () => { const h = $('#pick .mid small'); if (h) h.textContent = route(); };
  function showPick(h, still) {
    if (bar.open) search(false, true); else hideKb(); view.h = h; query = ''; view.order = [view.id, ...[...D.z].reverse().filter(i => i !== view.id)];
    $('#pick').innerHTML = `<div class="scroll"></div><div class="edge top"><i></i><i></i><i></i></div><div class="edge bottom"><i></i><i></i><i></i></div><header class="float"><button class="glass round back" aria-label="关闭">${svg('x', 2.1)}</button><div class="mid"><b>${h.name}</b><small></small></div><button class="glass round more" aria-label="更多">${svg('dots')}</button></header><label class="glass" id="pfind">${svg('search', 2)}<input inputmode="none" autocomplete="off" placeholder="搜索窗口和应用" aria-label="搜索窗口和应用"></label>`;
    drawPick(!still || weak()); drawPickHead(); const f = $('#pfind input'), away = () => { finish?.(); token++; };
    $('#pick .back').onclick = () => { away(); pop(); }; $('#pick .more').onclick = e => menu(e.currentTarget, [{ icon: 'signal', label: '连接详情', go: openLink }, { icon: 'lock', label: '锁定屏幕', go: () => { D = { ...D, locked: true }; drawMini(); notice('已锁定 ' + h.name); } }]);
    f.onfocus = () => { $('#pfind').classList.add('on'); showKb(f, '搜索'); }; f.onblur = () => setTimeout(() => { if (kb.on !== f) $('#pfind').classList.remove('on'); }, 30); f.oninput = () => { query = f.value.trim().toLowerCase(); drawPick(); }; f.__go = () => { const b = $('#pick .tl,#pick .ap2'); hideKb(); b?.click(); };
    const s = $('#pick .scroll'); s.onkeydown = e => { if (e.key === 'Enter' && e.target.matches('.tl')) e.target.click(); };
    s.onclick = e => { const b = e.target.closest('.tl'), a = e.target.closest('.ap2'); if (b) { finish?.(); enter(b.dataset.m, b.dataset.id || view.id, $('.cut', b)); } else if (a) { finish?.(); launch(a); } };
    if (still) { layers.push('pick'); $('#pick').hidden = false; drawNav(1); bright(); } else push('pick');
  }
  // 还没打开的应用：图标跳着等，窗口出来就进去。这期间去了别处，就只打开，不抢屏幕
  function launch(a) {
    if (net === 'off') return notice(SORRY); const id = a.dataset.app, my = ++token, e = era; if (a.classList.contains('hop')) return; hideKb(); a.classList.add('hop'); buzz();
    setTimeout(() => { if (e !== era) return; born(id); if (layers.at(-1) !== 'pick') return; if (my === token && a.isConnected && net !== 'off') enter('win', id, $('.aic', a)); else drawPick(); }, 760 + rtt());
  }

  /* ---------- 进去、出来、换一个 ---------- */
  let from = null, off = null, zoomP = 0, lit = 0, token = 0, finish = null;
  const mix = (a, b, p) => ({ x: lerp(a.x, b.x, p), y: lerp(a.y, b.y, p), w: Math.max(12, lerp(a.w, b.w, p)), h: Math.max(12, lerp(a.h, b.h, p)), r: lerp(a.r, b.r, clamp(p)) });
  // 先收掉这一页的按钮，再露出下面那一页的标题，两行标题不叠在一起
  function drawLit(c) {
    lit = c; $('#wback').style.opacity = clamp(c * 1.35); for (const s of ['.float', '#deskbar', '#wtray']) $('#win ' + s).style.opacity = clamp((c - .58) / .42);
    const q = clamp(c), s = $('#pick .scroll'); if (!s) return; s.style.transform = q ? `scale(${lerp(1, .93, q)})` : ''; s.style.opacity = q ? 1 - q * .6 : ''; for (const e of ['.float', '#pfind']) $('#pick ' + e).style.opacity = q ? clamp((.45 - q) / .45) : '';
  }
  const haze = p => { old.style.filter = p < 1 ? `blur(${9 * clamp(p)}px)` : ''; };
  function grow(p) { zoomP = p; place(mix(from, full(), p)); haze(p); drawLit(p); }
  const morph = a => spring('morph', { from: 0, to: 1, response: .4, damping: .9, step: p => place(mix(a, full(), p)), done: () => place(full()) });
  // 换一幅画面：先铺它原来的样子，第一帧到了再揭开；这次看过的窗口，手机还留着上一幅，直接用
  function build(m, id, keep) {
    look++; calmEdge(); Object.assign(view, { m, id, last: m === 'win' ? 'win:' + id : m }); areas(); Object.assign(eye, { z: 1, x: 0, y: 0 }); fling = null; moved = ''; aim = id; mine = draft = null;
    if (m === 'win') { view.fit.add(id); if (!view.open.includes(id)) view.open.push(id); D = raise(D, id, m); } else if (m === 'tall') D = onPhone(D, id); seen = D;
    const known = m === 'win' && view.known.has(id), leaf = el(`<div class="leaf${known ? '' : ' pend'}"><div class="pic"></div><div class="old"></div></div>`); V = m === 'win' ? fitted(id) : m === 'tall' ? tallSize() : { w: 1440, h: 900 }; cam = leaf.firstChild; old = leaf.lastChild;
    cam.style.width = V.w + 'px'; cam.style.height = V.h + 'px'; [old.w, old.h] = m === 'win' ? WINS[id].f.slice(2) : [V.w, V.h]; old.style.width = old.w + 'px'; old.style.height = old.h + 'px';
    if (m === 'win') { cam.innerHTML = winHtml(id, rect([0, 0, V.w, V.h])); old.innerHTML = winHtml(id, rect([0, 0, old.w, old.h])); } else { cam.append(screen2(m, D)); old.append(screen2(m, D)); }
    keep ? frame.append(leaf) : frame.replaceChildren(leaf); for (const w of $$('.mwin', old)) paint(w, S[w.dataset.w]);
    for (const w of $$('.mwin', cam)) { const i = w.dataset.w; if (known) { draw(i); continue; } shot[i] = S[i]; P[i] = { x: S[i].x, y: S[i].y, jump: S[i].jump }; K[i] = null; paint(w, S[i]); }
    waiting = !known; dirty = true; ready = null; hold = now() + rtt() / 2 + (known || m === 'whole' ? 0 : 150); setTimeout(drawMini, rtt() / 2); $('#win').dataset.m = m; head(); m === 'tall' ? tray() : dock(); locked(D.locked); aim = front();
  }
  function enter(m, id, node) {
    if (net === 'off') return notice(SORRY); finish?.(); token++; hideKb(); buzz(); const b = box(node); from = { ...b, r: parseFloat(getComputedStyle(node).borderRadius) || 11 }; calmNet(); view.fit.clear(); view.known.clear(); zoomP = 0; frameUi(); $('#win').hidden = false;
    if (m === 'whole') Object.assign(desk, { mw: 1440, mh: 900, tall: false, mode: 0, px: 420, py: 330, big: false }); build(m, id); if (m === 'whole') fit(false, true); layers.push('win'); bright(); off = node.closest('.tl'); if (off) node.style.visibility = 'hidden';
    grow(0); wake(); spring('open', { from: 0, to: 1, response: .44, damping: .84, step: grow, done: () => grow(1) }); return new Promise(ok => { ready = ok; });
  }
  // 往回滑：窗口跟着手指走，绕着按住的那一点缩小
  const swipe = {
    grab(x, y) { for (const s of ['open', 'morph', 'desk']) springs.get(s)?.stop(); Object.assign(this, { x, y, b: full() }); },
    move(dx, dy) { const b = this.b, t = clamp(dx / W()), s = lerp(1, .65, t); zoomP = .999; place({ x: this.x + dx - (this.x - b.x) * s, y: this.y + dy * .9 - (this.y - b.y) * s, w: b.w * s, h: b.h * s, r: lerp(b.r, 26, clamp(t * 4)) }); drawLit(1 - clamp(t / .62)); },
    end(dx, vx) { if (dx + vx * .2 > W() * .3) return leave(); const a = { ...R }, c = lit; spring('open', { from: 0, to: 1, response: .36, damping: .88, step: p => { place(mix(a, full(), p)); drawLit(lerp(c, 1, clamp(p))); }, done: () => { zoomP = 1; place(full()); drawLit(1); } }); },
  };
  // 滚到那张缩略图不被标题和搜索框挡住的地方
  function clearOf(n2) { const s = $('#pick .scroll'), b = box(n2), top = css('--top') + 66, bot = H() - css('--bot') - 66; if (b.y < top) s.scrollTop -= top - b.y; else if (b.y + b.h > bot) s.scrollTop += b.y + b.h - bot; }
  function leave() {
    if (layers.at(-1) !== 'win' || finish) return; const my = ++token; take++; hideKb(); linkTo(0); closeMenu(true); for (const s of ['open', 'morph', 'desk']) springs.get(s)?.stop(); calmEdge(); fling = null; lost(''); cap(''); dk.on = false; rowTo(); const a = { ...R }, c = lit;
    // 晚半个来回，Mac 才把窗口还原
    setTimeout(() => { if (my !== token) return; view.fit.clear(); D = { ...D, on: [] }; drawMini(); }, rtt() / 2 + 30);
    const s = $('#pick .scroll'), y = s.scrollTop; s.style.transform = ''; drawPick(); s.scrollTop = y; off = $(view.m === 'win' ? `#pick .tl[data-id="${view.id}"]` : `#pick .tl[data-m="${view.m}"]`); from = { x: W() / 2 - 30, y: H() - 90, w: 60, h: 60, r: 14 };
    if (off) { clearOf(off); const n2 = $('.cut', off); from = { ...box(n2), r: parseFloat(n2.style.borderRadius) || 11 }; n2.style.visibility = 'hidden'; }
    drawLit(c); if (view.m !== 'whole') { if (view.m === 'tall') lay(old, 'tall', D); for (const w of $$('.mwin', old)) paint(w, S[w.dataset.w]); cam.parentNode.classList.add('pend'); } $('#win').style.pointerEvents = 'none';
    finish = () => { finish = null; springs.get('open')?.stop(); zoomP = 0; const w = $('#win'), i = layers.indexOf('win'); w.hidden = true; w.style.pointerEvents = ''; if (i > 0) layers.splice(i, 1); if (off) $('.cut', off).style.visibility = ''; drawLit(0); bright(); drawMini(); };
    spring('open', { from: 0, to: 1, response: .4, damping: .92, step: p => { zoomP = 1 - p; place(mix(a, from, p)); haze(1 - p); drawLit(c * (1 - clamp(p))); }, done: () => finish?.() });
  }
  function swap(id) {
    if (id === view.id && view.m === 'win') return; if (net === 'off') return notice(SORRY); token++; hideKb(); cap(''); if (view.m === 'tall') { if (id !== frontOf(seen)) { mine = id; tray(); send({ kind: 'front', w: id }); } return; }
    const f = seen.f[id], a = view.m === 'whole' ? { x: R.x + f[0] * k, y: R.y + f[1] * k, w: f[2] * k, h: f[3] * k, r: 8 } : { ...R }, was = view.m === 'win' && cam.parentNode, prev = view.id; build('win', id, !!was); place(full());
    if (was) { const d = view.open.indexOf(id) > view.open.indexOf(prev) ? 1 : -1, o = { duration: calm.matches ? 0 : 360, easing: 'cubic-bezier(.2,.85,.25,1)' }; cam.parentNode.animate([{ transform: `translateX(${d * 100}%)` }, { transform: 'none' }], o); was.animate([{ transform: 'none', opacity: 1 }, { transform: `translateX(${-d * 40}%)`, opacity: .4 }], o).onfinish = () => was.remove(); }
    morph(a); return new Promise(ok => { ready = ok; });
  }
  const redo = () => { const a = { ...R }; view.known.delete(view.id); build(view.m, view.id); morph(a); };
  function tallTo(w) { if (T.w === w) return; T.w = w; redo(); }
  function sizeTo(v) { if (own(view.id) === v) return; v ? view.own.add(view.id) : view.own.delete(view.id); redo(); }
  function gone2(id) { D = { ...D, z: D.z.filter(i => i !== id), on: D.on.filter(i => i !== id) }; for (const s of [view.fit, view.known, view.own]) s.delete(id); view.open = view.open.filter(i => i !== id); view.order = view.order.filter(i => i !== id); }
  function shutWin() {
    const id = front(), t = WINS[id]?.title; if (!t) return; if (net === 'off') return notice(SORRY); const end = () => { gone2(id); view.id = frontOf(D, 'whole') || Object.keys(WINS).find(i => i !== id); for (const o of [WINS, S, shot, P, K]) delete o[id]; view.last = view.m === 'win' ? 'win:' + view.id : view.m; dirty = true; drawMini(); };
    if (view.m !== 'win') { seen = D = { ...D }; setTimeout(() => { end(); tip('check', `已关闭“${t}”`); }, rtt() / 2); return; } leave(); setTimeout(() => { finish?.(); end(); drawPick(); notice(`已关闭“${t}”`); }, 460);
  }

  /* ---------- 页面上的控件 ---------- */
  // 同一个应用开着几个窗口时，图标角上写标题的第一个字
  const ic2 = (id, z) => `<span class="ic2">${aic(WINS[id].app, z)}${seen.z.filter(i => WINS[i]?.app === WINS[id].app).length > 1 ? `<em>${WINS[id].title[0]}</em>` : ''}</span>`;
  function frameUi() {
    const d = $('#win'); d.style.cssText = ''; d.innerHTML = `<div id="wback"></div><div id="wview"></div><div id="wring"></div><div id="wptr">${svg('cursor', 1.2)}</div><div id="wfade"></div>
    <div id="wlock"><div>${svg('lock', 1.6)}<b>Mac 锁屏了</b><p>在电脑上解锁后，画面会自己回来。<br>终端不受影响，可以接着用。</p><button>去终端</button></div></div>
    <header class="float"><button class="glass round back" aria-label="返回">${svg('left', 2.3)}</button><button class="mid" id="wtitle"></button><button class="glass round more" aria-label="更多">${svg('dots')}</button></header>
    <div id="deskbar"><div class="glass" id="wdock"></div><button class="glass round add" aria-label="打开别的窗口">${svg('plus', 2)}</button><div class="glass two only-whole"><i></i><button aria-label="触控板">${svg('cursor', 1.7)}</button><button aria-label="直接触摸">${svg('hand', 1.6)}</button></div><span class="grow"></span><button class="glass round z only-whole" aria-label="缩放">${svg('zoom', 1.9)}</button><button class="glass round ctl" aria-label="控制键">${svg('cmd', 1.7)}</button><button class="glass round kbd" aria-label="键盘">${svg('keyboard', 1.6)}</button></div>
    <div id="wtray" class="glass"><button class="out" aria-label="离开">${svg('left', 2.3)}</button><div class="reel2"></div><hr><button class="kbd" aria-label="键盘">${svg('keyboard', 1.6)}</button><button class="kmore" aria-label="更多">${svg('dots')}</button></div>
    <textarea id="dtext" rows="1" inputmode="none" autocomplete="off" style="position:absolute;opacity:0;pointer-events:none" aria-label="打字给电脑"></textarea><div id="wcap" class="glass"><u></u><b></b><i></i></div>
    <div id="dkeys"><div class="glass kgrp mods">${MODS.map(m => `<button data-m="${m[0]}" aria-label="${m[2]}">${m[1]}</button>`).join('')}</div><div class="glass kgrp mid"><div class="slide"></div></div><div class="glass kgrp"><button class="stick" aria-label="方向摇杆">${$('#stick').innerHTML}</button><button class="dkb" aria-label="键盘">${svg('keyboard', 1.6)}</button></div></div><div id="combo" class="glass"></div>
    <div id="wlost"><div class="glass"></div></div><div id="wtip" class="glass"></div>`;
    frame = $('#wview'); const keys = () => kb.on ? hideKb() : focusInput($('#dtext')); deskKeys(d); $('#dtext').oninput = typing; for (const s of ['.back', '.add', '.out']) $(s, d).onclick = leave; $$('.kbd', d).forEach(b => b.onclick = keys); $('.ctl', d).onclick = ctl; $('.z', d).onclick = () => { buzz(); fit(!desk.big); };
    $('#wtitle').onclick = e => titleMenu(e.currentTarget); for (const s of ['.more', '.kmore']) $(s, d).onclick = e => moreMenu(e.currentTarget); $$('.two button', d).forEach((b, i) => b.onclick = () => { desk.mode = i; $('.two i', d).style.transform = `translateX(${i * 46}px)`; buzz(); });
    $('#wdock').onclick = e => { const b = e.target.closest('button'); if (b) { buzz(); swap(b.dataset.id); } }; $('#wtray .reel2').onclick = e => { const b = e.target.closest('button'); if (!b) return; buzz(); b.dataset.id ? swap(b.dataset.id) : openMenu(b); }; $('#wlock button').onclick = () => { leave(); setTimeout(() => { finish?.(); if (layers.at(-1) === 'pick') pop(); }, 420); };
  }
  function ctl() { dk.on = !dk.on; buzz(); $('#deskbar .ctl').classList.toggle('lit2', dk.on); rowTo(); }
  function locked(yes) { const l = $('#wlock'); if (!l) return; if (yes && !l.classList.contains('on')) { hideKb(); closeMenu(true); fling = null; } l.classList.toggle('on', !!yes); }
  function head() { const t = $('#wtitle'); if (!t) return; const w = WINS[view.id], one = view.m === 'win' && w; t.innerHTML = `${one ? aic(w.app, 30) : ''}<span><b><span>${one ? w.title : view.h.name}</span>${svg('down', 2.4)}</b><small>${stalled ? (fresh2() ? '断开了' : '正在重连') : !fresh2() && net === 'off' ? view.h.route : route()}</small></span>`; }
  function dock() {
    const n2 = $('#wdock'), l = view.open.filter(i => WINS[i]), i = l.indexOf(view.id); n2.innerHTML = `<i class="blob" style="transform:translateX(${Math.max(0, i) * 44}px)"></i>${l.map(j => `<button data-id="${j}" aria-label="${WINS[j].title}" aria-pressed="${j === view.id}">${ic2(j, 28)}</button>`).join('')}`; n2.scrollLeft = i * 44 - 60;
  }
  // 铺满手机时底下那一条：所有窗口的图标，手机屏上有的带一点
  function tray() {
    const n2 = $('#wtray .reel2'); if (!n2) return; const top = mine || frontOf(seen, 'tall'), l = Object.keys(WINS).filter(i => seen.z.includes(i)), x = n2.scrollLeft, soon = view.soon && !l.includes(view.soon) ? view.soon : '';
    n2.innerHTML = l.map(i => `<button data-id="${i}" class="${i === top ? 'on' : ''}${seen.on.slice(-2).includes(i) ? ' dot' : ''}" aria-label="${WINS[i].title}">${ic2(i, 34)}</button>`).join('') + (soon ? `<span class="hop">${aic(soon, 34)}</span>` : '') + `<button class="plus2" aria-label="打开别的应用">${svg('plus', 2)}</button>`;
    n2.scrollLeft = x; const b = $('.on', n2); if (b) { const a = b.offsetLeft, w = n2.clientWidth; if (a < n2.scrollLeft) n2.scrollLeft = a - 8; else if (a + 46 > n2.scrollLeft + w) n2.scrollLeft = a + 54 - w; }
  }
  const openMenu = b => { const l = SHUT.filter(i => !Object.values(WINS).some(w => w.app === i)); menu(b, [{ head: '打开应用' }, ...l.map(i => ({ icon: APPS[i].icon, label: APPS[i].name, go: () => { if (stalled) return nudge(); view.soon = i; send({ kind: 'open', app: i }); tray(); $('#wtray .reel2').scrollLeft = 999; } }))], { up: true }); };
  function titleMenu(b) { menu(b, [{ head: '切换窗口' }, ...view.order.filter(i => seen.z.includes(i)).map(i => ({ icon: APPS[WINS[i].app].icon, label: WINS[i].title, check: view.m === 'win' && i === view.id, go: () => swap(i) })), '-', { icon: 'signal', label: '连接详情', go: openLink }], { left: true }); }
  function moreMenu(b) {
    const id = front(), w = WINS[id], bar2 = w && { icon: 'menubar', label: `${APPS[w.app].name}的菜单栏`, go: () => appMenus(b) }, link = { icon: 'signal', label: '连接详情', go: openLink };
    if (view.m === 'tall') return menu(b, [bar2, { icon: 'cmd', label: '控制键', check: dk.on, go: ctl }, '-', { head: '字的大小' }, { label: '字大一些', check: T.w === 520, go: () => tallTo(520) }, { label: '内容多一些', check: T.w === 585, go: () => tallTo(585) }, '-', link].filter(Boolean), { up: true });
    if (view.m === 'whole') { const i = winAt(desk.px, desk.py) || id; return menu(b, [WINS[i] && { icon: 'fitw', label: `只看“${WINS[i].title}”`, go: () => swap(i) }, '-', link, { icon: 'lock', label: '锁定屏幕', go: () => { D = { ...D, locked: true }; dirty = true; drawMini(); } }].filter(Boolean)); }
    menu(b, [bar2, '-', { head: '窗口大小' }, { label: '贴合手机', check: !own(id), go: () => sizeTo(false) }, { label: 'Mac 上的大小', check: own(id), go: () => sizeTo(true) }, '-', { icon: 'files', label: '粘贴手机剪贴板', go: () => notice('原型里不读剪贴板') }, { icon: 'x', label: '关闭这个窗口', red: true, go: shutWin }]);
  }
  // Mac 顶上的菜单栏，读出来放进手机自己的菜单
  const MENUS = { 文件: ['新建窗口 ⌘N', '打开… ⌘O', '-', '存储 ⌘S', '打印… ⌘P', '-', '关闭窗口 ⌘W'], 编辑: ['撤销 ⌘Z', '重做 ⇧⌘Z', '-', '剪切 ⌘X', '拷贝 ⌘C', '粘贴 ⌘V', '全选 ⌘A', '-', '查找… ⌘F'], 显示: ['重新载入 ⌘R', '-', '放大 ⌘+', '缩小 ⌘−', '实际大小 ⌘0', '-', '开发者工具 ⌥⌘I'], 窗口: ['最小化 ⌘M', '前置全部窗口', '-', '订单', '部署记录'], 帮助: ['搜索帮助'] };
  function appMenus(b, o = {}) { const a = APPS[WINS[front()]?.app || 'files']; menu(b, [{ head: a.name }, ...a.menus.map(m => ({ label: m, go: () => oneMenu(b, m, o) }))], o); $$('#menu .mi').forEach(m => { m.firstElementChild.remove(); m.append(el(`<i class="sub">${svg('right', 2.2)}</i>`)); }); }
  function oneMenu(b, name, o) {
    const list = MENUS[name] || ['后退 ⌘[', '前进 ⌘]', '-', '显示全部']; menu(b, [{ icon: 'left', label: name, go: () => appMenus(b, o) }, '-', ...list.map(l => l === '-' ? l : { label: l.split(' ')[0], go: () => { const key = l.split(' ')[1]; if (key) combo(key); if (l.startsWith('查找')) find(); if (l.startsWith('关闭')) shutWin(); } })], o);
    let i = 0; const rows = $$('#menu .mi'); for (const l of list) if (l !== '-') { const r = rows[++i], key = l.split(' ')[1]; r.firstElementChild.remove(); if (key) r.append(el(`<em class="key">${key}</em>`)); }
  }
  const find = () => { const id = front(), f = id === 'orders' && $('.sf', winEl(id)); if (f) send({ kind: 'tap', w: id, saw: shot[id]?.ask, act: f }); };

  /* 连接详情 */
  let linkP = 0, want = 0; const WHY = ['网络够用时又清楚又流畅，不够时先保住流畅，停下来再变清楚。', '一直用小一些的画面，滚动和拖动最跟手。', '一直用满尺寸的画面，网络慢时帧数会低。'], wdim = el('<div id="wdim"></div>'), wsheet = el('<div id="wsheet"></div>'); phone.append(wdim, wsheet); wdim.onclick = () => linkTo(0);
  const drawLink = p => { linkP = p; wsheet.style.transform = `translateY(calc(${(1 - p) * 100}% + ${(1 - p) * 20}px))`; wsheet.style.visibility = p ? 'visible' : ''; wdim.style.opacity = clamp(p) * .4; };
  function linkTo(to, v = 0) { if (!to && !linkP) return; wdim.style.pointerEvents = to ? 'auto' : 'none'; spring('wlink', { from: linkP, to, v, response: .4, damping: to ? .86 : 1, step: p => drawLink(Math.max(0, p)) }); }
  function openLink() {
    const q = NET[net], s = wsheet, live = layers.at(-1) === 'win', px = view.m === 'whole' ? [2560, 1600] : [Math.round(V.w * 2), Math.round(V.h * 2)], pic = !live ? '' : `<div>画面<em>${px.join(' × ')}</em></div><div>动起来时<em>${weak() ? `${px[0] / 2} × ${px[1] / 2}，30 帧` : '同样大小，60 帧'}</em></div>`;
    s.innerHTML = `<div class="grab2"></div><h2>连接详情</h2><div class="grp"><div>线路<em>${q ? view.h.route.split(' · ')[0] : '断开了'}</em></div><div>往返<em>${q ? q.rtt + ' ms' : '—'}</em></div><div>丢包<em>${q ? q.loss * 100 + '%' : '—'}</em></div><div>能用的带宽<em>${q ? q.mbps + ' Mbps' : '—'}</em></div>${pic}</div><div class="seg"><i></i>${['自动', '优先流畅', '优先清晰'].map((t, i) => `<button data-i="${i}">${t}</button>`).join('')}</div><p class="why"></p><button class="wide">重新连接</button>`;
    const pick = i => { want = i; $('.seg i', s).style.cssText = `width:calc((100% - 6px)/3);transform:translateX(${i * 100}%)`; $('.why', s).textContent = WHY[i]; }; pick(want); $$('.seg button', s).forEach((b, i) => b.onclick = () => { buzz(); pick(i); });
    $('.wide', s).onclick = e => { const b = e.currentTarget; if (b.disabled) return; buzz(); b.disabled = true; b.innerHTML = '<u></u>'; setTimeout(() => { if (!b.isConnected) return; b.disabled = false; if (net === 'off') { b.textContent = '还是连不上，再试一次'; return buzz(14); } b.textContent = '重新连接'; linkTo(0); live ? tip('check', '已重新连接') : notice('已重新连接'); }, 800); }; drawLink(linkP); linkTo(1);
  }
  let link0; pan(wsheet, { axis: 'y', start: () => { springs.get('wlink')?.stop(); link0 = linkP; }, move: (_, dy) => drawLink(link0 - Math.max(dy, dy * .15) / wsheet.offsetHeight), end: (_, dy, __, v) => linkTo(dy + v * .2 > wsheet.offsetHeight * .3 ? 0 : 1, -v / wsheet.offsetHeight) });

  /* ---------- 手指 ---------- */
  const chromeAt = e => e.target.closest('.float,#deskbar,#wtray,#dkeys,#wlost button,#wlock'), local = e => { const p = phone.getBoundingClientRect(), z = p.width / W(); return [(e.clientX - p.left) / z, (e.clientY - p.top) / z]; }; let mode, g0, pinching = null; const win2 = $('#win');
  win2.addEventListener('mousedown', e => e.preventDefault());
  win2.addEventListener('pointerdown', e => { if (e.isPrimary !== false && !chromeAt(e)) mode = touch.grab(...local(e)) ? 'stop' : ''; });
  win2.addEventListener('contextmenu', e => { e.preventDefault(); if (e.pointerType !== 'touch' && !chromeAt(e) && !waiting) grip(...local(e), e.target).end(); });
  pan(win2, {
    axis: 'both', start(e, dx, dy) {
      if (chromeAt(e) || pinching) return false; const [x, y] = local(e); g0 = { ...desk, dx: 0, dy: 0 }; if (x < 26 && dx > 0 && Math.abs(dx) > Math.abs(dy)) { mode = 'back'; return swipe.grab(x, y); }
      mode = view.m !== 'whole' ? 'scroll' : desk.mode === 0 ? 'point' : 'push'; springs.get('desk')?.stop();
    },
    move(dx, dy) {
      if (pinching) return; if (mode === 'back') return swipe.move(dx, dy); if (mode === 'scroll') { touch.drag(dx - g0.dx, dy - g0.dy); g0.dx = dx; g0.dy = dy; return; }
      if (mode === 'point') { desk.px = clamp(g0.px + dx / desk.s * .8, 0, 1438); desk.py = clamp(g0.py + dy / desk.s * .8, 0, 898); if (desk.big) { const a = aimDesk(desk.s); desk.x = lerp(desk.x, a.x, .35); desk.y = lerp(desk.y, a.y, .35); } } else if (desk.big) { desk.x = g0.x + dx; desk.y = g0.y + dy; hug(); } drawDesk();
    },
    end(dx, dy, vx, vy) { if (mode === 'back') return swipe.end(dx, vx); if (pinching) return; if (mode === 'scroll') touch.lift(vx, vy); if (mode === 'point' && desk.big) follow2(); },
    tap(e) { if (chromeAt(e) || pinching) return; if (mode === 'stop') return settle(aim); tapAt(...local(e), e.target); },
    hold(e) { if (chromeAt(e) || waiting || pinching) return; const g = grip(...local(e), e.target), mv = m => g.move(...local(m)), done2 = m => { removeEventListener('pointermove', mv); removeEventListener('pointerup', done2); removeEventListener('pointercancel', done2); swallow(); g.end(m.type !== 'pointerup'); }; addEventListener('pointermove', mv); addEventListener('pointerup', done2); addEventListener('pointercancel', done2); },
  });
  // 放大：两指捏合。整个桌面缩放桌面，别的放大画面
  const low = () => (W() - 8) / 1440, hug = () => { const w = 1440 * desk.s, h = 900 * desk.s, top = css('--top') + 58, bot = H() - css('--bot') - 62; desk.x = w <= W() ? (W() - w) / 2 : clamp(desk.x, W() - w, 0); desk.y = h <= bot - top ? top + (bot - top - h) / 2 : clamp(desk.y, bot - h, top); };
  const follow2 = () => { const x = desk.x, y = desk.y, a = aimDesk(desk.s); spring('desk', { from: 0, to: 1, response: .4, damping: 1, step: p => { desk.x = lerp(x, a.x, p); desk.y = lerp(y, a.y, p); drawDesk(); } }); };
  let z0; const zoomFrom = () => { calmEdge(); springs.get('desk')?.stop(); fling = null; z0 = { ...desk, z: eye.z, ex: eye.x, ey: eye.y, k, R: { ...R } }; };
  function zoomTo(f, x, y) {
    if (view.m === 'whole') { const s = clamp(z0.s * f, low() * .9, 1.4); desk.x = x - (x - z0.x) * s / z0.s; desk.y = y - (y - z0.y) * s / z0.s; desk.s = s; desk.big = s > low() * 1.12; return drawDesk(); }
    const X = (x - z0.R.x + z0.ex) / z0.k, Y = (y - z0.R.y + z0.ey) / z0.k; eye.z = clamp(z0.z * f, .92, 3); const r = full(), k2 = r.w / V.w * eye.z; eye.x = X * k2 - x + r.x; eye.y = Y * k2 - y + r.y; place(r);
  }
  function zoomEnd() { if (view.m === 'whole') { if (!desk.big) return fit(false); const x = desk.x, y = desk.y; hug(); const a = { x: desk.x, y: desk.y }; spring('desk', { from: 0, to: 1, response: .36, damping: 1, step: p => { desk.x = lerp(x, a.x, p); desk.y = lerp(y, a.y, p); drawDesk(); } }); } else if (eye.z < 1.08) spring('eye', { from: eye.z, to: 1, response: .36, damping: 1, step: q => { eye.z = q; place(full()); } }); }
  const fingers = new Map(), two = () => { const [a, b] = [...fingers.values()]; return { x: (a[0] + b[0]) / 2, y: (a[1] + b[1]) / 2, d: Math.hypot(a[0] - b[0], a[1] - b[1]) || 1 }; };
  win2.addEventListener('pointerdown', e => { if (e.pointerType !== 'touch' || chromeAt(e)) return; fingers.set(e.pointerId, local(e)); if (fingers.size === 2 && !waiting) { pinching = { ...two(), how: '', t: now() }; zoomFrom(); } });
  addEventListener('pointermove', e => { if (!fingers.has(e.pointerId)) return; fingers.set(e.pointerId, local(e)); const g = pinching; if (!g || fingers.size < 2) return; const q = two(); if (!g.how) { if (Math.abs(q.d - g.d) > 12) g.how = 'zoom'; else if (Math.hypot(q.x - g.x, q.y - g.y) > 10) g.how = 'scroll'; else return; g.lx = q.x; g.ly = q.y; } if (g.how === 'zoom') zoomTo(q.d / g.d, q.x, q.y); else { touch.drag(q.x - g.lx, q.y - g.ly); g.lx = q.x; g.ly = q.y; } });
  const up2 = e => { if (!fingers.delete(e.pointerId)) return; const g = pinching; if (g && fingers.size === 1) { if (g.how === 'zoom') zoomEnd(); else if (g.how) settle(aim); else if (e.type === 'pointerup' && now() - g.t < 350) grip(g.x, g.y, nodeAt(g.x, g.y)).end(); } if (!fingers.size) setTimeout(() => { pinching = null; }); }; addEventListener('pointerup', up2, true); addEventListener('pointercancel', up2, true);
  let wheelEnd, zoomOff, zf = 0, wheelWas = 0; const pinchBy = (f, x, y) => { if (!zf) { zf = 1; zoomFrom(); } zf = f(zf); zoomTo(zf, x, y); clearTimeout(zoomOff); zoomOff = setTimeout(() => { zf = 0; zoomEnd(); }, 160); };
  for (const g of ['gesturestart', 'gesturechange', 'gestureend']) win2.addEventListener(g, e => { e.preventDefault(); if (g === 'gesturechange' && !waiting && !fingers.size) pinchBy(() => e.scale, ...local(e)); });
  win2.addEventListener('wheel', e => {
    if (e.target.closest('#wdock,#wtray')) return; e.preventDefault(); if (chromeAt(e) || waiting) return; take++; fing.style.opacity = 0; const at2 = local(e); if (e.ctrlKey) return pinchBy(f => f * Math.exp(-e.deltaY * .01), ...at2);
    const size = Math.hypot(e.deltaX, e.deltaY), fading = size <= wheelWas, gap = now() - (wheelEnd?.t || 0) > 140; wheelWas = size; wheelEnd = { t: now() }; if (gap || !aim) { calmEdge(); fling = null; aim = winAt(...point(...at2)); } const id = aim, p = P[id]; if (!p) return;
    // 触控板松手后还会送来一串越来越小的惯性：到头以后就不再跟它，先弹回来
    const l = limits(id), out = p.y < 0 ? -1 : p.y > l.y ? 1 : 0, rest = () => { if (fresh2() && !bouncing()) settle(id); }; if (fresh2() && out && out === Math.sign(e.deltaY) && fading) return rest(); if (out && out !== Math.sign(e.deltaY)) calmEdge(); if (bouncing()) return;
    scrollBy(e.deltaX, e.deltaY); clearTimeout(rest2); rest2 = setTimeout(rest, 90);
  }, { passive: false }); let rest2;
  let p2; pan($('#pick'), { axis: 'x', start: (e, dx) => { p2 = local(e)[0] < 26 && dx > 0; if (!p2) return false; finish?.(); token++; swipeBack.grab(); }, move: dx => swipeBack.move(dx), end: (dx, _, v) => swipeBack.end(dx, v) });

  /* ---------- 接到原来的原型上 ---------- */
  const kb0 = hideKb, bright0 = bright, home0 = home, row0 = drawRow;
  drawDesk = () => { if (view.m !== 'whole' || !frame || !cam || finish) return; if (zoomP >= 1) place(full()); const p = $('#wptr'); if (p) p.style.transform = `translate(${desk.x + desk.px * desk.s - 4}px,${desk.y + desk.py * desk.s - 3}px)`; $('#wfade').classList.toggle('on', desk.big); };
  // 键盘升起时，画面跟着让上去，光标一直看得见
  drawRow = r => { row0(r); if (!on || view.m === 'whole' || finish || zoomP < 1) return; place(full()); if (kb.for?.id === 'dtext' && springs.has('kb')) { eye.y = lift(); place(R); } };
  sendKey = key => {
    const mod = modNow().join('+'), id = front(), s = shot[id]; buzz(5); if (key === 'enter' && !mod && s?.at != null && s.at !== 'q') { const f = $('#dtext'); f.setRangeText('\n', f.selectionStart, f.selectionEnd, 'end'); return typing(); }
    if (key === 'back' && !mod && $('#dtext').value) { const f = $('#dtext'); f.setRangeText('', Math.max(0, f.selectionStart - 1), f.selectionEnd, 'end'); return typing(); }
    if (mod || NAMES[key] || key[0] === 'F') combo(signs() + (NAMES[key] || key.toUpperCase())); if (mod === 'cmd' && key === 'w') shutWin(); if (mod === 'cmd' && key === 'f') find(); for (const x in dk.m) if (dk.m[x] === 1) dk.m[x] = 0; strip();
  };
  hideKb = () => { const was = kb.on; kb0(); if (was?.id === 'dtext') { auto = false; if (!(stalled && draft)) cap(''); } if (was?.closest?.('#pfind')) $('#pfind').classList.remove('on'); };
  bright = () => { bright0(); if (['pick', 'win'].includes(layers.at(-1))) phone.classList.add('lit'); };
  home = () => { take++; token++; fing.style.opacity = 0; finish = null; calmNet(); fling = null; moved = ''; for (const i of ['pick', 'win']) { $('#' + i).hidden = true; $('#' + i).style.cssText = ''; } zoomP = 0; drawLink(0); wdim.style.pointerEvents = 'none'; home0(); };
  openDesk = h => showPick(h);

  /* ---------- 右边：Mac 那头 ---------- */
  const seg = (id, v) => { const n2 = $('#' + id), b = $$('button', n2), i = b.findIndex(x => x.dataset.v === v); b.forEach((x, j) => { x.classList.toggle('on', i === j); x.setAttribute('aria-pressed', i === j); }); $('i', n2).style.cssText = `--w:calc((100% - 6px)/${b.length});transform:translateX(${i * 100}%)`; };
  const miniPaint = id => $$('#mini .w-' + id).forEach(w => S[id] && paint(w, S[id]));
  function drawMini() {
    const b = $('#mini'), z = .2, live = !$('#win').hidden && !finish, one = live && view.m === 'win', tall = live && view.m === 'tall'; if (!b.firstChild) { b.innerHTML = `<div class="dsp main"><div class="gl"></div><div class="cpn"></div></div><div class="dsp vir"><div class="gl"></div><div class="cpn"></div></div>`; $('.main .gl', b).append(screen2('whole', D)); }
    const main = $('.main', b), ws = $('.ws', main); lay(main, 'whole', D); $('.scr', main).style.transform = `scale(${z})`; $('.scr', main).classList.toggle('shutup', D.locked);
    for (const w of $$('.mwin', ws)) { const i = w.dataset.w; if (view.fit.has(i)) { const s = fitted(i), f = D.f[i]; w.style.cssText = rect([Math.min(f[0], 1430 - s.w), clamp(f[1], 34, Math.max(34, 894 - s.h)), s.w, s.h]) + `z-index:${w.style.zIndex}`; } w.classList.toggle('seen', one && i === view.id); if (tall && D.on.includes(i)) w.style.opacity = 0; paint(w, S[i]); }
    $$('.hole', ws).forEach(h => h.remove()); if (tall) for (const i of D.on) ws.append(el(`<i class="hole" style="${rect(D.f[i])}"></i>`));
    main.classList.toggle('lit', live && view.m === 'whole'); $('.cpn', main).textContent = D.locked ? 'Mac 锁屏了，什么都不送' : one ? 'Mac 自己的屏幕，只送蓝框里的窗口' : tall ? 'Mac 自己的屏幕，什么都不送' : live ? 'Mac 自己的屏幕，整个都送' : 'Mac 自己的屏幕';
    const vir = $('.vir', b), g = $('.gl', vir); vir.classList.toggle('on', tall); if (tall) { const s = tallSize(), q = 196 / s.h; if (g.dataset.w !== '' + s.w || !g.firstChild) { g.dataset.w = s.w; g.replaceChildren(screen2('tall', D)); } g.style.width = s.w * q + 'px'; $('.scr', g).style.transform = `scale(${q})`; lay(g, 'tall', D); for (const w of $$('.mwin', g)) paint(w, S[w.dataset.w]); $('.cpn', vir).textContent = '给手机的屏幕'; }
  }
  function meter(t) {
    while (frames[0] && t - frames[0].t > 1000) frames.shift(); const q = NET[net], kbit = frames.reduce((a, f) => a + f.kb, 0), c = frames.length, live = !$('#win').hidden, rows = [
      ['往返', q ? q.rtt + ' ms' : '—', !q || q.rtt > 100], ['画面', !q ? '—' : c > 2 ? c + ' 帧/秒' : '静止', c > 2 && c < 20], ['码率', q ? (kbit / 1000).toFixed(1) + ' Mbps' : '—'], ['滚动延迟', !live || !q ? '—' : fresh2() ? '0 ms' : lag ? Math.round(lag) + ' ms' : '—', !fresh2() && lag > 150]];
    const html = rows.map(r => `<dt>${r[0]}</dt><dd class="${r[2] ? 'bad' : ''}">${r[1]}</dd>`).join(''); if (meter.h !== html) $('#meter').innerHTML = meter.h = html;
  }

  /* ---------- 剧本：假手指照着做一遍，真手指一碰就停 ---------- */
  let take = 0; const STOP = {}, fing = el('<i id="fing"></i>'); phone.append(fing); phone.addEventListener('pointerdown', () => { take++; fing.style.opacity = 0; }, true);
  function play(fn) {
    const my = ++take, live = () => { if (my !== take) throw STOP; }; let fx = W() * .62, fy = H() * .7; const put2 = (s = 1) => { fing.style.left = fx + 'px'; fing.style.top = fy + 'px'; fing.style.transform = `scale(${s})`; };
    const h = {
      wait: ms => late(ms).then(live), get y() { return fy; },
      run: (ms, f) => new Promise((ok, no) => { const t0 = now(), go = () => { if (my !== take) return no(STOP); const p = clamp((now() - t0) / ms); f(p); p < 1 ? requestAnimationFrame(go) : ok(); }; go(); }),
      async to(x, y, ms = 320) { const a = fx, b = fy; fing.style.opacity = 1; await h.run(ms, p => { const q = p * p * (3 - 2 * p); fx = lerp(a, x, q); fy = lerp(b, y, q); put2(1.25); }); },
      async flick(dy, ms = 210) { touch.grab(fx, fy); put2(.9); const y0 = fy; let was = 0; await h.run(ms, p => { const d = dy * p; touch.drag(0, d - was); was = d; fy = y0 + d; put2(.9); }); touch.lift(0, dy / ms * 1000); fing.style.opacity = 0; },
      async tap(x, y, ms) { await h.to(x, y, ms); put2(.8); aim = winAt(...point(x, y)); tapAt(x, y, nodeAt(x, y)); await h.wait(110); put2(1.2); },
      async hold(x, y, ms) { await h.to(x, y, 460); put2(.8); await h.wait(420); const g = grip(x, y, nodeAt(x, y)); await h.wait(ms); fing.style.opacity = 0; g.end(); },
      async press(b) { const r = box(b); await h.to(r.x + r.w / 2, r.y + r.h / 2, 170); put2(.8); await h.wait(60); },
      async still() { let y, since = now(); while (now() - since < 200) { const v = winEl(view.id)?.s?.y; if (v !== y) { y = v; since = now(); } await h.wait(30); } },
    };
    (async () => fn(h))().catch(e => { if (e !== STOP) throw e; }).finally(() => { if (my === take) fing.style.opacity = 0; });
  }
  const openBtns = () => { const r = full(); return $$('.ord:not(.sent):not(.off) button', cam).map(b => ({ b, n: +b.dataset.n, ...box(b) })).filter(b => b.y > r.y + 60 && b.y < r.y + r.h - 60); }, mid = b => [b.x + b.w / 2, b.y + b.h / 2];

  /* ---------- 场景 ---------- */
  let pass = 0, scn = 'pick';
  async function go(m, id = 'orders') {
    const my = pass, check = () => { if (my !== pass) throw STOP; };
    if (layers.at(-1) === 'win' && !finish && view.m === m && zoomP >= 1) { token++; calmNet(); closeMenu(true); linkTo(0); hideKb(); lost(''); cap(''); frame.className = ''; $('#wtip').classList.remove('on'); dk.on = false; rowTo(); view.open = []; if (m === 'whole') { Object.assign(desk, { mode: 0, px: 420, py: 330 }); $('#win .two i').style.transform = ''; } build(m, id); if (m === 'whole') fit(false, true); place(full()); await new Promise(ok => { ready = ok; }); return check(); }
    home(); showPick(view.h || hosts[0], true); if (m === 'pick') { drawMini(); return meter(now()); }
    const node = $(m === 'win' ? `#pick .tl[data-id="${id}"] .cut` : `#pick .tl[data-m="${m}"] .cut`); clearOf(node.closest('.tl')); await enter(m, id, node); check(); await late(380); check();
  }
  const more = html => { $('#note .res')?.remove(); $('#note').append(el(`<p class="res todo">${html}</p>`)); };
  const SCENES = [
    ['pick', '选择窗口', () => go('pick'), , '<p><b>进远程桌面先到这里。</b>每个打开的窗口一张，点哪个就直接看哪个，别的窗口不会送到手机上。没打开的应用也能点：图标跳两下，窗口出来就进去。</p><p>最上面两张是整块屏幕：一张按手机重新排，一张是 Mac 原来的样子。</p>'],
    ['win', '只看一个窗口', () => go('win'), , '<p><b>窗口在 Mac 上被改成手机的形状</b>，不用放大就能看，字约为原来的四分之三；离开时恢复原来的大小。底下是开过的窗口，点图标就换。从左边缘往右滑，窗口跟着手指缩回去。</p><p class="todo">还要实测：各个应用肯缩到多窄，弹出的菜单和对话框能不能一起拿到。</p>'],
    ['stiff', '不肯变窄的应用', () => go('win', 'cal'), , '<p><b>有的应用不肯变窄。</b>日历最窄 760 点，就按它肯给的大小整个放进来，字会小。两指捏开放大，单指挪着看。</p><p class="todo">应用不会说自己最窄多少，只能改一次试试，看它停在哪。</p>'],
    ['tall', '铺满手机', () => go('tall'), , '<p><b>Mac 上多出一块手机形状的屏幕。</b>用到的窗口搬过来，一次一个，占满整块屏幕，点底下的图标就换；离开后都回原位。应用的菜单在“…”里；底下那条是手机画的，因为 Mac 的程序坞在这么窄的屏上图标太小，点不准。</p><p class="todo">建这块屏幕要用苹果没有公开的接口。在 macOS 27 上做成了，别的版本还没有试过。</p>'],
    ['whole', '整个桌面', () => go('whole'), , '<p><b>原来的投屏还在</b>，适合看全局、在窗口之间拖东西。1440 点宽的桌面缩到手机上只有 0.27 倍，所以它不再是默认。</p><p>单指移动指针，点一下是单击，连点两下是双击；两指捏开放大。指针停在哪个窗口上，“…”里就有“只看这个窗口”。</p>'],
    ['menu', '应用的菜单栏', async () => { await go('win'); appMenus($('#win .more')); }, , '<p>只看一个窗口，就看不到 Mac 顶上的菜单栏了。所以<b>把应用的菜单读出来，放进手机自己的菜单</b>，字大，也好点。</p><p class="todo">还要实测：菜单很多的应用，读一次要多久。</p>'],
    ['hold', '按住：右键', async () => { await go('win'); play(async h => { await h.wait(300); const r = box($$('.ord', cam)[2]); await h.hold(r.x + r.w * .42, r.y + r.h / 2, 260); }); }, , '<p><b>按住，手机震一下。</b>抬手是右键，挪动就是拖：选中代码、搬动窗口都一样。右键菜单也读出来，放进手机自己的菜单。</p><p class="todo">还要实测：不是每个应用的右键菜单都读得到。读不到就直接显示 Mac 自己的那个。</p>'],
    ['lock', 'Mac 锁屏了', async () => { await go('win'); const e = era; await late(500); if (e !== era) return; D = { ...D, locked: true }; dirty = true; drawMini(); }, , '<p><b>说清楚是锁屏，不是断线。</b>在电脑上解锁后，画面自己回来，终端一直能用。</p><p><button class="act2">在 Mac 上解锁</button></p><p class="todo">还要实测：锁屏时系统还给不给画面。现在的代码没有处理锁屏。</p>'],
    ['scroll', '弱网：滚动', async () => { await go('win'); play(async h => { for (const d of [-430, -430, 380]) { await h.to(W() * .6, d < 0 ? H() * .74 : H() * .3); await h.flick(d); await h.still(); await h.wait(700); } }); }, 'weak', '<p><b>先动，再等。</b>滚动在手机上当场发生，还带惯性。手机同时告诉 Mac“马上会滚到哪”，画面多半已经在路上；没赶上的地方先铺一层淡淡的行。快滚时画面软一些，慢下来就变清楚。</p><p>换成“现在”再看：手指停了，画面才开始走，而且没有惯性。</p>'],
    ['tap', '弱网：点按', async () => { await go('win'); play(async h => {
      // 刚滚完就点：等手指停在按钮那一列，看见哪个就点哪个
      await h.to(W() * .5, H() * .76); await h.flick(-608 * k); await h.wait(fresh2() ? 240 : 40); await h.to(W() - 52, H() * .55, 130); if (fresh2()) { touch.grab(W() - 52, H() * .55); await h.wait(260); }
      const b = openBtns().sort((p, q) => Math.abs(p.y - h.y) - Math.abs(q.y - h.y))[0]; if (!b) return; const was = shipped.length; await h.tap(...mid(b), 60); await h.wait(1300); const got = shipped.slice(was);
      more(got.length ? got[0] === b.n ? `刚滚完就点 #${b.n}，发货的也是 #${b.n}。` : `刚滚完就点 <b>#${b.n}</b>，发货的却是 <b>#${got[0]}</b>：点下去的时候，Mac 已经滚过去了。` : `刚滚完就点 <b>#${b.n}</b>，什么都没发生：Mac 上那个位置已经不是它了。`);
    }); }, 'weak', '<p><b>点按要有回应，还要点得准。</b>手指落下就有一圈，超过 0.25 秒转成等待。每次点按都带着“当时看到的是哪一帧”，所以点中的是你看到的那一行。</p>'],
    ['stale', '弱网：画面变了', async () => { await go('win'); play(async h => {
      await h.wait(500); const b = openBtns()[1]; if (!b) return; const [x, y] = mid(b); await h.to(x, y, 480); await h.wait(160);
      S.orders = { ...S.orders, ask: true }; dirty = true; miniPaint('orders'); await h.tap(x, y, 30); await h.wait(1700); if (!fresh2()) return more(asked === 1 ? `想给 <b>#${b.n}</b> 发货，按到的却是刚跳出来的<b>“重新载入”</b>。` : '对话框跳出来了，这一下落了空。');
      more(`想给 #${b.n} 发货时跳出了对话框，这一下没有点。`); await h.tap(...mid(box($('.wask button', cam))), 520); await h.wait(600);
    }); }, 'weak', '<p><b>画面变了就不点。</b>手指正要落下，Mac 上跳出一个对话框，手机还没看到。Mac 比对手指下面那一小块，对不上就不点，圈摇一下，请你再看一眼。</p><p>现在的做法会直接按到对话框上。</p>'],
    ['type', '弱网：打字', async () => { await go('win'); play(async h => { await h.wait(300); const f = box($('.sf', cam)); await h.tap(f.x + f.w * .4, f.y + f.h / 2); await h.wait(900); if (kb.on?.id !== 'dtext') { await h.press($('#win #deskbar .kbd')); focusInput($('#dtext')); await h.wait(500); } for (const c of 'mug') { await h.press($(`#kb [data-k=${c}]`)); typeKey(c); await h.wait(60); } }); }, 'weak', '<p><b>点到输入框，键盘自己上来，画面让到键盘上面。</b>打的字先放在键盘上方，Mac 确认后收走；断线时打的字留着，连上后再送出。</p><p class="todo">密码框里只放圆点。能不能认出每个应用的输入框，还要实测。</p>'],
    ['cut', '断线', async () => { await go('win'); play(async h => {
      await h.wait(500); setNet('off', 'scene'); await h.wait(500); for (let i = 0; i < 3; i++) { const b = openBtns()[i]; if (b) await h.tap(...mid(b)); await h.wait(i ? 700 : 1300); } fing.style.opacity = 0; await h.wait(fresh2() ? 1800 : 3600); const was = shipped.length; setNet('good', 'scene'); await h.wait(1700); const got = shipped.length - was; more(got ? `断线时点的 ${got} 下，刚才<b>一起补发</b>了。` : '断线时点的几下都没有补发。');
    }); }, , '<p><b>一秒内就说清楚。</b>画面变暗，写明停在几秒前。这时的点按会摇一下，不排队，所以连上后不会突然补点。</p><p>现在要过 4 到 9 秒才显示断开；断开后的点按都攒着，连上后一起补发。</p>'],
    ['link', '连接详情', async () => { await go('win'); openLink(); }, , '<p>点标题就能找到“连接详情”。平时不用管，默认是自动；网络总是不好的地方，可以固定选“优先流畅”。</p>'],
  ];
  // 每个场景都从头来：Mac 恢复原样，网络按场景的要求换好；连着点几个，最后点的那个算数
  async function show(id) {
    const s = SCENES.find(x => x[0] === id); if (!s) return; const my = ++pass; take++; fing.style.opacity = 0; scn = id; $$('#scenes button').forEach(b => { b.classList.toggle('on', b.dataset.s === id); b.setAttribute('aria-pressed', b.dataset.s === id); }); $('#note').innerHTML = s[4]; const act = $('#note .act2'); if (act) act.onclick = () => { D = { ...D, locked: false }; dirty = true; drawMini(); };
    if (s[3]) { if (net !== s[3]) setNet(s[3], 'scene'); } else if (net === 'off' || netBy === 'scene') setNet('good'); reset(); stalled = false; try { await s[2](); } catch (e) { if (e !== STOP) throw e; } if (my === pass) drawMini();
  }
  function setFeel(v) { if (feel === v) return; feel = v; seg('feel', v); if (net === 'off') setNet('good'); show(scn); meter(now()); }
  window.lab = () => {
    $('#scenes').innerHTML = SCENES.map(s => `<button data-s="${s[0]}">${s[1]}</button>`).join(''); $('#scenes').onclick = e => { const b = e.target.closest('button'); if (b) show(b.dataset.s); };
    $('#net').onclick = e => { const v = e.target.dataset.v; if (v) { take++; fing.style.opacity = 0; setNet(v); meter(now()); } }; $('#feel').onclick = e => { const v = e.target.dataset.v; if (v) setFeel(v); };
    reset(); seg('net', net); seg('feel', feel); drawMini(); meter(now()); show(location.hash.slice(1) || 'pick'); addEventListener('hashchange', () => show(location.hash.slice(1)));
  };
  window.desk2 = { show, setNet, setFeel, S, P, K, shot, view, go, leave, swap, eye, get D() { return D; }, get seen() { return seen; }, get state() { return { net, feel, k, stalled, waiting, shipped, layers: [...layers], up: up.length, held: held.length, soft: frame?.classList.contains('soft'), y: P[view.id]?.y, moving: !!fling || bouncing() }; } };
})();
