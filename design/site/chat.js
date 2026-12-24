/* ---------- 聊天模式：同一个会话的另一种看法 ---------- */
// 每条内容都是中间层给出的统一事件：user 说话，say 回答，work 工具步骤，art 产物，ask 等批准，live 正在做
const step = (icon, name, note, body) => ({ icon, name, note, body });
const talks = {
  checkout: () => [
    { k: 'user', text: '给结账页加上 Apple Pay，银行卡表单保留作为后备，两条路径都写测试。' },
    { k: 'say', text: '我会在银行卡表单上方加一个 Apple Pay 按钮，只在设备支持付款时显示。' },
    { k: 'work', sum: '改了 2 个文件，测试通过', time: '48 秒', steps: [
      step('search', '搜索', 'usePaymentRequest · 3 个文件'), step('eye', '读取', 'CheckoutSheet.tsx · 214 行'), step('compose', '新建', 'ApplePayButton.tsx · 58 行'),
      step('pencil', '修改', 'CheckoutSheet.tsx', '‹n:  <Sheet open={open}>›‹add:+   {canPay && (›‹add:+     <ApplePayButton onPay={confirm} />›‹add:+   )}›‹del:-   <CardForm onSubmit={pay} />›‹add:+   <CardForm onSubmit={confirm} />›'),
      step('shell', '运行', 'pnpm vitest run checkout', '‹g:✓ 12 passed› ‹d:(1.38s)›') ] },
    { k: 'say', text: '支持的设备会显示 Apple Pay，其他设备仍走银行卡表单。页面已经跑起来了，也写了一份测试报告。判断方式参考了[付款接入说明](docs)：' },
    { k: 'art', ids: ['web', 'report'], more: ['shot', 'table'] },
    { k: 'live', text: '正在连接支付意图' } ],
  migrate: () => [
    { k: 'user', text: '把订单表拆成订单和付款两张表。' },
    { k: 'work', sum: '写好了迁移和表结构', time: '1 分 6 秒', steps: [step('eye', '读取', 'db/schema/orders.ts'), step('compose', '新建', '0042_split_payments.sql'), step('compose', '新建', 'db/schema/payments.ts')] },
    { k: 'say', text: '迁移脚本已写好，旧数据会保留在 `orders_legacy`，出问题可以直接切回来。步骤和回退办法写在这里：' },
    { k: 'art', ids: ['plan'], more: ['sql'] },
    { k: 'ask' } ],
  tokens: () => [
    { k: 'user', text: '把所有按钮的圆角统一成设计变量。' },
    { k: 'work', sum: '改了 6 个文件', time: '35 秒', steps: [step('search', '搜索', 'border-radius · 14 处'), step('pencil', '修改', 'Button.css 等 6 个文件')] },
    { k: 'say', text: '按钮现在都用 `--radius-control`。卡片和输入框没有动。' } ],
  translate: () => [
    { k: 'user', text: '把定价页翻译成德语，术语按术语表来。' },
    { k: 'say', text: '共 86 条。我先译正文，再统一检查术语。' },
    { k: 'live', text: '正在翻译 pricing.de.json' } ],
};
const talkOf = t => t.talk ??= (Object.entries(talks).find(([k]) => t.panes[0].text === T[k])?.[1] ?? (() => []))();

/* 产物 */
const base = `<!doctype html><meta name="viewport" content="width=device-width"><style>*{box-sizing:border-box;margin:0}body{font:16px/1.5 -apple-system,"PingFang SC",sans-serif;color:#1c1d22;background:#fff;-webkit-font-smoothing:antialiased}button{font:inherit;border:0;cursor:pointer}</style>`;
const arts = {
  web: { name: '结账页', sub: 'localhost:5173', icon: 'globe', html: base + `<style>body{background:#f3f1ec}main{max-width:460px;margin:auto;padding:26px 22px 150px}h1{font-size:30px;letter-spacing:-.03em}ul{list-style:none;padding:0;margin:18px 0}li{display:flex;gap:14px;align-items:center;padding:12px 0;border-bottom:1px solid #dedad0}li i{width:54px;height:54px;border-radius:12px;background:linear-gradient(140deg,#d99a6c,#8b4c3a)}li:nth-child(2) i{background:linear-gradient(140deg,#a8b8a0,#4f6a58)}li b{flex:1;font-weight:550}li small{display:block;color:#77736a;font-weight:400}.t{display:flex;justify-content:space-between;font-size:20px;font-weight:650;margin:6px 0 22px}.ap{width:100%;height:52px;border-radius:14px;background:#0c0c0e;color:#fff;font-size:18px;font-weight:550}.or{text-align:center;color:#77736a;font-size:14px;margin:18px 0 12px}.f{height:50px;border-radius:14px;background:#fff;border:1px solid #dedad0;display:flex;align-items:center;padding:0 16px;color:#8d897f;margin-bottom:10px}</style><main><h1>结账</h1><ul><li><i></i><b>陶土花瓶<small>赭石色，中号</small></b>¥268</li><li><i></i><b>亚麻桌布<small>鼠尾草绿</small></b>¥189</li></ul><p class="t"><span>合计</span><span>¥457</span></p><button class="ap" onclick="this.textContent=this.textContent=='已付款 ✓'?'用 Apple Pay 付款':'已付款 ✓'">用 Apple Pay 付款</button><p class="or">或使用银行卡</p><div class="f">卡号</div><div class="f">有效期</div></main>` },
  report: { name: '结账测试报告', sub: 'checkout-report.html', icon: 'files', html: base + `<style>main{max-width:680px;margin:auto;padding:26px 22px 150px}h1{font-size:28px;letter-spacing:-.03em;line-height:1.2}p{color:#5b5d66}.n{font-size:64px;font-weight:700;letter-spacing:-.05em;line-height:1.1;margin:18px 0 2px;color:#0b7a43}.s{display:flex;background:#eef0f3;border-radius:12px;padding:3px;margin:24px 0 8px}.s button{flex:1;height:38px;border-radius:9px;background:none}.s .on{background:#fff;font-weight:600;box-shadow:0 1px 3px #0002}.r{display:flex;gap:12px;padding:13px 0;border-bottom:1px solid #eceef1}.r b{color:#0b7a43}.r span{flex:1}.r em{font-style:normal;color:#777a84;font-variant-numeric:tabular-nums}</style><main><h1>两条付款路径都能走通</h1><p class="n">12 / 12</p><p>全部通过，用时 1.38 秒</p><div class="s"><button class="on" onclick="go(0,this)">Apple Pay</button><button onclick="go(1,this)">银行卡</button></div><div id="l"></div></main><script>const d=[[['设备支持时显示按钮',41],['付款成功后跳到完成页',126],['用户取消后留在原页',88],['不支持时隐藏按钮',35]],[['卡号格式不对时提示',52],['付款成功后跳到完成页',134],['重复点击只提交一次',97]]];function go(i,b){document.querySelectorAll('.s button').forEach(x=>x.classList.toggle('on',x===b));l.innerHTML=d[i].map(x=>'<div class="r"><b>✓</b><span>'+x[0]+'</span><em>'+x[1]+' ms</em></div>').join('')}go(0,document.querySelector('.s button'))<\/script>` },
  docs: { name: '付款接入说明', sub: 'docs.example.com', icon: 'link', html: base + `<style>main{max-width:680px;margin:auto;padding:24px 22px 150px}nav{color:#3b57c4;font-size:14px}h1{font-size:28px;letter-spacing:-.03em;line-height:1.2;margin:10px 0 12px}p{color:#3d3f47;margin:12px 0}h2{font-size:19px;margin-top:26px}</style><main><nav>指南 / 付款</nav><h1>先确认设备支持，再显示按钮</h1><p>页面加载后检查一次设备能力。不支持时不要显示按钮，也不要显示提示。</p><h2>付款失败时</h2><p>保留用户填过的内容，回到付款前的状态，并说明原因。</p></main>` },
  shot: { name: '结账页前后对比', sub: 'shots/checkout.png', icon: 'image', dark: true, html: base + `<style>body{background:#15171c;display:grid;place-items:center;min-height:100vh}svg{width:100%;height:auto}</style><svg viewBox="0 0 390 420" role="img" aria-label="改动前后两张界面截图"><g font-family="-apple-system,PingFang SC" font-size="13"><rect x="22" y="40" width="166" height="330" rx="18" fill="#f3f1ec"/><rect x="202" y="40" width="166" height="330" rx="18" fill="#f3f1ec"/><text x="38" y="72" font-size="19" font-weight="700">结账</text><text x="218" y="72" font-size="19" font-weight="700">结账</text><g fill="#c9c3b6"><rect x="38" y="92" width="134" height="44" rx="9"/><rect x="38" y="146" width="134" height="44" rx="9"/><rect x="218" y="92" width="134" height="44" rx="9"/><rect x="218" y="146" width="134" height="44" rx="9"/></g><rect x="218" y="212" width="134" height="36" rx="10" fill="#0c0c0e"/><text x="285" y="235" fill="#fff" text-anchor="middle">Apple Pay</text><g fill="#fff" stroke="#dedad0"><rect x="38" y="212" width="134" height="34" rx="9"/><rect x="38" y="256" width="134" height="34" rx="9"/><rect x="218" y="262" width="134" height="34" rx="9"/><rect x="218" y="306" width="134" height="34" rx="9"/></g><g fill="#a9adb8" text-anchor="middle"><text x="105" y="396">改动前</text><text x="285" y="396">改动后</text></g></g></svg>` },
  table: { name: '付款方式统计', sub: 'data/payments.csv', icon: 'table', html: base + `<style>table{border-collapse:collapse;width:100%;font-size:15px;margin-bottom:150px}th{position:sticky;top:0;background:#f4f5f7;text-align:left;font-weight:600}th,td{padding:12px 16px;border-bottom:1px solid #e9ebee}td+td,th+th{text-align:right;font-variant-numeric:tabular-nums}</style><table><tr><th>方式<th>订单<th>失败</tr>${[['银行卡', 812, 31], ['Apple Pay', 274, 3], ['余额', 96, 1], ['礼品卡', 22, 0]].map(r => `<tr><td>${r.join('<td>')}</tr>`).join('')}</table>` },
  sql: { name: '0042_split_payments.sql', sub: 'db/migrations', icon: 'code', dark: true, html: base + `<style>body{background:#14171e;color:#d9dce3}pre{font:13px/1.7 ui-monospace,Menlo,monospace;padding:20px 18px 150px;overflow:auto}b{color:#bd93f2;font-weight:400}i{color:#828896;font-style:normal}</style><pre><i>-- 付款从订单表拆出来</i>\n<b>create table</b> payments (\n  id        <b>uuid primary key</b>,\n  order_id  <b>uuid not null</b>,\n  amount    <b>integer not null</b>,\n  method    <b>text not null</b>\n);\n\n<b>insert into</b> payments\n<b>select</b> gen_random_uuid(), id,\n       total, pay_method\n<b>from</b> orders;\n\n<b>alter table</b> orders\n  <b>rename to</b> orders_legacy;</pre>` },
  plan: { name: '拆表步骤和回退办法', sub: 'docs/split-payments.md', icon: 'lines', html: base + `<style>main{max-width:680px;margin:auto;padding:26px 22px 150px}h1{font-size:27px;letter-spacing:-.03em;line-height:1.25;margin-bottom:10px}h2{font-size:19px;margin:26px 0 6px}p,li{color:#3d3f47}li{margin:7px 0}ol{padding-left:22px}code{font:14px ui-monospace,Menlo,monospace;background:#eef0f3;border-radius:6px;padding:2px 6px}pre{font:13px/1.6 ui-monospace,Menlo,monospace;background:#14171e;color:#d9dce3;border-radius:14px;padding:14px 16px;overflow:auto;margin-top:10px}</style><main><h1>把付款从订单表拆出来</h1><p>共 1,204 行，预计一秒内完成。</p><h2>步骤</h2><ol><li>新建 <code>payments</code> 表</li><li>复制付款字段，按订单号对应</li><li>旧表改名为 <code>orders_legacy</code></li></ol><h2>回退</h2><p>旧表原样保留，执行这一条就能切回：</p><pre>pnpm db:rollback 0042</pre></main>` },
};
// 注入产物页面的批注脚本：点一处，把那处的文字交回给手机
const picker = `<script>(()=>{let on=0,h;const s=document.createElement('style');s.textContent='.__c{outline:3px solid #0a5cff!important;outline-offset:3px;border-radius:6px}';document.head.append(s);addEventListener('message',e=>{if(e.source!==parent)return;on=e.data==='pick';if(!on)h&&h.classList.remove('__c')});addEventListener('click',e=>{if(!on)return;e.preventDefault();e.stopPropagation();h&&h.classList.remove('__c');h=e.target;h.classList.add('__c');const r=h.getBoundingClientRect();parent.postMessage({pick:(h.innerText||h.tagName).trim().slice(0,40),b:r.bottom},'*')},true)})()<\/script>`;
const frame = (a, live) => `<iframe sandbox="allow-scripts" title="${esc(a.name)}" ${live ? '' : 'tabindex="-1" loading="lazy" scrolling="no"'} srcdoc="${esc(a.html + (live ? picker : '')).replace(/"/g, '&quot;')}"></iframe>`;

/* 画出来 */
const rich = s => esc(s).replace(/`([^`]+)`/g, '<code>$1</code>').replace(/\[([^\]]+)\]\((\w+)\)/g, '<a data-open="$2">$1</a>');
const bits = {
  user: m => `<div class="mine">${esc(m.text)}</div>${m.wait ? '<div class="wait">排队中</div>' : ''}`,
  note: m => `<div class="noteline">${esc(m.text)}</div>`,
  say: m => `<div class="say">${rich(m.text)}</div>`,
  live: m => `<div class="live"><span>${esc(m.text)}</span></div>`,
  work: m => `<div class="work ${m.open ? 'open' : ''}"><button class="wh"><span>${m.sum}</span><small>${m.time}</small>${svg('down', 2.2)}</button><div class="wb"><div><div class="stepl">${m.steps.map(s => `<div class="stp">${s.icon === 'shell' ? glyph('shell') : svg(s.icon, 1.8)}<b>${s.name}</b><span>${esc(s.note)}</span></div>${s.body ? `<pre class="t-scope">${mark(s.body)}</pre>` : ''}`).join('')}</div></div></div></div>`,
  art: m => `<div class="arts ${m.ids.length > 1 ? 'two' : ''}">${m.ids.map(id => `<button class="artc" data-art="${id}" aria-label="打开${arts[id].name}"><div class="th">${frame(arts[id])}</div><b>${arts[id].name}</b><small>${arts[id].sub}</small></button>`).join('')}</div>${m.more ? `<button class="allb" data-all>另外 ${m.more.length} 个文件${svg('right', 2.2)}</button>` : ''}`,
  ask: () => `<div class="askc"><b>要运行这条命令吗？</b><code>pnpm db:migrate</code><small>会修改本地数据库 storefront_dev</small><div><button data-a="no">拒绝</button><button data-a="yes">允许一次</button></div></div>`,
};
const agentName = { claude: 'Claude Code', codex: 'Codex', gemini: 'Gemini CLI' };
const chatNode = i => $(`.chatv[data-i="${i ?? term.at}"]`);
const chatOn = () => !!term.x?.t.chat && panesOf()[term.at]?.agent !== 'shell';
const toEnd = (n, smooth) => { const s = n && $('.cs', n); if (s) s.scrollTo({ top: 1e6, behavior: smooth && !calm.matches ? 'smooth' : 'auto' }); };
function chatPane(p, i) {
  if (p.agent === 'shell') return '';
  const t = term.x.t; return `<div class="chatv" data-i="${i}" style="left:${i * 100}%"><div class="cs"><div class="ct">${talkOf(t).map((m, k) => `<div class="mi2" data-k="${k}">${bits[m.k](m)}</div>`).join('')}</div></div><button class="glass tolast" aria-label="回到最新">${svg('down', 2.4)}</button><div class="cbar"><button class="glass cadd" aria-label="添加">${svg('plus', 2.2)}</button><div class="glass cin"><textarea class="ctext" rows="1" inputmode="none" placeholder="${t.state === 'ask' ? '拒绝，并说明怎么改' : '发给 ' + agentName[p.agent]}" aria-label="发消息">${esc(t.draft || '')}</textarea><button class="csend" aria-label="发送" ${t.draft ? '' : 'disabled'}>${svg('up', 2.4)}</button></div></div></div>`;
}
// 只重画变了的那几条；人在看上文时不拉回底部
const atEnd = () => { const n = $('.chatv .cs'); return !n || n.scrollHeight - n.scrollTop - n.clientHeight < 60; };
function chatSync(t, force) {
  if (!term.x || term.x.t !== t) return; const box2 = $('.chatv .ct'); if (!box2) return; const talk = talkOf(t), near = force || atEnd();
  $$('.mi2', box2).slice(talk.length).forEach(n => n.remove());
  talk.forEach((m, j) => { const old = $(`[data-k="${j}"]`, box2); if (old?.__m === m) return; const n = el(`<div class="mi2 new" data-k="${j}">${bits[m.k](m)}</div>`); n.__m = m; old ? old.replaceWith(n) : box2.append(n); });
  if (near) toEnd(chatNode(0), true); else jump();
}
const jump = () => { const n = $('.chatv .tolast'); if (n) n.classList.toggle('on', !atEnd()); };
const placeholders = () => { const i = $('.ctext'); if (i) i.placeholder = term.x.t.state === 'ask' ? '拒绝，并说明怎么改' : `发给 ${agentName[panesOf()[0].agent]}`; };
const grow = i => { i.style.height = 'auto'; const h = Math.min(112, Math.max(46, i.scrollHeight)); i.style.height = h + 'px'; i.style.overflowY = i.scrollHeight > 113 ? 'auto' : 'hidden'; };
const stamp = () => {
  $$('.chatv .mi2').forEach(n => n.__m = talkOf(term.x.t)[n.dataset.k]); $$('.ctext').forEach(i => i.value && grow(i));
  $$('.chatv .cs').forEach(n => n.onscroll = () => { term.x.t.top = atEnd() ? null : n.scrollTop; jump(); });
};
function talkSay(t, text, wait) { const talk = talkOf(t); if (!wait) { if (talk.at(-1)?.k === 'live') talk.pop(); } talk.push({ k: 'user', text, wait }); if (!wait) talk.push(t.now = { k: 'live', text: '正在思考' }); chatSync(t, true); }
// 排队的那条开始跑：去掉“排队中”，后面接上进行中
function talkStart(t) { const talk = talkOf(t), k = talk.findIndex(m => m.wait); if (k < 0) return; talk[k] = { ...talk[k], wait: false }; talk.splice(k + 1, 0, t.now = { k: 'live', text: '正在思考' }); chatSync(t); }
function talkReply(t, text) { const talk = talkOf(t), k = talk.indexOf(t.now); if (k < 0) return; if (t.now.k === 'live') { talk[k] = t.now = { k: 'say', text }; chatSync(t); } else { t.now.text = text; const n = term.x?.t === t && $(`.chatv [data-k="${k}"]`); if (n) { const near = atEnd(); n.innerHTML = bits.say(t.now); if (near) toEnd(chatNode(0)); } } }
function talkDone(t) { t.now = null; }
function talkAsk(t, yes, quiet) {
  const talk = talkOf(t), k = talk.findIndex(m => m.k === 'ask'); if (k >= 0) talk.splice(k, 1); talk.push(yes ? t.now = { k: 'live', text: '正在运行 pnpm db:migrate' } : { k: 'note', text: '已拒绝 pnpm db:migrate' }); if (!yes && !quiet) talk.push({ k: 'say', text: '好，先不运行。告诉我想怎么改。' }); chatSync(t, true); placeholders();
  if (yes) setTimeout(() => { const at = talk.indexOf(t.now); talk.splice(at, 1, { k: 'work', sum: '迁移完成', time: '0.42 秒', steps: [step('shell', '运行', 'pnpm db:migrate', '‹g:✓ 迁移完成› ‹d:1,204 行›')] }, { k: 'say', text: '两张表已经分开，订单页读取正常。' }); chatSync(t); }, 1690);
}

/* 切换：内容交叉淡入，底部的输入框和按键条交换位置 */
function drawMode() {
  const on = chatOn(), agent = panesOf()[term.at]?.agent !== 'shell', b = $('#term .mode'); $('#term').classList.toggle('chatting', on); $('#term .acts').classList.toggle('one', !agent);
  $('#track').classList.toggle('chat', !!term.x.t.chat); b.setAttribute('aria-label', on ? '切换到终端' : '切换到聊天'); if (b.dataset.on !== String(on)) { b.dataset.on = on; b.innerHTML = on ? svg('term', 1.8) : svg('chat', 1.8); }
}
function setMode(on) { if (term.x.t.chat === on) return; hideKb(); buzz(); term.x.t.chat = on; $('#track').classList.add('mix'); drawMode(); if (!on) $$('.pane').forEach(p => p.scrollTop = 1e6); setTimeout(() => $('#track').classList.remove('mix'), 420); }
$('#term .mode').onclick = () => setMode(!term.x.t.chat);
$('#track').addEventListener('click', e => {
  const ln = e.target.closest('.chatv [data-open]'); if (ln) return openArt(ln.dataset.open, ln); const v = e.target.closest('.chatv'), b = e.target.closest('button'); if (!v || !b) return; const t = term.x.t;
  if (b.classList.contains('wh')) { const n = b.closest('.mi2'), m = talkOf(t)[n.dataset.k]; m.open = !m.open; b.parentNode.classList.toggle('open', m.open); return buzz(4); }
  if (b.dataset.art) return openArt(b.dataset.art, $('.th', b));
  if (b.classList.contains('tolast')) return toEnd(v, true);
  if (b.dataset.all !== undefined) return openArts();
  if (b.dataset.a) return $('#ask .' + b.dataset.a).click();
  if (b.classList.contains('csend')) return chatSend(v);
  if (b.classList.contains('cadd')) menu(b, [{ icon: 'grid', label: '照片', go: () => notice('原型里不打开相册') }, { icon: 'compose', label: '文件', go: () => notice('原型里不打开文件') }, '-', { icon: 'cmd', label: '斜杠命令', go: () => { const i = $('.ctext', v); i.value = '/'; i.dispatchEvent(new Event('input', { bubbles: true })); focusInput(i, '发送'); } }], { up: true, left: true });
});
$('#track').addEventListener('focusin', e => { if (e.target.matches('.ctext') && kb.on !== e.target) { focusInput(e.target, '发送'); } });
$('#track').addEventListener('input', e => { if (!e.target.matches('.ctext')) return; const i = e.target; $('.csend', i.parentNode).disabled = !i.value.trim(); term.x.t.draft = i.value; grow(i); toEnd(i.closest('.chatv')); });
function chatSend(v) { const i = $('.ctext', v), s = i.value.trim(); if (!s) return; buzz(12); i.value = ''; i.dispatchEvent(new Event('input', { bubbles: true })); submit(s); }

/* ---------- 看产物：从卡片长成整页，往下拖收回去 ---------- */
const art = { p: 0, r: null, id: null, wide: false, src: null };
const artTop = () => css('--top') + 58;
function drawArt(p) {
  art.p = p; const n = $('#art'), k = clamp(p, 0, 1.03), s = lerp(art.r.w / W(), 1, k), y0 = artTop(), cutB = lerp(H() - y0 - art.r.h / (art.r.w / W()), 0, clamp(p));
  n.style.transform = `translate(${lerp(art.r.x, 0, k)}px,${lerp(art.r.y - y0 * s, 0, k)}px) scale(${s})`; n.style.clipPath = p >= 1 ? '' : `inset(${lerp(y0, 0, clamp(p * 2 - 1))}px 0 ${Math.max(0, cutB)}px 0 round ${lerp(20 / s, 46, clamp(p))}px)`;
  for (const c of ['.float', '.abar', '.atop']) $(c, n).style.opacity = clamp(p * 2 - 1); $('#dim').style.opacity = Math.max(clamp(sheet.p) * .32, clamp(p) * .3);
}
function openArt(id, from) {
  hideKb(); if (art.src && art.src !== from) art.src.style.visibility = ''; const a = arts[id], n = $('#art'); n.classList.remove('noting'); n.classList.toggle('ondark', !!a.dark); Object.assign(art, { id, r: from ? box(from) : { x: W() / 2 - 60, y: H() * .3, w: 120, h: 130 }, wide: false, src: from, pick: false }); n.hidden = false;
  n.innerHTML = `<div class="atop"></div><div class="aedge"></div><div class="page2">${frame(a, true)}</div><header class="float"><button class="glass round ax" aria-label="关闭">${svg('x', 2.1)}</button><div class="mid"><b>${a.name}</b><small>${a.sub}</small></div><button class="glass round am" aria-label="更多">${svg('dots')}</button></header><div class="abar"><div class="glass atools"><button data-t="pick" aria-label="批注">${svg('pencil', 1.8)}<span>批注</span></button><button data-t="wide" aria-label="电脑宽度">${svg('desktop', 1.7)}</button><button data-t="reload" aria-label="刷新">${svg('reload', 1.8)}</button></div><div class="glass anote"><textarea rows="1" inputmode="none" placeholder="这里想怎么改？" aria-label="批注"></textarea><button class="csend" aria-label="发送" disabled>${svg('up', 2.4)}</button></div></div>`;
  if (from) from.style.visibility = 'hidden'; artSize(); drawArt(0); spring('art', { from: 0, to: 1, response: .42, damping: .86, step: drawArt, done: () => drawArt(1) });
  $('.ax', n).onclick = () => closeArt();
  $('.am', n).onclick = e => menu(e.currentTarget, [{ icon: 'compose', label: '分享', go: () => notice('原型里不打开分享') }, { icon: 'globe', label: '在 Safari 中打开', go: () => notice('原型里不打开 Safari') }, '-', { head: '这个会话的产物' }, ...artsOf().map(x => ({ icon: arts[x].icon, label: arts[x].name, check: x === id, go: () => { const src = art.src; if (src) src.style.visibility = ''; openArt(x); drawArt(1); springs.get('art')?.stop(); } }))]);
  $('.atools', n).onclick = e => { const b = e.target.closest('button'); if (!b) return; buzz(4); if (b.dataset.t === 'wide') { art.wide = !art.wide; b.classList.toggle('on', art.wide); artSize(); } if (b.dataset.t === 'reload') { const f = $('iframe', n); f.srcdoc = f.srcdoc; $('.page2', n).animate([{ opacity: .2 }, { opacity: 1 }], 320); setPick(false); } if (b.dataset.t === 'pick') setPick(!art.pick); };
  const i = $('.anote textarea', n), go = $('.anote .csend', n); i.oninput = () => { go.disabled = !i.value.trim(); grow(i); }; i.onfocus = () => kb.on !== i && focusInput(i, '发送');
  go.onclick = () => { const s = i.value.trim(); if (!s) return; const what = art.what; closeArt(); setTimeout(() => { if (term.at !== 0) goPane(0); term.at = 0; term.x.t.chat || setMode(true); submit(`${a.name}的“${what}”：${s}`); }, 340); };
  let e0; pan($('.aedge', n), { start: (_, dx) => { if (dx <= 0) return false; springs.get('art')?.stop(); e0 = art.p; }, move: dx => drawArt(clamp(e0 - dx / W() * .8)), end: (dx, _, v) => dx + v * .2 > W() * .35 ? closeArt() : spring('art', { from: art.p, to: 1, response: .4, damping: .85, step: drawArt, done: () => drawArt(1) }) });
  pan($('.float', n), { axis: 'y', start: () => { springs.get('art')?.stop(); art.p0 = art.p; }, move: (_, dy) => drawArt(clamp(art.p0 - dy / (H() * .75))), end: (_, dy, __, v) => dy + v * .2 > 130 ? closeArt() : spring('art', { from: art.p, to: 1, response: .4, damping: .85, step: drawArt, done: () => drawArt(1) }) });
}
function closeArt() { hideKb(); setPick(false); if (art.src?.isConnected) art.r = (art.src.style.visibility = 'hidden', box(art.src)); spring('art', { from: art.p, to: 0, response: .36, damping: .96, step: p => drawArt(Math.max(0, p)), done: () => { if (art.src) art.src.style.visibility = ''; const n = $('#art'); n.hidden = true; n.innerHTML = ''; n.style.cssText = ''; $('#dim').style.opacity = clamp(sheet.p) * .32; } }); }
function artSize() { const f = $('#art iframe'), h = H() - artTop(), w = art.wide ? 1024 : W(), k = art.wide ? .62 : 1; f.style.width = w + 'px'; f.style.height = h / k + 'px'; f.style.transform = `scale(${k})`; $('#art').classList.toggle('wide', art.wide); }
function setPick(on) { const n = $('#art'); if (!$('.atools', n)) return; art.pick = on; $('[data-t=pick]', n).classList.toggle('on', on); n.classList.remove('noting'); n.style.setProperty('--lift', '0px'); $('iframe', n).contentWindow?.postMessage(on ? 'pick' : 'stop', '*'); if (on) notice('点一下要改的地方'); }
addEventListener('message', e => { if (!art.pick || e.source !== $('#art iframe')?.contentWindow || typeof e.data?.pick !== 'string') return; art.what = e.data.pick.split('\n')[0]; $('#art').classList.add('noting'); const i = $('.anote textarea', $('#art')); i.placeholder = `“${art.what.slice(0, 12)}”想怎么改？`; focusInput(i, '发送'); const f = $('#art iframe'), k = f.getBoundingClientRect().width / f.offsetWidth || 1, over = artTop() + (+e.data.b || 0) * k - $('#art .page2').scrollTop - (H() - kbH() - 74); $('#art').style.setProperty('--lift', -Math.max(0, over) + 'px'); });
const artsOf = () => talkOf(term.x.t).flatMap(m => m.k === 'art' ? [...m.ids, ...(m.more || [])] : m.k === 'say' ? [...m.text.matchAll(/\]\((\w+)\)/g)].map(x => x[1]) : []);

/* 链接和全部产物：网址、端口、路径走同一个入口 */
const local = p => ({ ...arts.web, sub: 'localhost:' + p });
function openLink(text, from) {
  const s = text.trim(), port = s.match(/^(?:https?:\/\/)?(?:(?:localhost|127\.0\.0\.1|100\.[\d.]+):)?(\d{2,5})(?:\/.*)?$/)?.[1];
  const file = Object.keys(arts).find(k => arts[k].sub === s || arts[k].name === s || arts[k].sub.endsWith('/' + s));
  if (port) { arts.port = port === '5173' ? arts.web : local(port); return openArt(port === '5173' ? 'web' : 'port', from); }
  if (file) return openArt(file, from); notice(/\.|\//.test(s) ? '原型里只能打开示例网址和文件' : '没认出来，试试 5173 或 data/payments.csv');
}
function openArts() {
  hideKb(); const s = $('#sheet'), ids = [...new Set(artsOf())], web = ids.filter(x => ['globe', 'link'].includes(arts[x].icon)), files = ids.filter(x => !web.includes(x)); s.hidden = false; subp = 0;
  const row = id => `<button class="set artr" data-art="${id}">${sq(arts[id].icon, { globe: '#0a84ff', link: '#5b61d6', image: '#1f9d63', table: '#1f9d63', code: '#5f636d' }[arts[id].icon] || '#d9731a')}<span>${arts[id].name}<small>${arts[id].sub}</small></span>${chev}</button>`, group = (t, l) => l.length ? `<div class="cap">${t}</div><div class="group">${l.map(row).join('')}</div>` : '';
  s.innerHTML = `<div class="pg"><div class="scroll body">${group('网页', web) + group('文件', files) || '<div class="none"><b>还没有产物</b>agent 写的文件和启动的网页会出现在这里</div>'}</div><div class="glass ss">${svg('link', 1.9)}<input inputmode="none" placeholder="网址、端口或文件路径" aria-label="打开网址、端口或文件路径"></div></div><div class="hd"><b>全部产物</b><button class="glass round close" aria-label="关闭">${svg('x', 2.1)}</button></div>`;
  const i = $('.ss input', s); $('.ss', s).onclick = () => kb.on !== i && focusInput(i, '打开'); s.onclick = e => { const b = e.target.closest('[data-art]'); if (b) openArt(b.dataset.art, $('.sq', b)); }; $('.close', s).onclick = () => closeSheet();
  i.__go = () => { const v = i.value; hideKb(); openLink(v); };
  dragSheet($('.hd', s), $('.body', s)); spring('sheet', { from: sheet.p, to: 1, response: .44, damping: .9, step: drawSheet });
}
