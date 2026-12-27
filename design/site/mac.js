/* 设计稿里的那台 Mac：应用、窗口和它们里面的内容。都是编的 */

Object.assign($icons, {
  bag: '<path d="M5 9.2h14l1 10.3H4zM8.6 9.2V7.7a3.4 3.4 0 0 1 6.8 0v1.5"/>',
  cup: '<path d="M5 8h11v6.5a4.5 4.5 0 0 1-4.5 4.5h-2A4.5 4.5 0 0 1 5 14.5zM16 10h1.3a2.7 2.7 0 0 1 0 5.4H16"/>',
  book: '<path d="M6 4.5h12v15H6zM9.5 4.5v15M12.5 8.5h3"/>',
  lamp: '<path d="M8.3 4.5h7.4l3 7.5H5.3zM12 12v7M8.5 19.5h7"/>',
  bowl: '<path d="M4 11h16a8 8 0 0 1-5 7.3V20H9v-1.7A8 8 0 0 1 4 11zM9 7.8c0-1.5 1.5-1.5 1.5-3M13.5 7.8c0-1.5 1.5-1.5 1.5-3"/>',
  cal: '<rect x="4" y="5.5" width="16" height="14.5" rx="3"/><path d="M4 10h16M8.5 3.5v3.5M15.5 3.5v3.5"/>',
  music: '<path d="M9 17.5V6l10-2v11.5"/><circle cx="6.7" cy="17.5" r="2.3"/><circle cx="16.7" cy="15.5" r="2.3"/>',
  calc: '<rect x="5.5" y="3.5" width="13" height="17" rx="3"/><path d="M9 8h6M9 12.5h.01M12 12.5h.01M15 12.5h.01M9 16h.01M12 16h.01M15 16h.01"/>',
  map: '<path d="m4 6.5 5.3-2 5.4 2 5.3-2v13l-5.3 2-5.4-2-5.3 2zM9.3 4.5v13M14.7 6.5v13"/>',
  mail: '<rect x="3.5" y="5.5" width="17" height="13" rx="3"/><path d="m4.5 7.5 7.5 6 7.5-6"/>',
  menubar: '<rect x="3.5" y="4.5" width="17" height="15" rx="3"/><path d="M3.5 9h17M6.5 6.8h2M10.5 6.8h2"/>',
  fitw: '<rect x="7" y="3.5" width="10" height="17" rx="2.6"/><path d="M11 17.8h2"/>',
  signal: '<path d="M5 18.5v-3M9.7 18.5V12M14.3 18.5V8.5M19 18.5v-13"/>',
  folder: '<path d="M3.5 7.5a2 2 0 0 1 2-2h4l2 2.2h7a2 2 0 0 1 2 2v7.3a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z"/>',
  spread: '<rect x="4" y="4.5" width="7" height="6.5" rx="1.8"/><rect x="13" y="4.5" width="7" height="6.5" rx="1.8"/><rect x="4" y="13" width="7" height="6.5" rx="1.8"/><rect x="13" y="13" width="7" height="6.5" rx="1.8"/>',
});

const APPS = {
  web: { name: '浏览器', icon: 'globe', a: '#5db4ff', b: '#1667e6', menus: ['文件', '编辑', '显示', '历史', '书签', '窗口', '帮助'] },
  code: { name: '编辑器', icon: 'code', a: '#4b5266', b: '#1a1e28', menus: ['文件', '编辑', '选择', '显示', '运行', '窗口', '帮助'] },
  notes: { name: '备忘录', icon: 'compose', a: '#ffdc6b', b: '#f0a30e', menus: ['文件', '编辑', '格式', '显示', '窗口', '帮助'] },
  files: { name: '文件', icon: 'folder', a: '#7fd0ff', b: '#2d8cf0', menus: ['文件', '编辑', '显示', '前往', '窗口', '帮助'] },
  mail: { name: '邮件', icon: 'mail', a: '#6cc6ff', b: '#1f74ee' }, cal: { name: '日历', icon: 'cal', a: '#ff8a7d', b: '#e23b32' },
  music: { name: '音乐', icon: 'music', a: '#ff7a94', b: '#ea2f56' }, table: { name: '表格', icon: 'table', a: '#5fdc8c', b: '#149a4c' },
  pic: { name: '预览', icon: 'image', a: '#a9b7ff', b: '#5a63e6' }, calc: { name: '计算器', icon: 'calc', a: '#6b7080', b: '#2a2d36' },
  map: { name: '地图', icon: 'map', a: '#8be0a4', b: '#25a56a' }, set: { name: '系统设置', icon: 'gear', a: '#c3c8d2', b: '#7c8391' },
};
for (const a of Object.values(APPS)) a.menus ??= ['文件', '编辑', '显示', '窗口', '帮助'];
const SHUT = ['mail', 'cal', 'music', 'table', 'pic', 'calc', 'map', 'set'];
const aic = (id, z = 26) => `<i class="aic" style="--z:${z}px;--a:${APPS[id].a};--b:${APPS[id].b}">${svg(APPS[id].icon, 1.9)}</i>`;

// f 是它在 Mac 屏幕上原来的位置，min 是它肯缩到的最窄宽度（点）
const WINS = {
  orders: { app: 'web', title: '订单', f: [64, 62, 900, 640], min: 500 },
  code: { app: 'code', title: 'CheckoutSheet.tsx', f: [560, 118, 820, 640], min: 400 },
  notes: { app: 'notes', title: '发布清单', f: [1010, 78, 380, 500], min: 340 },
  deploy: { app: 'web', title: '部署记录', f: [180, 300, 780, 520], min: 500 },
  files: { app: 'files', title: 'storefront', f: [86, 430, 600, 380], min: 420 },
  cal: { app: 'cal', title: '2026年12月', f: [620, 226, 790, 590], min: 760 },
};

const GOODS = [['帆布托特包', 'TOTE', 'bag', '#f0e4cf', '#8b6a35', 168], ['陶瓷马克杯', 'MUG', 'cup', '#dfeaf6', '#3b6ea8', 88], ['线装笔记本', 'BOOK', 'book', '#e9e3f6', '#6a51b0', 56], ['黄铜台灯', 'LAMP', 'lamp', '#fbe9c8', '#a87312', 420], ['胡桃木碗', 'BOWL', 'bowl', '#f3dfd5', '#a2563a', 239]];
const ORDERS = [...Array(46)].map((_, i) => { const g = GOODS[(i * 3 + (i >> 2)) % 5], q = i % 7 === 3 ? 2 : 1; return { n: 2318 - i, g, q, cost: g[5] * q, sent: ![0, 2, 3, 5, 8, 13, 21, 30, 38].includes(i), day: i < 6 ? '今天' : i < 14 ? '昨天' : `12月${20 - (i - 14 >> 3)}日` }; });

const wbar = (inner, dark) => `<div class="wtb${dark ? ' dk' : ''}"><u></u><u></u><u></u>${inner}</div>`;
const address = url => `<span class="wnav">${svg('left', 2)}${svg('right', 2)}</span><span class="wurl">${svg('lock', 2)}${url}</span><span class="wnav one">${svg('plus', 2)}</span>`;

const PAGES = {
  orders: () => `${wbar(address('localhost:5173/orders'))}<div class="wsc"><div class="wct pg"><div class="shop"><b>Storefront</b><span class="on">订单</span><span>商品</span><span>客户</span><span>设置</span></div>
    <div class="ph"><h2>订单</h2><p>共 46 笔，<span class="left">9</span> 笔等发货</p></div>
    <div class="tools"><div class="sf" data-act="field">${svg('search', 2)}<span class="tx"></span><i class="car"></i></div><div class="chips">${['全部', '等发货', '已发货'].map((c, i) => `<button data-act="chip" data-n="${i}">${c}</button>`).join('')}</div></div>
    <div class="ords">${ORDERS.map(o => `<div class="ord" data-row="${o.n}" data-sku="${o.g[1].toLowerCase()} ${o.n}"><i class="pic2" style="background:${o.g[3]};color:${o.g[4]}">${svg(o.g[2], 1.7)}</i><div class="nm"><b>${o.g[0]}${o.q > 1 ? ` × ${o.q}` : ''}</b><span>#${o.n} · ${o.g[1]}</span></div><em>${o.day}</em><strong>¥${o.cost}</strong><button data-act="ship" data-n="${o.n}">发货</button></div>`).join('')}</div></div></div><div class="wask" hidden><div><b>新版本准备好了</b><p>重新载入后，没保存的改动会丢掉。</p><span><button data-act="ask" data-n="0">稍后</button><button data-act="ask" data-n="1">重新载入</button></span></div></div>`,

  deploy: () => `${wbar(address('localhost:5173/deploys'))}<div class="wsc"><div class="wct pg"><div class="shop"><b>Storefront</b><span>订单</span><span>商品</span><span class="on">部署</span></div><div class="ph"><h2>部署记录</h2><p>staging，最近 30 次</p></div>
    <div class="deps">${[...Array(30)].map((_, i) => { const s = i === 0 ? 'going' : [4, 11, 19].includes(i) ? 'bad' : 'ok'; return `<div class="dep"><u class="${s}"></u><div><b>${['加上 Apple Pay 按钮', '拆分订单表', '统一按钮圆角', '修正运费四舍五入', '更新德语价格页', '图片改成按需加载'][i % 6]}</b><span>${(0xa41c9e3 - i * 7919331 >>> 0).toString(16).slice(0, 7)} · ${i === 0 ? '正在部署' : s === 'bad' ? '失败，已回退' : `用时 ${38 + (i * 13) % 41} 秒`}</span></div><em>${i === 0 ? '刚刚' : i < 9 ? i * 2 + ' 小时前' : Math.ceil(i / 6) + ' 天前'}</em></div>`; }).join('')}</div></div></div>`,

  code: () => `${wbar(`<b>CheckoutSheet.tsx</b>`, true)}<div class="wrow"><div class="side"><h6>STOREFRONT</h6>${['src', 'checkout', 'ApplePayButton.tsx', 'CardForm.tsx', 'CheckoutSheet.tsx', 'usePaymentIntent.ts', 'usePaymentRequest.ts', 'orders', 'theme', 'package.json', 'README.md'].map((f, i) => `<p style="padding-left:${[0, 14, 28, 28, 28, 28, 28, 14, 14, 0, 0][i] + 14}px" class="${i === 4 ? 'on' : ''}">${f}</p>`).join('')}</div>
    <div class="wsc"><pre class="wct">${paintCode(CODE)}</pre></div></div>`,

  notes: () => `${wbar('<b>发布清单</b>')}<div class="wsc"><div class="wct nt"><h2>发布清单</h2><p class="when">12月25日 9:12</p><h4>上线前</h4>${TODO.slice(0, 7).map(todo).join('')}<h4>上线后</h4>${TODO.slice(7).map((t, i) => todo(t, i + 7)).join('')}<h4>备注</h4>${['回退只要重新部署上一个版本，不用动数据库。支付密钥这次没有换。', '周五下午不发版。真的要发，先在群里说一声。'].map((t, i) => `<p data-act="line" data-n="${i}">${t}<span class="ed" data-n="${i}"></span></p>`).join('')}</div></div>`,

  files: () => `${wbar('<b>storefront</b><span class="wnav one">' + svg('search', 2) + '</span>')}<div class="wsc"><div class="wct fl">${[['src', '今天 9:06'], ['public', '昨天 18:40'], ['tests', '昨天 17:22'], ['migrations', '12月22日'], ['design', '12月20日'], ['checkout-report.html', '今天 8:51'], ['package.json', '今天 8:47'], ['pnpm-lock.yaml', '今天 8:47'], ['README.md', '12月18日'], ['tsconfig.json', '12月2日'], ['vite.config.ts', '12月2日'], ['playwright.config.ts', '11月29日'], ['.env.example', '11月20日'], ['LICENSE', '10月8日']].map(([n, d], i) => `<div class="fr">${svg(i < 5 ? 'folder' : 'files', 1.6)}<b>${n}</b><em>${d}</em></div>`).join('')}</div></div>`,
};
const EVENTS = [[0, 10, 1, '周会', '#2f6fed'], [0, 14, 2, '设计评审', '#9a4fd0'], [1, 9.5, 1, '和商家通话', '#c8641a'], [1, 15, 1.5, '结账页走查', '#2f6fed'], [2, 11, 1, '牙医', '#1c8a4c'], [2, 14, 3, '写迁移脚本', '#2f6fed'], [3, 10, 1, '一对一', '#9a4fd0'], [3, 16, 1, 'staging 演练', '#d23f37'], [4, 10, 1, '发布前检查', '#d23f37'], [4, 14, 1.5, 'Apple Pay 验收', '#2f6fed'], [4, 18.5, 2, '圣诞晚饭', '#1c8a4c'], [5, 11, 2, '逛书店', '#1c8a4c'], [6, 9, 1.5, '跑步', '#c8641a']];
PAGES.cal = () => `${wbar(`<b>2026年12月</b><span class="cseg"><i>日</i><i class="on">周</i><i>月</i><i>年</i></span>`)}<div class="cdays"><s></s>${[...'一二三四五六日'].map((d, i) => `<span class="${i === 4 ? 'on' : ''}">周${d}<b>${21 + i}</b></span>`).join('')}</div>
    <div class="wsc"><div class="wct cgrid">${[...Array(15)].map((_, i) => `<p style="top:${i * 62}px">${8 + i}:00</p>`).join('')}<div>${EVENTS.map(([d, h, n, t, c]) => `<span style="left:${d / 7 * 100}%;top:${(h - 8) * 62 + 8}px;height:${n * 62 - 3}px;--c:${c}">${t}</span>`).join('')}</div></div></div>`;
const blank = id => `${wbar(`<b>${APPS[id].name}</b>`)}<div class="wsc"><div class="wct bk">${aic(id, 72)}<b>${APPS[id].name}</b><p>${[...Array(5)].map((_, i) => `<i style="width:${[92, 78, 86, 64, 72][i]}%"></i>`).join('')}</p></div></div>`;

const TODO = ['两条付款路径都跑通测试', '迁移在 staging 上演练过一次', '价格页的德语翻译过一遍', '更新日志写好', '客服知道 Apple Pay 上线', '监控面板加上支付失败率', '通知设计确认最终截图', '看十分钟错误日志', '抽查三笔真实订单', '关掉旧的付款入口', '回访两个试用商家', '归档这张清单'];
const todo = (t, i) => `<button class="td" data-act="todo" data-n="${i}"><i>${svg('check', 3)}</i>${t}</button>`;

const CODE = `import { useState } from 'react'
import { Sheet } from '@/ui/sheet'
import { ApplePayButton } from './ApplePayButton'
import { CardForm } from './CardForm'
import { usePaymentIntent } from './usePaymentIntent'
import { usePaymentRequest } from './usePaymentRequest'

type Props = {
  total: number
  open: boolean
  onDone: (id: string) => void
}

// 先试 Apple Pay，设备不支持就只剩银行卡
export function CheckoutSheet({ total, open, onDone }: Props) {
  const canPay = usePaymentRequest(total)
  const { confirm, state } = usePaymentIntent()
  const [error, setError] = useState('')

  async function pay(method: string) {
    setError('')
    try {
      const { id } = await confirm(method, total)
      onDone(id)
    } catch (e) {
      setError(message(e))
    }
  }

  return (
    <Sheet open={open} title="确认订单">
      <Summary total={total} />
      {canPay && (
        <ApplePayButton
          busy={state === 'paying'}
          onPay={() => pay('apple-pay')}
        />
      )}
      {canPay && <Divider label="或者用银行卡" />}
      <CardForm
        disabled={state === 'paying'}
        onSubmit={() => pay('card')}
      />
      {error && <Alert text={error} />}
    </Sheet>
  )
}

function Summary({ total }: { total: number }) {
  return (
    <dl className="summary">
      <dt>帆布托特包</dt>
      <dd>{money(total)}</dd>
      <dt>运费</dt>
      <dd>{money(0)}</dd>
      <dt>合计</dt>
      <dd>{money(total)}</dd>
    </dl>
  )
}

function Divider({ label }: { label: string }) {
  return (
    <div className="divider" role="separator">
      <span>{label}</span>
    </div>
  )
}

// 给人看的话，不把服务器的原文甩出去
function message(e: unknown) {
  if (e instanceof DeclinedError) {
    return '这张卡没有通过，换一张试试'
  }
  if (e instanceof TimeoutError) {
    return '银行没有回应，钱还没有扣'
  }
  return '没有付成功，请再试一次'
}

const money = (cents: number) =>
  new Intl.NumberFormat('zh-CN', {
    style: 'currency',
    currency: 'CNY',
  }).format(cents / 100)`;
function paintCode(s) {
  return s.split('\n').map((l, i) => `<span class="ln2" data-act="line" data-n="${i}"><u>${i + 1}</u>${esc(l).replace(/(\/\/.*$)|('[^']*'|"[^"]*")|\b(import|from|export|function|const|return|if|await|async|try|catch|type|new|instanceof|number|string|boolean|unknown|void)\b|(&lt;\/?[A-Za-z]\w*)|(\b\d+\b)/g, (m, c, q, k, t) => `<i class="${c ? 'd' : q ? 'g' : k ? 'p' : t ? 'c' : 'o'}">${m}</i>`) || ''}<span class="ed" data-n="${i}"></span></span>`).join('');
}

const winHtml = (id, css = '') => `<div class="mwin w-${WINS[id]?.app || 'any'} w-${id}" data-w="${id}" style="${css}">${PAGES[id]?.() || blank(id)}</div>`;
const rect = ([x, y, w, h]) => `left:${x}px;top:${y}px;width:${w}px;height:${h}px;`;
const menuBar = (app, tall) => `<div class="mbar" data-app="${app}">${comet}<b>${APPS[app].name}</b>${(APPS[app].menus || []).map(m => `<span>${m}</span>`).join('')}<em>${tall ? '' : '12月25日 周五 '}9:41</em></div>`;
const comet = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="8.5" cy="15.5" r="4" fill="currentColor" stroke="none"/><path d="M12.5 11.5 20 4M13.8 15.5l4.2-4.2M8.5 10.2l4.2-4.2"/></svg>';
const dockHtml = z => `<div class="mdock" style="--z:${z}px">${['files', 'web', 'code', 'notes', 'cal', 'mail', 'music', 'set'].map(a => aic(a, z).replace('<i ', `<i data-app="${a}" `)).join('')}</div>`;
