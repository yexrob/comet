# 聊天模式和产物预览

2026-12-22 调研。本机版本：Claude Code 2.1.354，Codex 0.179.0。原型在 `site/chat.js`。

## 结论

可以做。聊天和终端是同一个会话的两种看法，随时切换，不重启 agent。

**不靠解析终端画面来还原对话。** 画面会重绘、折行，还会随版本变。对话内容读 agent 自己的结构化记录；输入仍写进原来的终端。读不到记录时退回终端。

## 每个 agent 给了什么

| | Claude Code | Codex |
|---|---|---|
| 找到会话 | `~/.claude/sessions/<pid>.json` 有会话 ID、目录和状态。本机 5 个活动会话都能对上记录文件 | app-server 的 `thread/list`、`thread/read` |
| 对话内容 | `~/.claude/projects/*/<会话 ID>.jsonl`，通过 SSH 持续读 | app-server 推送 `item/started`、`item/agentMessage/delta`、`item/completed` 等 |
| 逐字显示 | 记录文件是异步写的，会晚一点。要逐段显示需加 `MessageDisplay` hook | 有 |
| 发消息 | 写进终端 | `turn/start`；中途插话 `turn/steer` |
| 停止 | 终端里按 esc | `turn/interrupt` |
| 批准命令 | 默认在终端里按键；加 `PermissionRequest` hook 后可以直接回答 | 服务端发 `item/commandExecution/requestApproval` 等请求，客户端回答 |

已验证：能连上 Codex 后台服务的本地 socket（WebSocket），并列出会话。
未验证：直接在终端里启动的 Codex 是否一定由后台服务承载。本机的 4 个终端 Codex 在同一目录，按目录只能找到 2 个候选，无法一一对应。可靠做法是由 Comet 用 `codex --remote unix://` 启动，待试。

## 中间层

```rust
trait Agent {
    fn detect(&self, pane: &PaneInfo) -> Option<SessionRef>;      // 这个分屏里跑的是不是我
    fn events(&self, s: &SessionRef, from: Cursor) -> EventStream; // 历史加实时
    fn can(&self, s: &SessionRef) -> Abilities;                    // 流式、批准、插话、换模型…
    async fn act(&self, s: &SessionRef, a: Action) -> Result<()>;  // 发送、停止、批准、回答
}
enum Event { User, Text, Step, Diff, Artifact, Approval, Question, Status, Unknown }
```

- 界面只认识 `Event`，不认识具体 agent。`can` 没有的能力，界面不显示对应按钮。
- `Unknown` 折叠成一行原文，不丢弃也不报错。这些记录格式不是稳定接口，版本更新可能会变。
- 每个中间层附带脱敏的样本文件做测试。
- `act` 默认写进终端。只有确认界面正停在对应提示上时才发按键，避免误批准。
- 第一批：Claude Code、Codex。其他 agent 用 ACP（Agent Client Protocol）接一个通用中间层，但 ACP 会话由 Comet 启动，不能接管已经在终端里跑的会话。
- 状态：优先读 OSC 7501（vibe42 用的公开格式，Claude Code 自带），再退回到记录文件和画面规则。

**默认不改用户的 agent 配置。** hook 能带来逐段显示和直接批准，作为可选的开关，写入前先给用户看改动。

## 界面实现

全部用 nsh 原生控件，不套网页：消息流用虚拟列表（贴底、往上看时不拉回），正文用 `TextView`（Markdown），输入用系统输入框。只有产物用网页视图。
数据在 Rust 后台线程读取并转成统一事件（`crates/comet-core/src/chat/`），界面在 `src/chat.rs`。

怎么从一个分屏找到它的会话（在电脑上用一段 `sh` 脚本完成，不需要安装任何东西）：

- 从 Rex、tmux、herdr 取分屏的进程号或终端设备，再看那个终端里跑着什么。
- **Claude Code：** `~/.claude/sessions/<进程号>.json` 写着会话编号，对应 `~/.claude/projects/*/<编号>.jsonl`。切换会话也能跟上。
- **Codex：** 会话文件由后台服务写，终端里的进程不直接指向它。依次按这三条认：进程自己打开的会话文件；启动参数里的会话编号；启动后 20 秒内在同一目录新建的唯一一个会话。有多个候选就当作没有，避免看着 A 却把字打进 B。
  已知缺口：在 Codex 里用 `/new` 或 `/resume` 换会话后认不出来；看不到它在等批准。
- 记录里大半是截图和内部日志，在电脑端先去掉再传。

已对本机 5 个 Claude 会话、4 个 Codex 会话只读验证。

## 正在做什么

对话末尾显示 agent 此刻的步骤、用时、本轮用时和步数，每秒走一次。产物不列在这里，都在“⋯ → 全部产物”。

- **后台任务和子 agent（只有 Claude Code）：** 从 `backgroundTaskId` 或 `isAsync` 的结果得知开始，从 `<task-notification>` 或 `TaskStop` 得知结束。早于这次启动的不算。卡片每 3 秒读一次记录的末尾；点开后每秒读一次：子 agent 显示它自己的对话，命令显示输出。只能看，不能单独停止。
- **停止：** 向终端发 Esc。等它停下之前不发第二次，因为连按两次在有的 agent 里是别的意思。
- **保活：** 连上后依次读好各 agent 的对话（配对 12 个，SSH 4 个，中继 2 个）。看过的终端留着画面。分屏本身只在它在前面时才接管，否则电脑上的窗口会一直是手机大小。

## 图片和文件

- **对话里：** Claude 记录里的图片按需取，不随对话一起传。
- **发送：** 先传到电脑的临时目录，作为路径粘贴给 agent；手机上显示缩略图或文件卡片，不显示路径。
- **终端里：** 支持 Kitty 图片协议，包括 tmux 的 passthrough 包装。走 Mosh 时没有：Mosh 在服务器上解析屏幕，只同步文字格子，图片序列到不了手机。配对的电脑不走 Mosh。

## 产物预览

范围：文件、电脑上起的本地网页、能点开的普通链接，种类尽量多。

| 类型 | 做法 | 状态 |
|---|---|---|
| 普通链接 | 应用内网页视图，不留登录状态 | 已写 |
| 本地网页（localhost:5173） | 手机端开本地端口，经 SSH 转发 | 已写 |
| HTML、SVG，连同旁边的图片、脚本、样式 | 手机端的本机文件服务（`comet-core/src/serve.rs`）加网页视图 | 已验证 |
| 图片 | 同上 | 已写 |
| PDF、Word、Excel、PPT、Pages、Numbers、Keynote、RTF | 同上。iOS 的网页视图自己能显示这些格式 | 已写，待在 iPhone 上确认 |
| 音频、视频 | 同上，支持拖动进度（分段读取） | 已写，待在 iPhone 上确认 |
| Markdown | `TextView` | 已写 |
| CSV、TSV | 转成表格，表头固定，最多 2000 行 | 已写 |
| Jupyter 笔记本 | 转成 Markdown，含图片输出 | 已写 |
| 代码、日志、JSON | 等宽文字 | 已写 |
| USDZ 等 3D 模型 | 需要 Quick Look | 待写 |
| 其他（压缩包等） | 不预览，提供保存和分享 | 待写 |

- **发现：** 从写文件步骤、回答里的链接和路径、命令输出里的本地端口得到。终端里的链接也能点开。
- **批注：** 点页面上一处，写一句话，作为消息发给 agent。用 `web_view` 的脚本注入和消息通道实现。

安全边界：
- 产物当作不可信内容。每个产物用独立来源、不留登录状态，不给原生能力。
- 本地服务只监听回环地址，地址带随机令牌。
- 网页只能读到打开的那个文件所在目录及以下，且只限网页会用到的类型。隐藏文件、符号链接、没有扩展名的文件（如密钥）一律拒绝。
- 批注脚本传回的文字只当文字用，由用户点发送。

## 参考 vibe42

它的 0.18 版支持 9 个 agent 在聊天和终端之间切换；不写 hook、不改配置，靠 OSC 7501、包装程序和本地记录。产物分文件预览和端口预览两种。我们沿用“不重启、不改配置”的原则。它要求电脑上装它的后台程序，Comet 的聊天和预览只用 SSH。

## 别的 agent 怎么接入（2026-12-22）

- 公开格式：`skills/comet-chat/references/format.md`。agent 把对话逐行写进 `~/.comet/chats/<进程号>.jsonl`，手机发来的话照常从终端输入。读取在 `crates/comet-core/src/chat/open.rs`，文档里的例子就是它的测试样本。
- 给 agent 用的 skill：`skills/comet-chat/`，带 Python 写入模块、检查命令和一个示例 agent。
- 已用示例 agent 走通：发消息、批准、逐段回答（`tests/open-chat.test.tsx`）。还没有接过真实的第三方 agent。
- 缺口：会话列表和标题的图标只认识内置名单里的程序，其他 agent 仍显示终端图标；选择题只能看，要在终端里答。
