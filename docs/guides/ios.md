# iOS / iPadOS 控制端使用指南

<p><strong>简体中文</strong> · <a href="ios.en.md">English</a></p>

用 iPhone 或 iPad 控制 Windows、macOS 或 Linux 电脑（连接 Mac 时自动切换 Mac 键位与快捷键）。iOS / iPadOS 端只做主控，不能被控。

- **系统要求**：iOS / iPadOS 16.0 及以上（arm64）。
- **安装（自签）**：目前暂未上架 App Store，可从 [GitHub Releases](https://github.com/Peteroooooooo/remote-control/releases/latest) 或 [CNB 国内镜像](https://cnb.cool/peteroooooooo/remote-control/-/releases) 下载未签名 IPA（`remote-control-ios-unsigned.ipa`），通过 Sideloadly / AltStore / SideStore / TrollStore 自签安装；设备上需在 **设置 → 隐私与安全性** 开启「开发者模式」并信任对应开发者证书。免费 Apple ID 签出的包每 7 天需重签一次。
- **更新**：iOS 不支持应用内自更新，请从 GitHub Releases 或 CNB 镜像下载最新 IPA 重新自签安装。

> [!IMPORTANT]
> **版本兼容性说明**：遇到大版本迭代时，新旧版本之间**不一定兼容**。更新时请将 **Windows / macOS / Linux 电脑端、Android / iOS 端以及自建中转服务器同时升级到最新版**，避免无法连接或中途断连。

---

## 1. 连接电脑

- **同一局域网**：首次打开请允许「本地网络」权限。因无 Apple 组播权限，局域网发现采用单播扫网段（最大 `/23`），同网段电脑会自动出现，点一下即连。
- **跨网络（粘贴或扫码）**：点右上角 **+** 粘贴 `rc1…` 连接码，或直接相机扫码 / 从相册选二维码图片添加。
- **自建中转**：同样粘贴或扫描 `rcr1…` 中转码；支持配置多个自建中转并自动择优或指定首选中转，内置「网络诊断」一键排查连通性。

## 2. 三层界面与画中画

连上电脑先进入**电脑导播台**（设备列表 → 导播台 → 全屏），展示实时桌面预览、多屏切换、正在运行的窗口卡片与底部应用 Dock：

- 点击桌面预览直接进入全屏；点击窗口卡片或 Dock 图标可快速置前或全屏查看。
- 支持 **VideoToolbox 硬解**与**实时画中画（PiP）**，切去其他 App 时画面可小窗悬浮、音频持续播放。
- **后台行为**：iOS 无常驻前台服务，切到后台约 30 秒会被系统挂起；无活跃画中画时离开超过 3 分钟（180 秒）会自动断开连接。

## 3. 操控方式

- **触控板 / 直触双模式**：支持单指移动与点按、双指右键与滚动、双指缩放、滚轮与平移轮盘，以及悬浮电脑键盘、快捷键条与粘滞修饰键（`Ctrl` / `Alt` / `Shift` / `Win` 或 Mac 对应键）。
- **Apple Pencil**：支持压感、倾角、悬停预览以及双击切换橡皮擦。
- **iPad 外接键鼠**：支持物理键盘与外接鼠标，并支持相对鼠标锁定。
- **双向剪贴板**：支持文字与图片剪贴板双向同步。

## 4. 暂不支持

- 不能作为被控端被其他设备控制。
- 暂不支持屏幕虚拟手柄或屏幕虚拟键鼠（已支持最多 4 个实体蓝牙/USB 手柄直通与震动反馈，需 Windows 被控端）。
- 不支持应用内自动更新。
