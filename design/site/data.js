// 全部是虚构内容。终端文字的标记：‹颜色:文字›
const $icons = {
  // 24 格线性图标，自绘，粗细接近系统符号
  laptop: '<path d="M5 6.8A1.8 1.8 0 0 1 6.8 5h10.4A1.8 1.8 0 0 1 19 6.8V16H5zM2.5 18.2h19"/>',
  desktop: '<rect x="3" y="4" width="18" height="12.5" rx="2"/><path d="M9 20h6M12 16.5V20"/>',
  server: '<rect x="3.5" y="4.5" width="17" height="6.5" rx="1.8"/><rect x="3.5" y="13" width="17" height="6.5" rx="1.8"/><path d="M7 7.8h.01M7 16.2h.01"/>',
  studio: '<rect x="3" y="7.5" width="18" height="9" rx="2.2"/><path d="M6.5 13h.01M9.5 13h.01M16.5 13h1"/>',
  dots: '<g fill="currentColor" stroke="none"><circle cx="5" cy="12" r="1.9"/><circle cx="12" cy="12" r="1.9"/><circle cx="19" cy="12" r="1.9"/></g>',
  plusc: '<circle cx="12" cy="12" r="8.7"/><path d="M12 8.2v7.6M8.2 12h7.6"/>',
  files: '<path d="M13.5 3.5H8.3A2.3 2.3 0 0 0 6 5.8v9.9A2.3 2.3 0 0 0 8.3 18h7.9a2.3 2.3 0 0 0 2.3-2.3V8.5z"/><path d="M13.5 3.5v5h5M3.5 8.5v9.7a2.3 2.3 0 0 0 2.3 2.3h8.5"/>',
  image: '<rect x="3.5" y="4.5" width="17" height="15" rx="2.8"/><circle cx="8.7" cy="9.5" r="1.5"/><path d="m4 17 5-4.5 3.5 3 3-2.7 4.7 4.2"/>',
  table: '<rect x="3.5" y="4.5" width="17" height="15" rx="2.8"/><path d="M3.5 9.5h17M3.5 14.5h17M10 9.5v10"/>',
  code: '<path d="m8 7.5-4.5 4.5L8 16.5M16 7.5l4.5 4.5-4.5 4.5M13.5 5.5l-3 13"/>',
  link: '<path d="M10 14a4 4 0 0 0 5.7 0l3.2-3.2a4 4 0 0 0-5.7-5.7L12 6.3M14 10a4 4 0 0 0-5.7 0l-3.2 3.2a4 4 0 0 0 5.7 5.7l1.2-1.2"/>',
  chat: '<path d="M12 4.3c5 0 8.7 3.1 8.7 7.2s-3.7 7.2-8.7 7.2c-1 0-2-.1-2.9-.4L4.5 20.2l1.1-3.7c-1.5-1.3-2.3-3-2.3-5 0-4.1 3.7-7.2 8.7-7.2z"/><path d="M8.3 11.6h.01M12 11.6h.01M15.7 11.6h.01" stroke-width="2.2"/>',
  term: '<rect x="3" y="4.5" width="18" height="15" rx="3.2"/><path d="m7.3 9.3 2.9 2.7-2.9 2.7M12.5 15h4"/>',
  plus: '<path d="M12 4.5v15M4.5 12h15"/>',
  down: '<path d="m5 9 7 7 7-7"/>', right: '<path d="m9 5 7 7-7 7"/>', left: '<path d="M15 4.5 7.5 12l7.5 7.5"/>',
  updown: '<path d="m7.5 9 4.5-4.5L16.5 9M7.5 15l4.5 4.5 4.5-4.5"/>',
  x: '<path d="m5.5 5.5 13 13M18.5 5.5l-13 13"/>', check: '<path d="m4.5 12.5 5 5 10-11"/>',
  search: '<circle cx="10.5" cy="10.5" r="6.7"/><path d="m15.5 15.5 5.2 5.2"/>',
  lines: '<path d="M3 7h18M6 12h12M9 17h6"/>',
  eye: '<path d="M2 12c2.4-4.4 5.9-6.6 10-6.6S19.6 7.6 22 12c-2.4 4.4-5.9 6.6-10 6.6S4.4 16.4 2 12z"/><circle cx="12" cy="12" r="3.6"/><circle cx="12" cy="12" r="1.5" fill="currentColor"/>',
  gear: '<circle cx="12" cy="12" r="7"/><circle cx="12" cy="12" r="8.9" stroke-width="2.3" stroke-linecap="butt" pathLength="24" stroke-dasharray="1 1"/><circle cx="12" cy="12" r="2"/><path d="M12 10V5M13.7 13l4.4 2.5M10.3 13l-4.4 2.5"/>',
  newsession: '<rect x="6.5" y="9" width="14" height="11" rx="2.2"/><path d="M8.5 6h10M10.5 3.2h6"/><circle cx="6" cy="18" r="4" fill="currentColor" stroke="none"/><path d="M6 16.2v3.6M4.2 18h3.6" stroke="var(--knock)" stroke-width="1.3"/>',
  pencil: '<path d="m4 20 1.2-4.5L16.5 4.2a1.7 1.7 0 0 1 2.4 0l.9.9a1.7 1.7 0 0 1 0 2.4L8.5 18.8z"/>',
  reload: '<path d="M19.5 12a7.5 7.5 0 1 1-2.5-5.6M17.3 2.6v4.2H13"/>',
  grid: '<rect x="4" y="4" width="6.8" height="6.8" rx="1.6"/><rect x="13.2" y="4" width="6.8" height="6.8" rx="1.6"/><rect x="4" y="13.2" width="6.8" height="6.8" rx="1.6"/><rect x="13.2" y="13.2" width="6.8" height="6.8" rx="1.6"/>',
  splith: '<rect x="3.5" y="5" width="17" height="14" rx="2.6"/><path d="M12 5v14"/>',
  splitv: '<rect x="3.5" y="5" width="17" height="14" rx="2.6"/><path d="M3.5 12h17"/>',
  trash: '<path d="M4.5 6.5h15M9 6.5V4.2h6v2.3M6.2 6.5l.9 13.3h9.8l.9-13.3M10 10.5v5.5M14 10.5v5.5"/>',
  cmd: '<path d="M9 9h6v6H9zM9 9H6.5A2.5 2.5 0 1 1 9 6.5zM15 9V6.5A2.5 2.5 0 1 1 17.5 9zM15 15h2.5a2.5 2.5 0 1 1-2.5 2.5zM9 15v2.5A2.5 2.5 0 1 1 6.5 15z"/>',
  compose: '<path d="M12.5 5H6.8A2.3 2.3 0 0 0 4.5 7.3v9.9a2.3 2.3 0 0 0 2.3 2.3h9.9a2.3 2.3 0 0 0 2.3-2.3v-5.7"/><path d="m10 14 .6-2.7 7.8-7.8 2.1 2.1-7.8 7.8z"/>',
  keyboard: '<rect x="2.5" y="6" width="19" height="12" rx="2.6"/><path d="M6 9.6h.01M9 9.6h.01M12 9.6h.01M15 9.6h.01M18 9.6h.01M6 12.2h.01M9 12.2h.01M12 12.2h.01M15 12.2h.01M18 12.2h.01M8 15h8"/>',
  up: '<path d="M12 19.5v-15M5.5 11 12 4.5 18.5 11"/>',
  tab: '<path d="M3.5 12H17M12 6.5 17.5 12 12 17.5M20.5 6v12"/>',
  cursor: '<path d="m6 3.5 12.5 9.2-5.7.9 3.2 5.9-2.3 1.2-3.1-6L6 18.6z"/>',
  hand: '<path d="M8.5 12.5V5.7a1.5 1.5 0 0 1 3 0V11V4.5a1.5 1.5 0 0 1 3 0V11V6a1.5 1.5 0 0 1 3 0v8.5a6 6 0 0 1-6 6c-3 0-4.3-1.5-5.7-4L4 13.2a1.5 1.5 0 0 1 2.5-1.5z"/>',
  zoom: '<path d="M14 4.5h5.5V10M10 19.5H4.5V14M19.5 4.5l-6 6M4.5 19.5l6-6"/>',
  wifi: '<path d="M3 9.5a13 13 0 0 1 18 0M6.2 13a8.5 8.5 0 0 1 11.6 0M9.3 16.4a4 4 0 0 1 5.4 0"/><path d="M12 19.5h.01" stroke-width="2.6"/>',
  lock: '<rect x="5.5" y="10.5" width="13" height="9.5" rx="2.4"/><path d="M8.3 10.5V7.7a3.7 3.7 0 0 1 7.4 0v2.8"/>',
  shift: '<path d="M12 4 4 12.5h4V19h8v-6.5h4z"/>', del: '<path d="M8 5.5h11a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H8L2.5 12zM11 9.5l5 5M16 9.5l-5 5"/>',
  globe: '<circle cx="12" cy="12" r="8.8"/><path d="M3.2 12h17.6M12 3.2c5 5 5 12.6 0 17.6M12 3.2c-5 5-5 12.6 0 17.6"/>',
  qr: '<path d="M4 8.500V6a2 2 0 0 1 2-2h2.500M15.500 4H18a2 2 0 0 1 2 2v2.500M20 15.500V18a2 2 0 0 1-2 2h-2.500M8.500 20H6a2 2 0 0 1-2-2v-2.500M8 8h3v3H8zM13.500 8H16v2.500h-2.500zM8 13.500h2.500V16H8zM13.500 13.500h.01M16 16h.01M13.500 16h.01M16 13.500h.01"/>'.replaceAll('.500', '.5'),
  bell: '<path d="M6 16.5V11a6 6 0 0 1 12 0v5.5l1.5 1.5h-15zM10 20.5h4"/>',
};
const svg = (n, w = 1.8) => `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="${w}" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${$icons[n]}</svg>`;

const burst = [...Array(12)].map((_, i) => { const a = i * Math.PI / 6, r = i % 2 ? 7.4 : 8.6; return `M${12 + 1.6 * Math.cos(a)} ${12 + 1.6 * Math.sin(a)}L${12 + r * Math.cos(a)} ${12 + r * Math.sin(a)}`; }).join('');
const knot = [...Array(6)].map((_, i) => `<path transform="rotate(${i * 60} 12 12)" d="M8.1 9.8 14 6.4a3.7 3.7 0 0 1 5.3 4.3" />`).join('');
const glyphs = {
  claude: `<path d="${burst}" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"/>`,
  codex: `<g fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">${knot}</g>`,
  gemini: '<path d="M12 2.5c.9 5.6 3.9 8.6 9.5 9.5-5.6.9-8.6 3.9-9.5 9.5-.9-5.6-3.9-8.6-9.5-9.5 5.6-.9 8.6-3.9 9.5-9.5z" fill="currentColor"/>',
  shell: '<path d="m5 7 5.5 5L5 17M12.5 17.5h7" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/>',
};
const glyph = a => `<svg viewBox="0 0 24 24" aria-hidden="true">${glyphs[a]}</svg>`;

const T = {
  checkout: `‹o:✻› 欢迎回到 ‹b:Claude Code›
  ‹d:目录 ~/code/storefront›

‹d:> 给结账页加上 Apple Pay，银行卡表单保留›
‹d:  作为后备，两条路径都写测试。›

● 我会在银行卡表单上方加一个 Apple Pay 按钮，
  只在设备支持付款时显示。

‹g:●› ‹b:Grep›("usePaymentRequest")
  ‹d:⎿  找到 3 个文件›

‹g:●› ‹b:Read›(src/checkout/CheckoutSheet.tsx)
  ‹d:⎿  读取 214 行›

‹g:●› ‹b:Write›(src/checkout/ApplePayButton.tsx)
  ‹d:⎿  写入 58 行›

‹g:●› ‹b:Update›(src/checkout/CheckoutSheet.tsx)
  ‹d:⎿›  18 处新增，3 处删除
‹n:     42    <Sheet open={open}>›
‹add:     43 +    {canPay && (›
‹add:     44 +      <ApplePayButton onPay={confirm} />›
‹add:     45 +    )}›
‹del:     46 -    <CardForm onSubmit={pay} />›
‹add:     46 +    <CardForm onSubmit={confirm} />›

‹g:●› ‹b:Bash›(pnpm vitest run checkout)
  ‹d:⎿›  ‹g:✓ 12 passed› ‹d:(1.38s)›

● 支持的设备会显示 Apple Pay，其他设备仍走银行
  卡表单。接下来连接支付意图，让面板能确认订单。

‹o:✳ 正在连接支付意图…› ‹d:(1m 12s)›`,
  dev: `‹d:Last login: Tue Dec 22 09:12:47 on ttys004›
‹c:storefront› ‹d:on› ‹p:main› ‹d:via› ‹g:v22.11›
‹g:❯› pnpm dev

  ‹g:VITE v7.2›  ready in ‹b:312 ms›

  ‹g:➜›  Local:   ‹c:http://localhost:5173/›
  ‹g:➜›  Network: ‹c:http://100.64.0.12:5173/›

‹d:09:14:02› ‹c:[vite]› hmr update ‹d:/src/checkout/CheckoutSheet.tsx›
‹d:09:14:31› ‹c:[vite]› hmr update ‹d:/src/checkout/ApplePayButton.tsx›
‹d:09:15:08› ‹c:[vite]› hmr update ‹d:/src/checkout/ApplePayButton.tsx›
‹d:09:16:44› ‹c:[vite]› hmr update ‹d:/src/checkout/index.css›`,
  migrate: `‹b:OpenAI Codex›  ‹d:~/code/storefront›

‹d:> 把订单表拆成订单和付款两张表›

● 迁移脚本已写好，旧数据会保留在
  ‹c:orders_legacy›，出问题可以直接切回来。

  ‹g:+› db/migrations/0042_split_payments.sql
  ‹g:+› db/schema/payments.ts
  ‹y:~› db/schema/orders.ts

‹d:────────────────────────────────────────›
 ‹b:要运行这条命令吗？›

   ‹y:pnpm db:migrate›

 ‹d:会修改本地数据库 storefront_dev›`,
  tokens: `‹o:✻› ‹b:Claude Code›  ‹d:~/code/design-system›

‹d:> 把按钮圆角统一到新的比例›

‹g:●› ‹b:Update›(tokens/radius.json)
  ‹d:⎿›  6 处新增，9 处删除

‹g:●› ‹b:Bash›(pnpm build && pnpm test)
  ‹d:⎿›  ‹g:✓ 148 passed› ‹d:(6.02s)›

● 完成。24 个组件改用新的圆角比例，视觉回归
  没有差异。

‹d:✻ 用时 2m 08s›`,
  deploy: `‹c:~/infra› ‹p:release›
‹g:❯› ./deploy status

  ‹b:服务›          ‹b:版本›     ‹b:副本›   ‹b:状态›
  api           v218     4/4    ‹g:正常›
  worker        v218     2/2    ‹g:正常›
  web           v217     3/3    ‹g:正常›
  scheduler     v218     1/1    ‹g:正常›

‹d:上次部署 18 分钟前›`,
  logs: `‹c:~/infra› ‹p:release›
‹g:❯› kubectl logs -f deploy/api --tail 12

‹d:09:38:11› ‹g:200› GET  /v1/orders        ‹d:18ms›
‹d:09:38:11› ‹g:200› GET  /v1/orders/9f21   ‹d:9ms›
‹d:09:38:12› ‹g:201› POST /v1/payments      ‹d:64ms›
‹d:09:38:14› ‹y:429› GET  /v1/search        ‹d:2ms›
‹d:09:38:14› ‹g:200› GET  /healthz          ‹d:1ms›
‹d:09:38:17› ‹g:200› GET  /v1/orders        ‹d:21ms›`,
  translate: `‹c:✦ Gemini›  ‹d:~/code/marketing›

‹d:> 把定价页翻译成日语和德语›

● 正在处理 pricing.de.json
  语气保持和首页一致，价格与税务说明不改写。

  ‹g:✓› pricing.ja.json   ‹d:86 条›
  ‹y:…› pricing.de.json   ‹d:31 / 86 条›`,
  shell: `‹d:Last login: Tue Dec 22 08:47:10 on ttys011›`,
};
const pane = (agent, text, dir) => ({ agent, text, dir, input: '', at: 0, history: [] });
const hosts = [
  { id: 'studio', name: 'Studio', icon: 'studio', route: '直连 · 8 ms', sessions: [
    { name: 'storefront', src: 'Rex', tabs: [
      { title: '给结账页加上 Apple Pay', path: '~/code/storefront', agent: 'claude', state: 'work', time: '1 分钟', status: '正在连接支付意图：src/checkout/usePaymentIntent.ts，随后重跑结账测试', panes: [pane('claude', T.checkout, 'storefront'), pane('shell', T.dev, 'storefront')] },
      { title: '拆分订单表', path: '~/code/storefront', agent: 'codex', state: 'ask', time: '3 分钟', status: '要运行 pnpm db:migrate 吗？', panes: [pane('codex', T.migrate, 'storefront')] },
      { title: 'fish', path: '~/code/storefront', agent: 'shell', state: '', time: '1 小时', panes: [pane('shell', T.dev, 'storefront')] },
    ] },
    { name: 'design-system', src: 'tmux', tabs: [
      { title: '统一按钮圆角', path: '~/code/design-system', agent: 'claude', state: 'done', unread: true, time: '6 分钟', panes: [pane('claude', T.tokens, 'design-system')] },
    ] },
  ] },
  { id: 'staging', name: 'staging-1', icon: 'server', route: '中继 · 41 ms', sessions: [
    { name: 'deploys', src: 'tmux', tabs: [
      { title: 'zsh', path: '~/infra', agent: 'shell', state: '', time: '18 分钟', panes: [pane('shell', T.deploy, 'infra'), pane('shell', T.logs, 'infra')] },
    ] },
  ] },
  { id: 'air', name: 'MacBook Air', icon: 'laptop', route: '直连 · 12 ms', sessions: [
    { name: 'marketing', src: 'herdr', tabs: [
      { title: '翻译定价页', path: '~/code/marketing', agent: 'gemini', state: 'work', time: '2 分钟', status: '正在翻译 pricing.de.json（31 / 86 条），完成后检查术语表', panes: [pane('gemini', T.translate, 'marketing')] },
      { title: '整理图片素材', path: '~/code/marketing', agent: 'claude', state: 'done', time: '昨天', panes: [pane('claude', T.tokens, 'marketing')] },
    ] },
  ] },
];
// 二维码只是示意图案，不能扫
function qr(n = 25) { let seed = 7, r = ''; const rnd = () => (seed = seed * 16807 % 2147483647) / 2147483647, eye = (x, y) => (x < 8 && y < 8) || (x > n - 9 && y < 8) || (x < 8 && y > n - 9); for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) if (!eye(x, y) && rnd() < .5) r += `<rect x="${x + .06}" y="${y + .06}" width=".88" height=".88" rx=".3"/>`; const f = (x, y) => `<rect x="${x + .5}" y="${y + .5}" width="6" height="6" rx="1.900" fill="none" stroke="currentColor"/><rect x="${x + 2}" y="${y + 2}" width="3" height="3" rx=".9"/>`.replace('1.900', '1.9'); return `<svg viewBox="0 0 ${n} ${n}" fill="currentColor" role="img" aria-label="配对二维码示意">${r}${f(0, 0)}${f(n - 7, 0)}${f(0, n - 7)}</svg>`; }
