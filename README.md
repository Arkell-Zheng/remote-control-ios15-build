<div align="center">
  <img src="apps/remote-control/assets/icon.svg" width="84" alt="Remote Control" />
  <h1>Remote Control</h1>
  <p><strong>简体中文</strong> · <a href="README.en.md">English</a></p>
  <p>
    <img src="https://img.shields.io/badge/Windows-10%2F11-0078D4?style=flat&labelColor=1e293b&logo=data:image/svg%2Bxml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCIgZmlsbD0id2hpdGUiPjxwYXRoIGQ9Ik0yIDMuNWg5LjJ2OC4ySDJWMy41em0xMC44IDBIMjJ2OC4yaC05LjJWMy41ek0yIDEyLjhoOS4yVjIxSDJ2LTguMnptMTAuOCAwSDIyVjIxaC05LjJ2LTguMnoiLz48L3N2Zz4%3D" alt="Windows 10/11" />
    <img src="https://img.shields.io/badge/macOS-13%2B-475569?style=flat&labelColor=1e293b&logo=apple&logoColor=white" alt="macOS 13+" />
    <img src="https://img.shields.io/badge/Linux-X11%20%2F%20Wayland-D97706?style=flat&labelColor=1e293b&logo=linux&logoColor=white" alt="Linux" />
    <img src="https://img.shields.io/badge/Android-10%2B-16A34A?style=flat&labelColor=1e293b&logo=android&logoColor=white" alt="Android 10+" />
    <img src="https://img.shields.io/badge/iOS-16%2B-0284C7?style=flat&labelColor=1e293b&logo=apple&logoColor=white" alt="iOS 16+" />
    <img src="https://img.shields.io/badge/HarmonyOS-NEXT%205.0%2B-0A59F7?style=flat&labelColor=1e293b&logo=harmonyos&logoColor=white" alt="HarmonyOS NEXT 5.0+" />
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-AGPL--3.0-64748b?style=flat&labelColor=1e293b" alt="License" /></a>
  </p>
  <p><strong>开源、免账号的跨平台远程桌面、终端与 AI Agent 控制工具</strong></p>
  <p>基于 Rust &amp; iroh · Windows / macOS / Linux 三端互控 · 4K / 144 fps / 4:4:4 · 双向文件传输<br />虚拟屏 / 隐私屏 / Xbox 手柄 / 虚拟键鼠 · 全端内置 EasyTier &amp; 支持自建中转</p>
  <p>
    <a href="https://github.com/Peteroooooooo/remote-control/releases/latest"><strong>下载最新版 (GitHub)</strong></a> ·
    <a href="https://cnb.cool/peteroooooooo/remote-control/-/releases"><strong>国内镜像 (CNB)</strong></a>
  </p>
  <p>
    <a href="https://peteroooooooo.github.io/remote-control/?lang=zh"><strong>在线预览 →</strong></a>
  </p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/lobby-devices-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="docs/images/lobby-devices-light.png" />
    <img src="docs/images/lobby-devices.png" width="800" alt="Remote Control 大厅界面" />
  </picture>
</div>

> [!IMPORTANT]
> **更新须知**：大版本迭代**不保证向后兼容**。升级时请将**所有 Windows / macOS / Linux 电脑端、Android / iOS / HarmonyOS NEXT 端及自建中转（`rc-relay`）同时更新到最新版本**，新旧混用可能导致连不上或中途断连。

---

## 核心特性

- **高刷高清、跨平台互控**：Windows、macOS 与 Linux（支持 X11 / Wayland 及无头服务端）均可互控，最高 144 fps、4:4:4 清晰文字（Windows / Apple Silicon macOS）与无损音质（Windows / macOS 被控静音也能听声音），支持剪贴板共享（Windows / macOS 与 Linux X11 被控支持双向文件剪贴板）、跨屏拉窗、自定义快捷键、一键隐藏（老板键）与跨端可调液态玻璃透明度。Windows 与 macOS 被控均支持虚拟屏（60–240Hz，macOS 为系统内置虚拟屏免装驱动）、多屏独立副窗、已登录锁屏远程解锁与自动解锁；Windows 被控另支持任意比例按屏缩放、游戏鼠标与开机前 / UAC 锁屏控制；macOS 与 Linux 主控支持触控板双指捏合缩放，Linux 桌面端支持主控独立副窗与 `install-unlock-helper` 远程锁屏解锁。
- **双向文件与文本传输**：Windows / macOS / Linux / Android / iOS / HarmonyOS NEXT 全 6 端支持直传文件与文本（桌面端与 Android / iOS 支持文件夹），支持断点续传、离线队列投递、接收确认/拒收与自定义保存目录；锁屏或撤权时实时中断保护。
- **隐私屏**：远控时一键遮住对方屏幕并锁住本地键鼠，防旁人偷看，支持连上自动开、断开自动锁屏（支持 Windows 与 macOS 被控；Windows 配合虚拟屏另支持物理熄屏模式）。
- **手机 / 平板导播台**：Android、iOS 与 HarmonyOS NEXT（手机 / 平板 / 2in1）都能控 Windows、macOS 与 Linux，连上就能实时预览桌面与所有窗口，支持触控板 / 直触双模式、悬浮键盘、外接键鼠、隐私屏与远程锁屏解锁（含关闭屏保遮罩）。
  - **Android**：支持双向剪贴板同步、虚拟屏刷新率选择、原生多点触控、外接游戏鼠标自动锁定、虚拟手柄与虚拟键鼠（内置 FPS / MMO 预设、自定义布局编辑器、轮盘快捷键、连发、陀螺仪瞄准、分享码与按设备记忆开关，见 [Android 指南](docs/guides/android.md)）。
  - **iOS / iPadOS**：支持画中画（PiP）、Apple Pencil、原生多点触控（Windows 被控，最多 10 指）、实体蓝牙/USB 手柄直通与震动、iPad 全屏外接鼠标自动锁定、Direct 提交态输入法与 Auto-IME（Windows 被控）、逐屏 DPI 缩放、快捷指令 / Spotlight 恢复工作区与 HEVC 硬解失败自动回退（见 [iOS 指南](docs/guides/ios.md)）。
  - **HarmonyOS NEXT**：支持虚拟屏刷新率选择（60/90/120/144Hz）、原生多点触控、捏合缩放、手写笔、Direct IME、屏幕虚拟手柄与虚拟键鼠（预设、自定义布局、轮盘、连发、陀螺仪与分享码）。
- **Xbox 手柄**：Windows 被控支持实体手柄直通（Windows / macOS / Android / iOS 主控）与屏幕虚拟手柄（Android / HarmonyOS NEXT，最多 4 个、带震动）。
- **原生 AI Agent 与命令行**：一键装好 Skill，Claude Code / Codex 就能跨电脑干两件事——**像人一样直接看屏幕点桌面软件**（Windows / macOS 被控，截屏、识别按钮、点击输入，无需命令行），以及**远程跑命令、传文件**（Win / macOS / Linux 通用）。「我的设备」免确认执行，其他已信任或临时设备在 Windows / macOS 上弹窗确认一次后 10 分钟空闲内免重复确认。
- **轻量免账号**：Windows 单个约 24 MB exe 双击即用，macOS 为原生 App（[macOS 指南](docs/guides/macos.md)），Linux 提供 `desktop` / `desktop-legacy`（`.deb`）与 `headless`（`.tar.gz`）三种变体，免注册登录，支持自定义主题与扫码连接。
- **弱网稳定，全端内置 EasyTier 组网**：全链路基于 QUIC + BBRv3 端到端加密，手机热点和跨境网络也不容易卡顿；直连不通时，Windows / macOS / Linux 桌面端 / Android 可在**插件**里一键装好 EasyTier，iOS 与 HarmonyOS NEXT 已直接内置在安装包内（免单独下载），填同一个房间名和密码（或扫码）即可跨网连通，支持 `tcp` / `udp` / `ws` / `wss` / `wg` / `quic` 6 种节点协议，也支持自建中转和一键网络诊断。

---

## 与同类工具对比

| 维度                  | Remote Control                                                                                | RustDesk                             | Sunshine / Apollo + Moonlight          | UU 远程                                            | ToDesk / 向日葵                             |
| --------------------- | --------------------------------------------------------------------------------------------- | ------------------------------------ | -------------------------------------- | -------------------------------------------------- | ------------------------------------------- |
| **平台**        | Win / macOS / Linux 互控；Android / iOS / HarmonyOS NEXT（仅主控）                            | 全平台（含网页版）                   | 全平台（Apollo 服务端仅 Win）          | 全平台                                             | 全平台                                      |
| **账号与收费**  | 免账号 · 开源免费                                                                            | 免账号 · 开源（Pro 服务端收费）     | 免账号 · 开源免费                     | 需登录 · 闭源（高画质需 VIP）                     | 需注册 · 闭源（高画质需付费）              |
| **连接方式**    | 直连优先 · 全 6 端内置 EasyTier · 可自建中转                                                 | 直连优先 · 有免费公共中转，也可自建 | 局域网 / 自己组网（无中转）            | 官方多线中转，开箱即用                             | 官方中转，开箱即用；向日葵有开机硬件        |
| **画质与声音**  | 最高 4K 144 fps · 4:4:4 · 高音质系统音频（无 HDR / 麦克风）                                 | 最高 120 fps · 4:4:4 · 支持 AV1    | 120+ fps · 4:4:4 · 支持 AV1 和真 HDR | 免费 30 fps（含麦克风）；VIP 支持 4K 144 fps / HDR | 免费 1080p 30 fps；付费支持 4K 144 Hz / HDR |
| **多屏与隐私**  | Win / macOS 均支持虚拟屏与隐私屏 + 跨屏拉窗；任意逐屏缩放仅 Win                               | 虚拟屏 + 隐私屏 + 多屏切换           | Apollo 自动建虚拟屏（支持 HDR）        | 免费有防窥屏；VIP 支持虚拟屏与副屏                 | 支持虚拟屏、隐私屏（多需付费）              |
| **手机操控**    | 导播台 + 触控板/直触；安卓与鸿蒙支持虚拟手柄与自定义键鼠，iOS 支持画中画、Pencil 与实体手柄   | 全屏 + 触控板/直触                   | 原版偏全屏；Artemis 支持触控板/直触    | 全屏 + 游戏键位（VIP 有云键位）                    | 全屏 + 触控板 / 蓝牙键鼠（部分付费）        |
| **手柄**        | Xbox 360 手柄与震动（仅 Win 被控；Win/macOS/Android/iOS 实体直通 + 安卓/鸿蒙虚拟手柄）        | 不支持                               | 原生多手柄（含 PS 陀螺仪）+ 虚拟手柄   | 免费支持实体与虚拟手柄                             | 支持手柄映射（多为付费）                    |
| **AI / 命令行** | 原生 CLI（终端 / 文件 / Win & macOS 桌面操控），可接入 Claude Code / Codex                    | 无官方 CLI（社区有第三方 MCP）       | 无                                     | 内置 `uuyc-cli`（设备管理与终端）                | 无官方 CLI                                  |

> 注：以上基于 2026 年 12 月公开信息整理，各产品更新较快，有出入欢迎提 PR 或 Issue 纠偏。

**什么情况下更建议选别的工具？**

- 需要 **手机被控 / 网页版**，或者需要**开箱即用上架商店 / 商业签名套件** → 选 **RustDesk** 或商业远控。
- 主要用来**串流 3A 游戏**（真 HDR、AV1、PS 手柄陀螺仪）→ 选 **Sunshine / Apollo + Moonlight / Artemis**。
- 想要**官方自带商业中转线路**、网游云键位、强反作弊网游兼容或硬件开机棒 → 选 **UU 远程、ToDesk 或向日葵**。

---

## 目前的局限

- **平台与分发**：暂不支持 Windows ARM64 和网页版；Android、iOS、HarmonyOS NEXT 均只能控电脑，不能被控。iOS（未签名 `.ipa`）与 HarmonyOS NEXT（未签名 `.hap`）需自签安装且暂不支持应用内自动更新；Linux 无头版不含 EasyTier 插件。
- **macOS / Linux 平台差异**：macOS 不支持被控端虚拟 Xbox 手柄、FileVault 开机前/注销登录界面、物理屏远程 DPI 缩放、触摸注入与批量部署（`shot` 需 macOS 14+，独立音频采集需 macOS 14.2+）。Linux 不支持虚拟屏、隐私屏、手柄、应用内自动更新与 AI 图形操控，且需系统 FFmpeg 与图形运行库；Wayland 仅支持单屏与纯文本剪贴板，且仅 GNOME / KDE 支持输入控制。
- **移动端差异**：iOS 暂不支持屏幕虚拟手柄与虚拟键鼠，切后台约 30 秒会被系统挂起；HarmonyOS NEXT 暂不支持游戏鼠标指针锁定、文件夹选择器、系统分享菜单接收及被动读取本机剪贴板发往电脑。
- **没有官方免费中转服务器**：默认靠两台设备直连或打洞。如果公司、校园网环境太严直连不上，6 端均可直接启用内置 [EasyTier](https://github.com/EasyTier/EasyTier) 组网（桌面端与 Android 在插件里一键安装，iOS 与鸿蒙已直接内置），或自己搭一台 `rc-relay` 中转。
- **画质与外设**：不支持真 HDR、AV1 编码，也没有 USB / 打印机转发；手柄只支持在 Windows 被控端模拟 Xbox 360，不含 PS 陀螺仪，无官方网游云键位（Android 与 HarmonyOS NEXT 支持本地自定义与分享码虚拟键鼠）；仅使用系统原生用户态输入，不安装内核键鼠驱动，部分强反作弊网游可能拦截输入。
- **声音与连接**：只能听对方电脑的声音，不能传本机麦克风；同一时间只允许一台设备控制，不支持远程开机。

---

## 网络能力与自建中转

| 网络环境                                 | 连接方式                                                                   |
| ---------------------------------------- | -------------------------------------------------------------------------- |
| 同一局域网 / Wi-Fi                       | 局域网直连（1~5 ms）                                                       |
| 普通家用宽带 / 有 IPv6 或公网 IP         | 直连 / 自动打洞直连                                                        |
| 公司、校园网等连不上的复杂网络           | **先开软件内置的 EasyTier**（全 6 端支持，仅 Linux 无头版需手动组网）      |
| 仍不通、防火墙封死 UDP，或追求最稳线路   | **自建 `rc-relay` 中转**（UDP 被封自动切 TCP）                             |

> [!TIP]
> **跨网连不上怎么办？按这个顺序来：直接连 → 开 EasyTier → 自建中转**
>
> - **默认没有免费中转**：公共节点只帮设备“牵线搭桥”，画面、声音和键鼠数据绝不经过它。
> - **最省事的办法（全 6 端通用）**：Windows / macOS / Linux 桌面端 / Android 打开软件里的 **「插件 → EasyTier」** 一键安装，iOS 与 HarmonyOS NEXT 已直接内置在安装包内；把要互联的设备填成**同一个房间名和密码**（或者直接扫房间二维码），就能跨网自动发现并连上——优先直连，实在不通会自动走公共或自建节点转发（支持 `tcp` / `udp` / `ws` / `wss` / `wg` / `quic` 6 种协议），不用自己去下载配置第三方软件。
> - **追求更低延迟 / 独享带宽**：自己搭一台 `rc-relay` 中转服务器（见[第 5 节](#5-部署自建中转无法直连时必需)），独享带宽更稳，也适用于 Linux 无头服务器。

桌面端常驻节点默认监听 `47820/UDP`，方便已配对的设备在固定局域网或 VPN 地址上重连。端口被占用时自动改用系统分配的端口；这不固定路由器的公网映射。

- **弱网与跨境优化**：全链路基于 QUIC + BBRv3 拥塞控制，优先保障键鼠控制与音频通道，结合动态 FEC 抗丢包，手机热点和跨境网络下更稳、不攒延迟。
- **UDP 快速通道 + 多中转切换**：`rc-relay` 优先走 `7843/UDP`（被封自动回退 TCP），支持同时连多台自建中转按延迟自动择优与故障切换。
- **网络诊断**：在 **「设置 → 网络诊断」** 或运行 `remote-control doctor` 一键检查 IPv6、防火墙与中转连通性。

---

## 快速上手

### 1. 远程桌面（Windows / macOS / Linux）

- **Windows**：从 [GitHub Releases](https://github.com/Peteroooooooo/remote-control/releases/latest) 或 [CNB 国内镜像](https://cnb.cool/peteroooooooo/remote-control/-/releases) 下载 `remote-control.exe` 直接运行。双击以普通用户权限运行；如需点击控制管理员窗口（任务管理器、安装程序等）、查看 UAC 弹窗、发送 `Ctrl+Alt+Del` 或锁屏解锁，请安装后台服务（见[第 3 节](#3-后台服务与常驻)）。
- **macOS（macOS 13+）**：从 [GitHub Releases](https://github.com/Peteroooooooo/remote-control/releases/latest) 或 [CNB 国内镜像](https://cnb.cool/peteroooooooo/remote-control/-/releases) 下载 `arm64` 或 `x86_64` 压缩包，拖入「应用程序」运行；权限、内置虚拟屏与键位说明见 [macOS 使用指南](docs/guides/macos.md)。
- **Linux（amd64 / arm64）**：从 [GitHub Releases](https://github.com/Peteroooooooo/remote-control/releases/latest) 或 [CNB 国内镜像](https://cnb.cool/peteroooooooo/remote-control/-/releases) 下载 `desktop`（`.deb`，Ubuntu 24.04，X11 + Wayland Portal）、`desktop-legacy`（`.deb`，glibc 2.28+，Debian 11/12 & Ubuntu 20.04+，X11）或 `headless`（`.tar.gz`，glibc 2.28+，AlmaLinux 8 / Debian 11-12 / Ubuntu 20.04+，纯终端 / `exec` / `cp` 无头服务），详见 [Linux 打包与选型说明](apps/remote-control/src/linux/PACKAGING.md)。

局域网内自动发现对方，点「控制」即连；跨网络复制连接码（或扫码），主控端直接 `Ctrl+V` / `⌘V` 粘贴。常用电脑点「记住」并设为「我的设备」后可免确认直连；虚拟屏（Windows / macOS 均支持，60–240Hz）、多屏独立副窗（Windows / macOS 被控，Linux 主控可用）、按屏缩放（Windows 被控任意比例，macOS 虚拟屏 ≥2560×1440 支持 100%/200% HiDPI）、跨屏拉窗与隐私屏（Windows / macOS 被控）均在工具栏菜单一键开启，Windows / macOS 被控端静音时主控仍可正常听声音，并可在设置中自定义快捷键与一键隐藏（老板键）。

### 2. 手机 / 平板控制电脑（Android / iOS / HarmonyOS NEXT）

三端均支持控制 **Windows、macOS 与 Linux**（连接 Mac 自动切换 Mac 键位与快捷键），并支持与电脑直传文件与文本：

- **Android**：从 [GitHub Releases](https://github.com/Peteroooooooo/remote-control/releases/latest) 或 [CNB 国内镜像](https://cnb.cool/peteroooooooo/remote-control/-/releases) 下载 `remote-control.apk`（约 7.4 MB，Android 10+，arm64），支持局域网发现、离线扫码、电脑导播台、双向剪贴板同步、虚拟屏刷新率选择、触控板 / 直触双模式、远程锁屏解锁弹窗（含关闭屏保遮罩）、外接键鼠与游戏鼠标、虚拟手柄与虚拟键鼠（内置 FPS / MMO 预设、自定义布局编辑器、轮盘快捷键、连发、陀螺仪瞄准、分享码与按设备记忆开关），详见 [Android 使用指南](docs/guides/android.md)。
- **iOS / iPadOS（iOS 16+）**：从 [GitHub Releases](https://github.com/Peteroooooooo/remote-control/releases/latest) 或 [CNB 国内镜像](https://cnb.cool/peteroooooooo/remote-control/-/releases) 下载未签名 IPA（`remote-control-ios-unsigned.ipa`）自签安装，支持导播台、画中画（PiP）、Apple Pencil、原生多点触控（Windows 被控，最多 10 指）、实体蓝牙/USB 手柄直通与震动、iPad 全屏外接鼠标自动锁定、Direct / Auto-IME、自动解锁、双模式隐私屏、逐屏 DPI 缩放、快捷指令 / Spotlight 恢复工作区与内置 EasyTier，详见 [iOS 使用指南](docs/guides/ios.md)。
- **HarmonyOS NEXT（5.0+ / API 12+，arm64，手机 / 平板 / 2in1）**：从 [GitHub Releases](https://github.com/Peteroooooooo/remote-control/releases/latest) 或 [CNB 国内镜像](https://cnb.cool/peteroooooooo/remote-control/-/releases) 下载未签名 HAP（`remote-control-harmonyos-v<版本>-unsigned.hap`），通过 DevEco Studio 或 HDC 自签安装；支持导播台、虚拟屏刷新率选择（60/90/120/144Hz）、隐私屏、触控板 / 直触 / 原生多点触控 / 捏合缩放 / 手写笔、外接键鼠、屏幕虚拟手柄（Xbox 360 + 震动）、虚拟键鼠（预设、自定义布局、轮盘、连发、陀螺仪、分享码）、文件与文本直传、远程锁屏解锁与内置 EasyTier（免单独下载）。

> [!TIP]
> **Android 外接键鼠 & 游戏鼠标**：插上或蓝牙配对键鼠即可像电脑一样直接操作。3D 游戏视角与游戏内菜单默认**自动切换**；若个别游戏视角转不动，在控制中心点 **「游戏鼠标」** 或按 `Ctrl+Alt+Shift+G` 手动接管；短按 `Esc` 正常传给电脑（开菜单 / 取消），**长按 `Esc` 1 秒**强制释放鼠标指针。

<p align="center">
  <img src="docs/images/android-hub.png" width="760" alt="Android 电脑导播台" />
</p>

<p align="center">
  <img src="docs/images/android-gamepad.png" width="376" alt="Android 屏幕虚拟手柄" />
  &nbsp;
  <img src="docs/images/android-kbm.png" width="376" alt="Android 虚拟键鼠" />
  <br />
  <sub>左：屏幕虚拟手柄（Xbox 360，支持震动与自定义布局） · 右：虚拟键鼠（FPS / MMO 预设、轮盘、连发、陀螺仪与分享码）</sub>
</p>

### 3. 后台服务与常驻

- **Windows**：在 **「设置 → 后台服务 → 安装」** 启用（需管理员），支持开机自启、关窗后台常驻，以及管理员窗口 / 锁屏 / 登录界面 / UAC 控制（锁屏控制仅对「我的设备」生效），配置保存在 `%APPDATA%\remote-control`。
- **macOS**：无系统服务，在设置开启 **「登录后自动上线」**（或运行 `remote-control set boot on`）会写入用户级 LaunchAgent 并在菜单栏隐藏常驻，数据目录位于 `~/Library/Application Support/remote-control`；已登录锁屏状态支持远程解锁与自动解锁（需辅助功能权限、「我的设备」），不支持 FileVault 开机首次登录前与注销登录界面。
- **Linux**：桌面端支持登录自启（XDG Autostart）、系统托盘与 `remote-control host` / `systemd --user` 后台常驻；运行 `remote-control install-unlock-helper` 安装系统解锁助手后，支持对已登录图形会话进行远程锁屏解锁（「我的设备」）；无头服务器可直接安装 `headless` 包提供远程终端与文件传输。

### 4. AI Agent 与 CLI

主控端打开 **「设置 → AI 集成 → 配置 AI Skills → 安装」**，Claude Code / Codex 就能直接跨电脑干活，主要分两块：

- **直接操控桌面软件（不靠命令行，Windows / macOS 被控）**：AI 能远程看屏幕、识别窗口里的按钮和输入框，直接**点击、打字、滚轮、切窗口**——用来操作微信、浏览器、客户端这类没有命令行的图形软件（Windows 装后台服务后锁屏或无屏也能跑；macOS 需已解锁桌面，`shot` 需 macOS 14+，`ui` 需辅助功能权限且不支持 `--bg` 后台点击）。
- **远程命令行与传文件（Win / macOS / Linux 通用）**：直接连对方终端、跑命令、双向传文件或文件夹。

安全上，「我的设备」免确认执行，其他已信任或临时设备在 Windows / macOS 被控端会弹窗确认一次并在 10 分钟空闲内免重复确认（锁屏或断开即失效）；默认只用普通用户权限并记本地日志，`--admin` 提权仅限 Windows 后台服务 +「我的设备」（也可运行 `remote-control set ai-admin off` 彻底禁用）。

常用命令（Windows 需写 `remote-control.exe` 完整路径）：

```powershell
# 1. 直接操控桌面界面（Windows / macOS 被控）
remote-control shot laptop                              # 截屏看画面
remote-control windows laptop --filter 记事本 --wait 5   # 找窗口
remote-control ui tree laptop --hwnd 12345              # 读窗口里的按钮和控件，配合 click / type 直接操作

# 2. 远程命令行与传文件（Win / macOS / Linux 通用）
remote-control devices                                  # 看在线设备
remote-control shell laptop                             # 开远程终端
remote-control exec laptop "git status"                 # 远程跑命令
remote-control cp .\src laptop:Desktop --exclude target # 传文件或文件夹（参数对调即下载）
```

<details>
<summary>查看全部 CLI 命令</summary>

| 命令                                                        | 作用                                                                                                                                      |
| ----------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------- |
| `remote-control`                                            | 打开大厅窗口                                                                                                                              |
| `devices`                                                   | 列出设备及在线状态（Windows / macOS 支持 `--json`）                                                                                       |
| `view <设备>`                                               | 直接打开指定设备的远程桌面会话窗口                                                                                                        |
| `code`                                                      | 生成一次性连接码 `rc1…`（Windows / macOS，`--json` 看详情）；主控加 `--batch` 生成批量装机码（`--ttl` / `--max-devices` / `--revoke`）    |
| `shell <设备>`                                              | 进入远程交互式终端（Windows 为 PowerShell，macOS 为 zsh，Linux 为登录 shell）                                                             |
| `exec <设备> "<命令>"`                                      | 远程执行命令（支持 `--shell`、`--stdin`、`-f`、`--timeout`、`--detach`；`--admin` 仅限 Windows）                                          |
| `cp <源> <目标>`                                            | 传文件或文件夹（支持 `--exclude`、`--max-size`，远程侧写 `设备:路径`）                                                                    |
| `windows <设备>`                                            | 列出远程窗口（Windows / macOS，支持 `--filter`、`--wait`、`--json`）                                                                      |
| `shot <设备> [输出路径]`                                    | 远程截屏（Windows / macOS 14+ 被控，默认 JPEG，支持 `--hwnd`、`--monitor`、`--region`、`--vdisplay`、`--format`）                         |
| `ui <子命令> <设备>`                                        | 远程操控界面（Windows / macOS 被控，`tree` / `invoke` / `set-value` / `click` / `type` / `key` / `scroll` / `focus`；`--bg` 仅 Windows）  |
| `vdisplay <子命令>`                                         | 管理本机虚拟屏（Windows / macOS：`status` / `add` / `list` / `close`；驱动 `install` / `uninstall` 仅 Windows）                           |
| `deploy --config <文件>`                                    | 按 `deploy.toml` 一键初始化配置并安装服务（仅 Windows）                                                                                   |
| `set <设置> <值> …`                                         | 修改本机设置（Windows / macOS），见[第 6 节](#6-命令行配置与批量部署批量部署仅-windows-被控端)                                            |
| `install-service` / `uninstall-service` / `restart-service` | 安装 / 卸载 / 重启后台服务（仅 Windows，需管理员）                                                                                        |
| `service-status`                                            | 查看后台服务状态（仅 Windows）                                                                                                            |
| `install-unlock-helper` / `uninstall-unlock-helper`         | 安装 / 卸载系统锁屏解锁助手（仅 Linux 桌面端，需 `pkexec` / root）                                                                        |
| `doctor`                                                    | 网络诊断（IPv6 / 防火墙 / 中转；Linux 无头版不含）                                                                                        |
| `update`                                                    | 检查并安装更新（`--check` / `-y`，Windows 与可写 macOS `.app` 支持自动替换；Linux 不支持）                                                |
| `id` / `host`                                               | 显示本机 64 位设备 ID / 无窗口后台在线                                                                                                    |

> 注：Linux 端仅提供 `id`、`host`、`devices`、`shell`、`exec`、`cp`（桌面端另含 `view`、`doctor`、`install-unlock-helper`、`uninstall-unlock-helper`）。

</details>

### 5. 部署自建中转（无法直连时必需）

```yaml
services:
  rc-relay:
    image: ghcr.io/peteroooooooo/rc-relay:latest
    container_name: rc-relay
    restart: unless-stopped
    network_mode: host
    volumes:
      - rc-relay:/var/lib/rc-relay

volumes:
  rc-relay:
```

1. 防火墙与安全组放行 `7843/TCP`、`7843/UDP`（中转与 UDP 快速通道）和 `7842/UDP`（NAT 打洞）。
2. 从 `docker logs rc-relay` 或 `docker exec -it rc-relay ui` 复制中转码 `rcr1…`，粘贴到各端 **「设置 → 自建中转」**（批量部署时直接填进 `deploy.toml` 或 `set relay`）。
3. 家宽 / 树莓派部署见 [家宽自建中转说明](docs/guides/home-relay.md)，自定义域名与证书见 [apps/rc-relay/README.md](apps/rc-relay/README.md)。

   <img src="docs/images/relay-tui.png" alt="自建中转 TUI" />

### 6. 命令行配置与批量部署（批量部署仅 Windows 被控端）

面向多台 Windows 被控电脑的**零确认批量装机、远程改配置/换中转与一键批量升级**，完整指南见 [批量部署与远程运维](docs/guides/remote-deploy.md)（基础 `set` 命令及 `set boot` 同样适用于 macOS）。

- **图形界面（发给他人双击安装）**：主控端运行 `remote-control set fleet on` 开启设置页「远程运维与批量部署」，点击 **导出 `deploy.toml`**（或 **复制 PowerShell 命令**），发给目标电脑执行即可自动装服务并加入主控列表，双端免确认。
- **命令行部署**：

```powershell
# 主控端：生成批量码 rcb1…（默认 24 小时 / 50 台，随时 --revoke 作废）
remote-control code --batch

# 被控端：配置并安装后台服务（纯局域网可省略 relay rcr1…）
remote-control set relay rcr1… public off host-only on allow <主控批量码>
remote-control install-service
```

> 批量加入为**单向授权**（主控可免确认控制、改配置和升级，被控不能反控主控）；制作系统克隆母盘时请勿打包 `%APPDATA%\remote-control\device.key`。

<details>
<summary>查看 <code>set</code> 参数速查与 <code>.bat</code> 模板</summary>

| 设置                            | 值                                | 说明                                                                                                                                |
| ------------------------------- | --------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------- |
| `relay`                       | `rcr1…`                        | 加入自建中转（可重复填写多个，自动择优）                                                                                            |
| `allow`                       | `rcb1…` / `rc1…` / 64 位 ID | 推荐填批量码 `rcb1…`（自动加入主控列表，同网跨网通用）；填设备 ID 仅开启本机免确认，仅适合同局域网自动发现或主控已有该设备记录时 |
| `revoke`                      | 64 位 ID 或 `rc1…`             | 撤销该主控权限并立即断开连接                                                                                                        |
| `public` / `lan`            | `on` / `off`                  | 公网辅助连接 / 局域网发现                                                                                                           |
| `name`                        | 名称（`""` 用计算机名）         | 设备名称                                                                                                                            |
| `language`                    | `auto` / `zh` / `en`        | 界面语言                                                                                                                            |
| `boot` / `lock` / `awake` | `on` / `off`                  | 开机自启（macOS 同步 LaunchAgent）/ 锁屏控制 / 插电防休眠（后两项需 Windows 后台服务）                                               |
| `host-only`                   | `on` / `off`                  | 仅被控模式（隐藏主控入口）                                                                                                          |
| `fleet`                       | `on` / `off`                  | 显示 / 隐藏设置页「远程运维与批量部署」及右键「远程配置」                                                                           |
| `ai-admin`                    | `on` / `off`                  | 允许 AI / CLI 使用 `--admin` 提权（默认开启，需 Windows 后台服务）                                                                  |

将 `部署.bat` 与 `remote-control.exe` 放在同一文件夹，右键「以管理员身份运行」：

```bat
@echo off
"%~dp0remote-control.exe" set relay rcr1… public off host-only on allow <主控批量码>
"%~dp0remote-control.exe" install-service
pause
```

</details>

---

## 更新与许可

- **应用内自动更新（GitHub + CNB 双源）**：Windows、Android 与 macOS 均支持在 **「设置 → 检查更新」** 或运行 `remote-control update` 升级（macOS 在可写 `.app` 且非 App Translocation 时自动就地替换，否则下载校验包手动覆盖）。
- **手动下载升级（均已同步 GitHub Releases + CNB 镜像）**：Linux（下载 `.deb` 覆盖安装或替换 `.tar.gz`）、iOS（重新自签 `.ipa`）与 HarmonyOS NEXT（重新自签 `.hap`）暂不支持应用内自动更新。
- AGPL-3.0 许可证，见 [LICENSE](LICENSE)。社区交流：[GitHub Discussions](https://github.com/Peteroooooooo/remote-control/discussions) · [QQ 群](https://qm.qq.com/q/lFZXQWzKuW) · [Telegram 群](https://t.me/+ajbWIp_ct8kwNzc0) · [LINUX DO 讨论帖](https://linux.do/t/topic/3382510)。

## 代码签名政策（Code signing policy）

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

- **Committers and reviewers**: [Peteroooooooo](https://github.com/Peteroooooooo)
- **Approvers**: [Peteroooooooo](https://github.com/Peteroooooooo)
- **Privacy policy**: This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it. (本程序不会向任何其他网络系统传输信息，除非由用户或安装/操作者明确发起连接、中转或检查更新。)
