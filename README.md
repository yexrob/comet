<p align="center"><a href="https://comet.ruovia.com"><img src="https://comet.ruovia.com/img/og-en.png?2" width="720" alt="Comet: Walk away. Your terminal follows."></a></p>

# Comet

English | [简体中文](README.zh-CN.md)

Your computer's terminals, Claude Code and Codex, on your iPhone. Check progress, approve commands, open the pages and reports they make, and take over the Mac when you need to. See it at [comet.ruovia.com](https://comet.ruovia.com).

Comet is at version 0.1.0. There is no download yet: you build it yourself. The interface is in English and Chinese, and follows the system's language.

## What it does

- **Sessions at a glance.** Every session in tmux, Rex or herdr, sorted by project, with a mark on those that wait for you.
- **Chat or terminal.** Two views of the same session. Comet reads what the agent records, so nothing has to be restarted or reconfigured.
- **Approvals and questions.** Answer them on the phone, and the agent goes on.
- **What the agent made.** Web pages (also on localhost), Markdown, tables, notebooks, images and code. Mark a spot and say what to change.
- **The whole Mac.** See and control its screen from the phone, pick one window and have it made to fit, or let the phone be a display of its own with the windows you use on it.

## Connecting

|  | Scan to pair | SSH |
| --- | --- | --- |
| Computers | Mac | Mac and Linux |
| On the computer | Comet in the menu bar | An SSH server, and tmux, Rex or herdr |
| Screen | HEVC over the same connection | VNC inside SSH, with Screen Sharing turned on |

Comet for Mac brings a small tmux of its own. It uses that only when the Mac has neither tmux, Rex nor herdr.

If a window manager gets in the way, the menu bar panel has “Window commands”: one is run before Comet moves windows, for example to pause it, and one once they are back.

A paired phone and Mac talk directly over QUIC with TLS 1.3, and each accepts only the key it knows. Comet has no server or relay of its own. Away from home, the two need a private network between them, such as Tailscale.

## Building

You need a Mac with Apple silicon, Xcode, and Rust 1.97 or later (built with 1.100.1). Comet is built with [nsh](https://github.com/longbridge/nsh) 0.10.0:

```sh
curl -fsSL https://nsh.dev/install.sh | NSH_VERSION=v0.10.0 sh
git clone https://github.com/yexrob/comet.git
cd comet
```

The installer links `nsh` into `~/.local/bin`, which has to be in your `PATH`. The first build of each app can take half an hour or more.

### Mac

```sh
sh crates/comet-host/tmux/build.sh
cd mac
nsh package --target macos --sign -
```

The first line builds the small tmux that goes into the app. Without it the app works too, but needs tmux, Rex or herdr on the Mac.

The app is `mac/.nsh/out/Comet.app`. `--sign -` signs it for this Mac only. macOS may then ask again for Screen Recording and Accessibility after each build. With a certificate of your own (`--sign "Apple Development: …"`) it remembers.

### iPhone

In the root of the repository, not in `mac`:

```sh
rustup target add aarch64-apple-ios
nsh package --target ios --id <your.bundle.id> \
  --sign "Apple Development: …" --profile <your>.mobileprovision
xcrun devicectl device install app --device <your iPhone> .nsh/out/Comet.ipa
```

The provisioning profile has to match the bundle id and list your iPhone. With a free Apple account the app runs for 7 days, then has to be installed again.

### Tests

```sh
cargo test --workspace
```

`net` is an experiment with an embedded Tailscale, written in Go. You don't need it, or Go, to build the apps. With `sh net/ios.sh` run first, the iPhone app gets a switch for it under Settings → General, off by default: the phone then reaches a paired Mac that runs Tailscale without the Tailscale app.

## Where things are

| Folder | What it is |
| --- | --- |
| `src` | The iPhone app, which is also the Mac app's window |
| `mac` | The Mac's menu bar app |
| `crates/comet-core` | Computers, sessions, agents and chats |
| `crates/comet-link` | Pairing and the connection between phone and Mac |
| `crates/comet-host` | The Mac's side of it |
| `crates/comet-term` | The terminal: Ghostty's emulator, drawn on the GPU |
| `crates/comet-screen`, `comet-video` | Remote desktop |
| `crates/comet-mosh` | A client for `mosh-server` |
| `net`, `crates/comet-tailnet` | The embedded Tailscale, an experiment |
| `skills/comet-chat` | Lets another agent appear as a chat in Comet |

## License and credits

Comet is licensed under [AGPL-3.0-only](LICENSE).

- The terminal is [Ghostty](https://ghostty.org)'s `libghostty-vt`.
- Keyboard and mouse control on the Mac follows [TailRemote](https://github.com/LewisOrton/tailremote) (AGPL-3.0) in part; see `crates/comet-host/src/desk/hands.rs`.
- The Mac app can carry [tmux](https://github.com/tmux/tmux) (ISC), built with libevent, utf8proc and jemalloc. Their licenses are put beside it, in `tools` in the app's data folder.
- An iPhone app built with the experiment in `net` carries [Tailscale](https://github.com/tailscale/tailscale)'s `tsnet` (BSD-3-Clause).
- The fonts are JetBrains Mono (OFL 1.1) and Symbols Nerd Font (MIT). Their licenses are in `crates/comet-term/fonts`.
- The Claude, Codex and Gemini marks belong to Anthropic, OpenAI and Google. Comet is not affiliated with them, nor with Apple, Ghostty, Rex, herdr, tmux or Tailscale.
