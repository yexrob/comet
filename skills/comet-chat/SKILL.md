---
name: comet-chat
description: 让一个终端里的 AI agent 接入 Comet 手机端的聊天界面（Chat UI）。当用户要让自己的 agent、CLI 或某个 agent 的插件/hook 在 Comet 里显示成对话、步骤、批准卡片和产物时使用；也用于排查接入后手机上仍只显示终端的问题。Claude Code 和 Codex 已内置支持，不需要它。
---

# 接入 Comet 的聊天界面

Comet 显示终端里的 agent 时，如果能读到结构化的对话，就用聊天界面，否则显示终端。
接入只需要做两件事，不用装服务，也不用开端口：

1. **写：** agent 把对话逐行追加到 `~/.comet/chats/<自己的进程号>.jsonl`。
2. **读：** 手机发来的话照常从终端输入，agent 原来怎么读键盘就怎么读。

动手前先读 [references/format.md](references/format.md)，那里有全部事件和一份完整例子。

## 步骤

1. **找到接入点。** 按这个顺序选：
   - agent 是用户自己的代码：在消息、工具调用、状态变化的地方直接写事件。
   - agent 有插件或 hook：在插件里写。进程号要用 agent 主进程的，不是 hook 子进程的。
   - 两者都没有：另写一个程序跟读 agent 自己的会话记录并转成这个格式，仍以 agent 的进程号命名。
   - 不要解析终端画面来还原对话。
2. **写文件。** Python 可以直接用 [scripts/comet_chat.py](scripts/comet_chat.py)，没有第三方依赖。其他语言照着写，约 40 行。
3. **接上这几件事**，按重要程度：`hello` → `user` 和 `say` → `state` → `step` → `approve` → `artifact`。
4. **检查文件：** `python3 scripts/comet_chat.py check ~/.comet/chats/<进程号>.jsonl`，要求没有错误。
5. **在手机上看：** 在 Rex、tmux 或 herdr 的分屏里运行 agent，用 Comet 打开那个分屏。
   先想看效果，运行 `python3 scripts/demo_agent.py`，它是一个假 agent，不联网、不改文件。

## 必须遵守

- 文件权限 `0600`，目录 `0700`。里面是完整对话。
- 不写入密钥、环境变量、图片的 base64。命令输出只保留末尾 4,000 字。
- 一次写入一整行，以换行结束，只追加不改写。要改已有内容，就用同一个 `id` 再写一行。
- 写失败不能影响 agent 本身：捕获错误，然后停止写。
- 退出时删除自己的文件。
- `approve` 里的按键必须和 agent 当时真正接受的按键一致。写错会让“允许”变成别的操作。
- 改动用户的 agent 配置（hook、插件）之前，先给用户看改动并得到同意。

## 手机上还是显示终端

- 进程号不对：`ps -t <终端> -o pid=,comm=` 里必须有这个进程，且它还在运行。
- 文件比进程旧：Comet 会当成以前同号进程留下的，不读。
- 文件最后一行没有换行：Comet 认为还没写完，会一直等。
- 用户在那个分屏里手动切到了终端：在右上角切回聊天。
