# RCRemote 使用说明

RCRemote 用于控制 Windows 电脑。Windows 便携版打开后会监听入站连接，退出时会停止监听。点击 × 缩到托盘会继续接受连接。可从「设置 → 关闭窗口时」更改这一行为，或右键单击托盘图标退出。连接码含令牌，只交给你授权的人。

## Linux 和 macOS 主控端

- **Linux x64** 下载并解压 `rcr-client-linux-x64.tar.gz`，在桌面环境下运行 `./rcr-client`。需要 OpenGL 和 glibc 2.35 或更新版本。在 X11 上需要 `libxkbcommon-x11`（Ubuntu 和 Debian 的包名为 `libxkbcommon-x11-0`）。中文字体可使用系统的 `fonts-noto-cjk`。剪贴板需要 X11，或支持 data-control 协议的 Wayland 合成器。
- **Apple Silicon（macOS 12 或更新版本）** 下载 Apple Silicon 的 ZIP，解压后打开 `RCRemote.app`。安装包使用临时签名，尚未经过 Apple 公证。
- **Intel Mac** 已停止更新，v1.5.0 是最后一版。[下载 Intel Mac v1.5.0](https://github.com/Computerization/RCRemote/releases/download/v1.5.0/rcr-client-macos-x64.zip)
- 主控端首页支持粘贴 Windows 被控端生成的直连或中继连接码。连接后点击画面即可发送键鼠输入，也可同步文本剪贴板和拖入文件。被控端使用 Windows 图形版，音频播放适用于 Windows 主控端。

Windows x64 supports controller, host and relay roles. Linux x64 and macOS on Apple Silicon provide graphical controllers. Linux also has standalone relay builds. The final Intel Mac release is v1.5.0.

## macOS 被控与联调

含 macOS 被控功能的构建需要在已登录的 macOS 12.3 或更新版本上共享。在首页点击「共享 Mac」，选择局域网或自建中继并开始共享。首次使用时为 RCRemote 授予屏幕录制和辅助功能权限，按系统提示重新打开应用。自建中继可填独立节点的 `RCR-NODE` 接入码，或能创建私人房间的中继地址。

复制连接码到 Windows、Linux 或另一台 Mac 的 RCRemote 主控端。被控端共享主显示器和键鼠，一次接受一个会话。点「停止共享」可立即撤销连接码并结束会话。中继会话断开后，重新开始共享会生成新连接码。Mac 作为主控端时，可继续粘贴 Windows 被控端的直连或中继连接码。

Mac 主屏以未压缩的 BGRA 像素发送，保留屏幕比例，最高 3840×2160。可在主控端的帧率菜单选择 120 FPS。4K、120 FPS 下每帧都更新全屏时，仅像素数据约需 31.9 Gbit/s。静态画面只在会话开始或恢复时发送整帧，其余时间发送发生变化的区域。

```sh
MACOSX_DEPLOYMENT_TARGET=12.0 cargo test --locked -p rcr --lib macos_host
```

自动测试用合成桌面验证现有主控客户端的直连、中继、鉴权、画面和键鼠协议。两机联调时，用 Windows 和 Linux 分别连接 Mac，再用 Mac 连接 Windows。每个方向确认首帧、拖拽、滚轮、按键和中英文输入。Mac 被控时再验证本地停止共享会断开主控端，以及重开后旧码无法连接。

## 局域网直连

1. 被控端运行 `rcr-windows-x64.exe`，在首页「本机远程访问 → 局域网直连」复制连接码。
2. 主控端在首页「连接远端设备」粘贴并连接。手工输入使用 `地址:端口 令牌`，只有地址无法鉴权。
3. 本机 IP 和监听端口相同时，重启会沿用原来的局域网连接码。需要撤销旧码时，点「局域网直连」旁的「换码」。已连接的会话可以继续使用。
4. 若 Windows 弹出防火墙提示，只允许你信任的专用网络。新版不自动提升权限、不替你新增或删除防火墙规则；旧版规则也不会被新版改动。

## 公网直连

主控、被控和中继需使用支持 QUIC 的版本。个人使用时，主控可在首页粘贴任意受支持的设备连接码。

被控端有公网地址时，不需要中继也能直连，两条路都可用：

1. **路由器支持 UPnP**：首页「本机远程访问 → 公网直连」点「开启公网直连」。程序请路由器把监听端口映射到公网，成功后点「复制公网连接码」发给主控端。不再需要时点「关闭」撤回映射。
2. **手动转发**：在路由器把公网 UDP 端口转发到本机监听端口，再把 `公网IP:端口 令牌` 发给主控端。格式与局域网相同，只是地址换成公网地址。

路由器不支持 UPnP 时，界面会说明原因和替代做法。公网直连把监听端口暴露在公网上，只发给信任的人；需要长期稳定或没有公网地址时用中继。

## 图形界面中继

中继不需要单独开启，首页「本机远程访问」里直接有「接入中继」。已经拿到对方中继连接码的主控端，可在首页粘贴并连接。

1. **中继节点**在「设置 → 管理中继节点」填写监听端口和公网地址，启动后复制节点接入信息。旧版 Windows 或 Linux 可运行独立中继。
2. **被控端**从首页「本机远程访问」进入「接入中继」，粘贴节点接入信息，再点「接入中继」。上线后复制中继连接码发给主控端。需要撤销旧码时可以点「更换中继连接码」。
3. **主控端**在首页「连接远端设备」粘贴中继连接码。连接时可以取消。连接后打开「菜单 → 参数浮层」，在右下角查看线路和 RTT。

Windows 图形版重新打开时自动恢复已启用的中继节点和接入状态，并继续使用原连接码。管理员可以点「停止节点」，被控端可在中继接入页点「解除中继接入」。

本机接入自己运行的节点时会走本地监听端口，发给主控的连接码仍使用填写的公网地址。在 Windows 首页连接框填入完整的中继接入码并确认，程序会自动接入节点。从 v1.6.3 起新生成的中继码不含空格，客户端仍接受 v1.6.2 的写法。

接入信息允许登记设备，只发给你信任的被控端。远程会话的连接令牌由被控端另行生成，画面和控制数据在两端之间加密。Windows 图形版重新打开时会恢复此前启用的中继节点和接入，并沿用连接码。

### 如何提供公网入口

| 部署位置 | 配置 |
| --- | --- |
| 有公网 IPv4 的云主机 | 在云安全组和系统防火墙放行节点监听的 UDP 端口。公网地址填写实例的公网 IP 或域名和端口。 |
| 有公网 IPv4 的家用网络 | 在路由器把公网 UDP 端口转发到节点电脑的监听端口。公网地址填写路由器的公网 IP 或域名和外部端口。 |
| 没有公网 IPv4，例如运营商 CGNAT | 可以把节点放在有公网 IP 的云主机，或用支持 UDP 的穿透服务转发到节点。公网地址填写穿透服务分配的域名和 UDP 端口。 |

在另一条网络验证节点地址和端口是否可达。主控和被控均主动连接节点，两端一般无需做入站端口映射。中继延迟主要取决于两端到节点的路径，跨网部署时可用会话状态栏的 RTT 比较不同节点的位置。

## Windows 独立中继

旧版 Windows 或 Windows Server 运行图形版时，如果提示找不到 `SetProcessDpiAwarenessContext`，可以下载 [Windows x64 独立中继](https://github.com/Computerization/RCRemote/releases/latest/download/rcrrelay-windows-x64.exe)。独立版在命令行中运行，可与主控、被控端的图形界面配合使用。

在下载目录打开 PowerShell，将 `relay.example.net:9100` 换成云服务器的公网 IP 或域名及端口。

```powershell
.\rcrrelay-windows-x64.exe --port 9100 --public-address relay.example.net:9100
```

在云安全组和 Windows 防火墙放行入站 UDP 9100。把终端输出的整行 `RCR-NODE …` 粘贴到被控端的「本机远程访问 → 接入中继」，再点「接入中继」，再把生成的连接码交给主控端。保留当前目录的 `rcrrelay.key`，重启后可以沿用节点接入信息。

If the desktop app reports a missing DPI entry point on an older Windows Server, use the standalone Windows relay. Run the command above with the server's public host and port, allow inbound UDP on the listening port, and paste the printed `RCR-NODE` invitation into the relay access screen on the controlled host.

## Linux 与树莓派中继

树莓派 3B+ 可以使用 32 位或 64 位 Raspberry Pi OS。运行 `getconf LONG_BIT` 看系统位数，然后从 [GitHub Releases](https://github.com/Computerization/RCRemote/releases/latest) 下载对应的中继。

| 系统 | 下载文件 |
| --- | --- |
| 树莓派 32 位系统（ARMv7 及以上） | `rcrrelay-linux-armv7` |
| 树莓派 64 位系统或其他 ARM64 Linux | `rcrrelay-linux-arm64` |
| x86-64 Linux | `rcrrelay-linux-x64` |

以 32 位树莓派和 UDP 隧道为例：

1. 在树莓派上把 UDP 隧道指向 `127.0.0.1:9100`。记下穿透服务分配的域名和公网端口。
2. 在下载目录运行下面的命令，把 `relay.example.net:31000` 换成实际入口。若通过公网 IP 或路由器转发接入，填相应的公网地址和端口。

   ```sh
   chmod +x rcrrelay-linux-armv7
   ./rcrrelay-linux-armv7 --port 9100 --public-address relay.example.net:31000
   ```

3. 把终端输出的整行 `RCR-NODE …` 粘贴到 Windows 被控端的「本机远程访问 → 接入中继」，再点「接入中继」，再把生成的连接码交给主控端。

程序默认在当前目录生成 `rcrrelay.key`，也可用 `--key-file` 指定路径。保留该文件并使用同一公网入口，重启后可以继续使用原来的节点接入信息。请仅把接入信息发给你授权的被控端。

On Raspberry Pi OS, run `getconf LONG_BIT` and select ARMv7 for 32-bit or ARM64 for 64-bit. For a UDP tunnel on the same Pi, point it at `127.0.0.1:9100` and pass the tunnel’s public host and port to `--public-address`. Use the printed `RCR-NODE` invitation in the relay access screen on the Windows host. Keep `rcrrelay.key` to reuse the invitation after restart.

## 命令行临时中继

临时模式通过 UDP 转发 QUIC 会话，适用于可信网络。将中继放在主控端、被控端都能访问的主机上。在中继主机运行：

```powershell
.\rcr-windows-x64.exe --relay-server --port 9100
```

被控端在已登录的桌面会话中运行（地址和令牌为示例，实用时换成长随机令牌）：

```powershell
.\rcr-windows-x64.exe --headless --relay relay.example.net:9100 --room MY-ROOM --token EXAMPLE-REPLACE-ME
```

主控连接框输入 **`relay://relay.example.net:9100/MY-ROOM EXAMPLE-REPLACE-ME`**。也支持 `auto://中继:端口/房间/直连地址:端口 令牌`，优先尝试 QUIC 直连，直连传输不可用时尝试 UDP 中继。需要在公网部署时使用带节点密钥的独立中继。

## 连接后怎么用

- **操作**默认开启剪贴板同步。在任一端复制文字，到另一端直接粘贴。菜单内可关闭同步、切换仅观看、播放远端系统声音，或设置断开时锁定被控端。播放远端声音默认关闭。
- **文件**支持将文件拖进会话窗口，Windows 还支持打开文件选择器。被控端可从首页「本机选项」打开共享目录，主控从「菜单 → 文件」选择要下载的文件。收到的文件进入接收目录，同名文件保留原件。
- 进入会话后，从「控制中心」调整画面和码率。「屏幕与分辨率」可切换单块显示器或全部屏幕，并列出被控端为当前显示器提供的模式。在「操作」里打开「参数浮层」可查看接收分辨率、实际帧率和码率。
- **全屏**可从「菜单」或按 F3 切换，按 Esc 返回。点击远端画面后可发送鼠标和键盘输入。
- 剪贴板支持 Unicode 文本，两端均支持图像同步时也可传截图。发送文件请使用「文件」菜单。
- 数据默认在 exe 同级 `RCRemote-Data/`，目录不可写时使用 `%LOCALAPPDATA%\RCRemote`。Windows 安全桌面上的锁屏和 UAC 需要在被控设备现场操作。

## v1.8.1 使用说明 / Usage

**从托盘返回 / Restore from the tray**

Windows 选择「缩到托盘」后，点击通知区域里的 RCRemote 图标即可恢复主窗口。主页左上角也会显示应用图标。

On Windows, choose the tray option when closing the main window. Click the RCRemote icon in the notification area to reopen it. The home screen shows the same app icon at the top left.

**在会话中换线路 / Switch routes during a session**

从「我的设备」连接组织设备后，打开远程窗口的「控制中心 → 高级 → 连接方式」。这里可查看当前线路。组织服务端支持手动切换且在线时，可在文件传输结束后选择线路。

After connecting to an organization device from My Devices, open Control Center → Advanced → Connection Method in the session window. The panel shows the current route. You can switch when the organization server is online and supports switching. Wait for any file transfer to finish first.

| 选择 / Choice | 行为 / Behavior |
| --- | --- |
| 自动 / Auto | 先尝试直连，必要时由组织服务端分配中继。 Tries a direct route first and requests a managed relay if needed. |
| 直连 / Direct | 仅尝试可达的 QUIC 直连地址。没有可用地址时显示原因。 Tries only reachable direct QUIC addresses and reports when none is available. |
| 中继 / Relay | 组织服务端根据两端的探测结果、节点负载和可用带宽选择中继，用户无需输入节点地址。 The organization server chooses a relay using measurements from both endpoints, node load and available bandwidth. No node address is needed. |

切换期间可以继续使用原连接，也可以点「取消切换」。新线路通过鉴权后接管同一窗口，沿用所选屏幕、帧率、画质和剪贴板设置。取消或失败时仍使用原线路。普通连接码会话及仅支持自动选路的旧组织服务端继续自动选路。

Keep using the original connection while the new route is being set up, or choose Cancel Switch. Once authenticated, the new route takes over the same window with the selected display, frame rate, quality and clipboard settings. Cancelling or a failed attempt leaves the original route active. Standalone code sessions and older organization servers use automatic routing.

| 页面 / Page | 用途 / What you can do |
| --- | --- |
| 我的设备 / My Devices | 查看组织内同账号设备，连接设备或返回已打开的会话。 Find your devices in the organization, connect to one or return to its open session. |
| 连接 / Connect | 输入或粘贴连接码，查看检测结果并发起连接。 Enter or paste a code, review the detected destination and connect. |
| 本机 / This Device | 打开文件目录。在 Windows 上还可复制本机连接码、管理公网直连与中继接入。 Open local file folders. On Windows, also copy the host code and manage public direct access or relay registration. |

本补丁仍待双机、公网 NAT、macOS 真机及完整跨版本升级验证。 Two-device sessions, public NAT traversal, use on Mac hardware and a full cross-version upgrade still await validation for this patch.

## v1.8.1 新功能 / What is new in v1.8.1

**外观 / Appearance.** 桌面客户端统一使用终末地界面，可在设置中切换浅色、深色或跟随系统。 Desktop clients use Endfield with light, dark or system appearance.

**查看菜单说明 / Read menu help.** 打开远程窗口的「控制中心」，把鼠标停在任一分类或选项上即可查看用途。禁用项也会说明原因。「画质」里的前三项同时只能选一种。

Open Control Center in the session window and hover over any category or option. Disabled controls explain why they are unavailable. In Quality, choose one of the first three profiles at a time.

| 画质选项 / Option | 用途 / When to use it |
| --- | --- |
| 均衡 / Balanced | 兼顾流畅度与色彩。Balances frame rate and color. |
| 省流 / Data Saver | 优先节省带宽，默认使用标准色彩。Uses standard color by default to save bandwidth. |
| 清晰优先 / Prefer Clarity | 优先保留色彩细节，带宽紧张时可降低帧率。Preserves color detail and can lower frame rate when bandwidth is tight. |
| 真彩 / True Color | 独立开关，请求更丰富的色彩。实际色彩可在参数浮层查看。A separate switch requests richer color. Check the stats overlay for the active color mode. |
| 刷新画面 / Refresh Screen | 点击一次，请求被控端重发完整画面，用于清除残影或补全缺块。Requests one full frame to clear stale or missing areas. |

**粘贴截图 / Paste a screenshot.** 在「操作」里开启「自动同步剪贴板」。在主控端截图，点回目标会话的远程画面，在接受图片的应用里按粘贴快捷键。连接前截的图也可粘贴。Windows 可从剪贴板读取 PNG、DIB、DIBV5 或 BMP。两端都支持分片时，大图会无损分片传输。被控端收齐并写入后才执行粘贴；剪贴板持续被占用时会跳过此次粘贴。多开时，后台会话的复制内容留在各自会话，不会覆盖主控当前的剪贴板。

Enable clipboard sync under Operations, take a screenshot on the controller, focus the target session and paste into an app that accepts images. This also works with a screenshot copied before connecting. Windows reads PNG, DIB, DIBV5 and BMP clipboard data. Peers that both support chunking transfer large images losslessly. The host waits until the complete image is on its clipboard before pasting. If the clipboard stays busy, it skips that paste. Each background session keeps its pending copy separate from the controller’s current clipboard.

**输入与更新 / Input and updates.** Windows 主窗口询问关闭方式时，点击遮罩或按 Esc 只会收起弹窗，底层按钮和输入框不会收到这次操作。远程输入法提交后可以紧接着打字，例如选定「中」后输入 `a`，远端会依次收到「中a」。使用新版 Windows 更新器时，程序替换失败或新版启动失败会自动恢复并重新打开旧版。

The Windows close confirmation takes exclusive input. Clicking its backdrop or pressing Esc dismisses the dialog without activating the page behind it. Typing directly after an IME commit preserves both inputs in order, for example `中` followed by `a`. With the new Windows updater, a failed replacement or failed startup automatically restores and reopens the previous version.

双机截图粘贴、微软拼音、macOS 真机及完整跨版本升级待实测。 Two-device screenshot paste, Microsoft Pinyin, macOS hardware and a full cross-version upgrade still await testing.

## 排查

- 画面卡顿或操作延迟：复现一小段后，收集两端 `RCRemote-Data/logs/rcr.log`。按会话编号对照采集、编码、发送、接收、解码和纹理准备耗时，也可以在会话中打开参数浮层查看 RTT、接收帧率和当前码率。
- 本机提示监听失败：查看 `RCRemote-Data/logs/rcr.log` 及 9000–9010 端口占用。旧规则若绑定旧版 exe 的绝对路径，换目录后需在 Windows 防火墙中重新核对。
- 本机有多个网卡：确认连接码代表对方能访问的接口；必要时用实际 IP、端口及明确配置的令牌。
- 中继能连但鉴权失败：检查双方令牌、房间和配对顺序；不要用真实令牌做截图。
- 有连接无画面：两端应使用已登录的交互式 Windows 桌面；不要把 Session 0、锁屏或 UAC 当作正常采集场景。
- `--diag` 会列出本机网卡并查询外部 STUN。独立工具接受 `rcrnet --map <端口>`，会修改网关端口映射。
