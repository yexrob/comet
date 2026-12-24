# 远程画面方案（2026-12-22 调研）

| 方案 | 电脑端要装什么 | 画面 | 手机端要做什么 | 协议 |
|---|---|---|---|---|
| **苹果高性能屏幕共享** | 不用装，打开“屏幕共享”即可（Apple 芯片，macOS 14+） | HEVC，UDP；协议标志为 60 fps，局域网模式 4:4:4；另有轻量模式，别人实测为 30 fps、4:2:0 | 自己实现协议，系统硬件解码 | 协议是逆向得到的；可参考 vicinia（MIT） |
| **TailRemote** | 约 0.5 MB 的主机程序（macOS 13+ / Windows / Linux Wayland） | 标准 WebRTC，HEVC/H.264，自称最高 120 fps | WebRTC 客户端 + 它的 HTTP 信令 | AGPL-3.0 |
| **Sunshine + Moonlight** | Sunshine 主机程序 | HEVC/H.264/AV1，为游戏做的低延迟；macOS 主机较弱，有 M1 Pro 上只到 90 fps 的报告 | Moonlight 协议客户端 | GPL-3.0 |
| **RustDesk** | 完整客户端 | 通用远程控制，自带打洞和中继 | 接它的私有协议，依赖面很大 | AGPL-3.0 |
| **普通 VNC** | 不用装 | 逐块压缩图，帧率低 | 已写好（`rfb.rs`） | 开放标准 |

## 弱网（同日补充，改变了下面的决定）
- **Tailscale 只管连得上，不管画面不卡。** 它负责打洞、换网不断线、打不通时中继。隧道不补丢包，也不调视频码率。走 DERP 中继时外层是 TCP，丢一个包后面全等。
- **普通 VNC 会卡**：TCP 加逐块图片，丢包就堵。
- **苹果高性能模式**：UDP 加 HEVC，局域网好；弱网恢复偏慢。vicinia 记录：家里 Wi-Fi + WireGuard 六分钟，14 次恢复里 6 次用了 1.26–4.46 秒；另一次 VPN 会话的 Internet 档是 30 fps、最高 6 Mbps，且没观察到主机主动降码率。
- **TailRemote**：代码里有丢包重传（NACK/RTX）、按延迟和丢包估带宽（TWCC/GCC）、匀速发送，另有 3 Mbps / 30 fps 省流档。作者自测 3% 丢包 + 80 ms 时约 40 fps，未经第三方验证。没有前向纠错，也没有中继。

## 决定
手机端做成可替换的画面通道，按电脑上有什么、网络怎样来选：
1. **局域网或好网络下的 Mac：苹果高性能模式。** 电脑端不装东西。
2. **经常在外面用、或 Windows / Linux：TailRemote。** 用户自己装；装了就在弱网时优先用它。原先放在第二阶段、只给 Windows / Linux，现在提前，Mac 也支持。信令按公开行为自己实现，不复制 AGPL 代码。
3. **普通 VNC 保底。**

先做一次实测再定默认值：同一台 Mac、同一部手机，在局域网、蜂窝直连、DERP 中继三种网络下比较 1 和 2 的帧率、卡顿时长、操作到画面的延迟。

高性能模式可以请求一块虚拟屏，尺寸由手机决定，所以有“铺满手机”和“Mac 原来的比例”两种显示。

## 还没证实的
- 没有在 iPhone 13 Pro 上跑过：A15 硬件解码 4:4:4 是否可用、发热、实际帧率。不行就请求轻量模式（4:2:0）。
- UDP 5900–5902 不能走 SSH 隧道，要求手机到 Mac 的 UDP 直接可达；经中继时的表现未知。
- vicinia 只声明支持 macOS 27.3+；在 27.0.1 上能否协商成功要实测。
- 使用虚拟屏时，Mac 自己的屏幕会不会变黑、锁屏界面的条纹，要实测。
- 协议不是苹果公开的，系统更新可能改动它，所以必须保留 VNC 保底。

## 参考
- https://github.com/danielebufarini/vicinia（MIT）
- https://github.com/renegadelink/iShareScreen（AGPL，只看协议事实）
- https://support.apple.com/guide/remote-desktop/apdf8e09f5a9/mac
- https://github.com/LewisOrton/tailremote
- https://github.com/LizardByte/Sunshine ，https://github.com/LizardByte/Sunshine/issues/2745
- https://github.com/rustdesk/rustdesk

## 2026-12-22：增加电脑端，内置 Tailscale 和 TailRemote

用户改了“电脑上不放我们自己的东西”这条。短期范围只有远程画面和控制；终端仍走 SSH，不装电脑端也能用。

**Tailscale：** 用官方 `tsnet`（BSD-3）。它在 App 进程内运行，不需要 VPN 权限。`libtailscale` 的 C 接口没有 `ListenPacket`，画面要走 UDP，所以需要写一层很薄的 Go 封装，直接用 `tsnet.Server.ListenPacket`。

**TailRemote（AGPL-3.0）：**
- 它要求系统装有官方 Tailscale，并明确拒绝 userspace 模式（`TSAccess.swift`），所以不能原样接到内嵌的 Tailscale 上。
- 它有不依赖 Tailscale 的 Direct Network 模式（令牌登录）。打算让我们的程序把 tailnet 流量转给本机的它，待验证。
- 作者不接受外部补丁。需要改代码时只能自己维护一份分支。

**许可（已定）：** Comet 以 AGPL-3.0 开源，电脑端可以直接使用和修改 TailRemote 的代码，保留原作者声明。手机端不放它的代码，避免以后上架 App Store 时的许可冲突。

**编译结果：** libtailscale（tailscale.com v1.106.3）的 iOS 和 macOS 库都能编出来；最小 iOS 程序约 20 MB，压缩后约 7.7 MB。

**未验证：** 上述转发能否跑通、tsnet 在 iPhone 上的内存和耗电、经 tsnet 收 60 帧画面的开销。

**中转已跑通（`net/`）：** 电脑端的内嵌节点转发信令，并为每次会话在 tailnet 上开一个 UDP 端口接到 TailRTC；TailRemote 不用改。用真实的 TailRTC 引擎、两个内嵌节点和本机测试控制服务器跑，5 秒收到 300 帧，6,600 个包零丢失，约 12 Mbps。这是同一台 Mac 内的结果，画面是假数据，不代表真实网络和 iPhone 的表现。

权限：只有已配对的设备能连；只开放画面、控制、显示器和剪贴板接口；画面端口只收发起会话的那台手机的包。TailRemote 的令牌不离开电脑。

## 2026-12-22：改为自研，以上选型只作参考

用户决定：装了电脑端就全部走电脑端，屏幕用自己的采集、编码和传输，不用 macOS 屏幕共享，也不打包 TailRemote。

- **一条连接：** QUIC（`crates/comet-link`），双方密钥在扫码时互认。终端（内嵌的 SSH 服务）、对话、产物、画面和输入都走它。换网络时连接迁移，不重新登录。
- **画面：** ScreenCaptureKit → VideoToolbox HEVC → QUIC 数据报；丢包时用手机已收到的画面做参考重发一帧，不等整张关键帧。手机端硬件解码，零拷贝交给 GPU。码率由手机的到达情况决定。
- **TailRemote：** 只在电脑端的键鼠注入里参考并注明出处，手机端没有它的代码。
- **没有电脑端的电脑：** 手动填 SSH；屏幕仍走 VNC；tmux 在有 `mosh-server` 时走真正的 Mosh 协议（`crates/comet-mosh`），UDP 不通就退回 SSH。Rex 和 herdr 仍走 SSH。
- **即时回显：** 延迟超过 25 ms 时，打的字先显示，等电脑确认；没有回显的地方（密码）不显示。
- **还没做：** 内嵌 Tailscale（现在用系统里的 Tailscale 或局域网）、声音、推送。
