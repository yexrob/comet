<p align="center"><a href="https://comet.ruovia.com/zh/"><img src="https://comet.ruovia.com/img/og.png?2" width="720" alt="Comet：人走开，终端跟着走。"></a></p>

# Comet

[English](README.md) | 简体中文

把电脑上的终端、Claude Code 和 Codex 带到 iPhone 上。看进度、批准命令、打开它们做好的网页和报告，需要时直接操作那台 Mac。介绍见 [comet.ruovia.com/zh](https://comet.ruovia.com/zh/)。

现在是 0.1.0 版，还没有安装包，需要自己构建。界面有中文和英文，默认跟随系统。

## 能做什么

- **会话一眼看完。** tmux、Rex、herdr 里的会话按项目排好，等你处理的会标出来。
- **对话或终端。** 同一个会话的两种看法。Comet 读的是 agent 自己的记录，不用重启，也不用改配置。
- **批准和回答。** 在手机上点一下，agent 接着干。
- **看它做好的东西。** 网页（包括 localhost）、Markdown、表格、Notebook、图片和代码。哪里不对，圈出来写一句话。
- **操作整台 Mac。** 在手机上看它的屏幕，直接控制；也可以只看一个窗口，按手机的形状排好；或者让手机自己当一块屏幕，要用的窗口都搬过来。

## 怎么连

|  | 扫码配对 | SSH |
| --- | --- | --- |
| 哪些电脑 | Mac | Mac 和 Linux |
| 电脑上要有 | 菜单栏里的 Comet | SSH 服务，以及 tmux、Rex 或 herdr |
| 屏幕 | HEVC，走同一条连接 | VNC，走 SSH 隧道，电脑上要打开屏幕共享 |

Mac 版 Comet 自带一个很小的 tmux，只在 Mac 上没有 tmux、Rex 和 herdr 时才用。

窗口管理器和它打架的话，菜单栏面板的“窗口命令”里可以写两条命令：动窗口之前跑一条，比如让它暂停；窗口放回之后再跑一条。

配对后手机和 Mac 直接相连，用 QUIC 和 TLS 1.3，双方只认对方的密钥。Comet 没有自己的服务器，也不做中转。不在同一个网络时，两边之间要有私有网络，比如 Tailscale。

## 构建

需要一台 Apple 芯片的 Mac、Xcode，以及 Rust 1.97 或更新的版本（用 1.100.1 构建过）。Comet 用 [nsh](https://github.com/longbridge/nsh) 0.10.0 构建：

```sh
curl -fsSL https://nsh.dev/install.sh | NSH_VERSION=v0.10.0 sh
git clone https://github.com/yexrob/comet.git
cd comet
```

安装脚本把 `nsh` 链接到 `~/.local/bin`，这个目录要在 `PATH` 里。每个应用第一次构建可能要半小时以上。

### Mac

```sh
sh crates/comet-host/tmux/build.sh
cd mac
nsh package --target macos --sign -
```

第一行构建要放进应用里的小 tmux。不做这一步应用也能用，但 Mac 上要有 tmux、Rex 或 herdr。

应用在 `mac/.nsh/out/Comet.app`。`--sign -` 是只给这台 Mac 用的临时签名，每次重新构建后，系统可能会再次询问屏幕录制和辅助功能的权限。换成自己的证书（`--sign "Apple Development: …"`）就不会。

### iPhone

在仓库根目录运行，不是在 `mac` 里：

```sh
rustup target add aarch64-apple-ios
nsh package --target ios --id <你的 bundle id> \
  --sign "Apple Development: …" --profile <描述文件>.mobileprovision
xcrun devicectl device install app --device <你的 iPhone> .nsh/out/Comet.ipa
```

描述文件要对应这个 bundle id，并包含你的 iPhone。免费的 Apple 账号装上后能用 7 天，到期要重新安装。

### 测试

```sh
cargo test --workspace
```

`net` 是内嵌 Tailscale 的试验，用 Go 写成。构建应用不需要它，也不需要 Go。先运行 `sh net/ios.sh` 再构建，iPhone 应用的“设置 → 通用”里会多一个开关，默认关闭：打开后，手机不装 Tailscale 应用，也能连上开着 Tailscale 的已配对 Mac。

## 目录

| 目录 | 是什么 |
| --- | --- |
| `src` | iPhone 应用，也是 Mac 应用里的窗口 |
| `mac` | Mac 菜单栏应用 |
| `crates/comet-core` | 电脑、会话、agent 和对话 |
| `crates/comet-link` | 配对，以及手机和 Mac 之间的连接 |
| `crates/comet-host` | 连接在 Mac 这一端的部分 |
| `crates/comet-term` | 终端：Ghostty 的内核，用 GPU 画 |
| `crates/comet-screen`、`comet-video` | 远程桌面 |
| `crates/comet-mosh` | `mosh-server` 的客户端 |
| `net`、`crates/comet-tailnet` | 内嵌 Tailscale，试验 |
| `skills/comet-chat` | 让别的 agent 在 Comet 里显示成对话 |

## 许可和致谢

Comet 以 [AGPL-3.0-only](LICENSE) 许可。

- 终端的内核是 [Ghostty](https://ghostty.org) 的 `libghostty-vt`。
- Mac 应用里可以带上 [tmux](https://github.com/tmux/tmux)（ISC），用到了 libevent、utf8proc 和 jemalloc。它们的许可证和 tmux 放在一起，在应用数据目录的 `tools` 里。
- Mac 上的键盘和鼠标控制部分参考了 [TailRemote](https://github.com/LewisOrton/tailremote)（AGPL-3.0），见 `crates/comet-host/src/desk/hands.rs`。
- 带上 `net` 里那个试验构建的 iPhone 应用，包含 [Tailscale](https://github.com/tailscale/tailscale) 的 `tsnet`（BSD-3-Clause）。
- 字体是 JetBrains Mono（OFL 1.1）和 Symbols Nerd Font（MIT），许可证在 `crates/comet-term/fonts`。
- Claude、Codex、Gemini 的标志属于 Anthropic、OpenAI 和 Google。Comet 与它们没有隶属关系，与 Apple、Ghostty、Rex、herdr、tmux、Tailscale 也没有。
