# Comet 对话格式 1

文件：`~/.comet/chats/<pid>.jsonl`，设了环境变量 `COMET_CHATS` 时放在它指的目录。UTF-8，每行一个 JSON 对象，以换行结束。
`<pid>` 是正在那个终端里运行的 agent 进程。

## 例子

```jsonl
{"type":"hello","format":1,"agent":"Acme Agent","cwd":"/Users/me/storefront","title":"给结账页加上 Apple Pay"}
{"type":"user","text":"给结账页加上 Apple Pay，再写一份测试报告。"}
{"type":"state","state":"working"}
{"type":"step","id":"t1","act":"edit","what":"src/checkout.css","old":"height: 40px;","new":"height: 48px;","state":"done"}
{"type":"step","id":"t2","act":"run","what":"npm test","why":"跑一遍测试","state":"running"}
{"type":"approve","question":"要运行这个命令吗？","what":"npm test","allow":"y","deny":"n"}
{"type":"state","state":"working"}
{"type":"step","id":"t2","state":"done","output":"12 passed"}
{"type":"artifact","path":"report.html"}
{"type":"say","id":"m1","add":"加好了，"}
{"type":"say","id":"m1","add":"测试 12/12 通过。","done":true}
{"type":"state","state":"idle"}
```

## 事件

没写“必填”的字段都可以省略。不认识的事件和字段会被跳过，所以以后加新事件不会弄坏旧版本。

| `type` | 字段 | 说明 |
|---|---|---|
| `hello` | `agent` 必填，`format`，`cwd`，`title` | 必须是第一行，且不超过 4,000 字节。`agent` 是界面上显示的名字，最多 40 字 |
| `user` | `text` 必填，`id`，`images`（图片路径的数组），`queued` | 用户说的话，不论从手机还是电脑输入。`queued: true` 表示还没轮到它；轮到时用同一个 `id` 再写一次 |
| `say` | `id`，`text` 或 `add`，`done` | agent 的回答，Markdown。`text` 是全文，会替换同 `id` 的旧内容；`add` 接在后面，用来逐段显示，最后一段带上 `done: true` |
| `step` | `id`，`act`，`what`，`why`，`tool`，`state`，`output`，`old`，`new`，`images` | 一次工具调用，见下 |
| `state` | `state` 必填：`working`、`idle`、`waiting` | 状态变化。也会收起批准卡片 |
| `approve` | `question` 必填，`what`，`allow`，`deny` | 请求批准，见下 |
| `question` | `id`，`questions` 必填 | 选择题：`[{"header","text","many","options":[{"label","about"}]}]`。目前手机上只显示题目，回答要在终端里选 |
| `answer` | `id` 必填，`answers` 必填 | 上面那题的答案：`[{"question","answer"}]`，`question` 和题目的 `text` 一致 |
| `artifact` | `path` 或 `url` | 值得打开看的成果。`path` 可以是相对 `cwd` 的路径；`url` 可以是 `http://localhost:5173/` |
| `title` | `text` | 对话标题 |
| `cwd` | `path` 必填 | 工作目录变了 |
| `compacted` | | 压缩过上下文 |
| `interrupted` | | 用户打断了这一轮 |
| `clear` | | 开始新对话，手机上清空 |

### `step`

- 开始时写一行，结束时用同一个 `id` 再写一行。第二行只写变了的字段，其余保留。
- `act`：`read`、`search`、`edit`、`create`、`run`、`web`、`delegate`（交给子 agent）、`other`。用 `other` 时写上 `tool`，显示工具名。
- `what`：文件路径、命令或搜索词。
- `state`：`running`（默认）、`done`、`failed`。
- `output`：输出的末尾，最多 4,000 字。
- `old`、`new`：改动前后的文字，手机上显示为对比。
- `images`：看过或截下的图片路径，数组，最多 20 张。
- 连续的步骤会合成一行摘要，点开看细节。
- 完成的 `create` 会自动成为产物；`edit` 只有网页、图片、文档等能预览的文件才会。`run` 的输出里有本机地址时，也会成为产物。

### `approve`

- 手机显示卡片：`question` 是问题，`what` 是要做的事，例如命令全文。
- 用户点“允许”时，Comet 把 `allow` 原样输入终端；点“拒绝”时输入 `deny`。默认是 `y` 和 `n`。要带回车就写 `"y\r"`，Esc 写 `"\u001b"`。
- 用户也可以在电脑上回答。不管在哪里回答的，之后都要写一行 `state`，卡片才会收起。
- 用户直接在手机上输入一句话时，Comet 先发 `deny`，约 0.35 秒后再输入那句话。

## 手机发来的话

- Comet 把文字输入终端，再发一个回车（`\r`）。
- agent 打开了括号粘贴（`ESC [ ? 2004 h`）时，文字包在 `ESC [ 200 ~` 和 `ESC [ 201 ~` 之间，多行也是一整条。没有打开时，文字里的换行会被当成多次回车，所以建议打开。
- 图片和文件先存到电脑上，发来的是路径。
- 手机上的停止键发送 Esc。
- agent 收到后自己写 `user` 事件；Comet 不会替它写。

## 读取方式

- Comet 约每 0.4 秒看一次文件大小，只取新增的整行。对话很长时先读最近约 1.5 MB，`hello` 总会单独读。
- 文件修改时间早于进程启动时间的，当作旧文件，不读。
- 同一个终端里如果有 Claude Code 或 Codex，以它们为准。
