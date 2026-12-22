import { i18n } from '@kit.LocalizationKit';
import type { MonitorInfo } from '../core/Models';

export type AppLang = 'system' | 'zh' | 'en';

export const RC_APP_LANG_KEY: string = 'rcAppLang';
export const RC_SYSTEM_LANG_KEY: string = 'rcSystemLang';
export const RC_LANG_VERSION_KEY: string = 'rcLangVersion';

let currentLangPref: AppLang = 'system';

function bumpLangVersion(): void {
  const cur: number = AppStorage.get<number>(RC_LANG_VERSION_KEY) ?? 0;
  AppStorage.setOrCreate<number>(RC_LANG_VERSION_KEY, cur + 1);
}

function detectSystemIsEnglish(): boolean {
  const storedSys: string | undefined = AppStorage.get<string>(RC_SYSTEM_LANG_KEY);
  if (storedSys && storedSys.length > 0) {
    return !storedSys.toLowerCase().startsWith('zh');
  }
  try {
    const lang = i18n.System.getSystemLanguage().toLowerCase();
    return lang.length > 0 && !lang.startsWith('zh');
  } catch {
    return false;
  }
}

export function syncSystemLanguage(systemLang: string): void {
  const normalized: string = systemLang.toLowerCase().startsWith('zh') ? 'zh' : 'en';
  const prev: string | undefined = AppStorage.get<string>(RC_SYSTEM_LANG_KEY);
  AppStorage.setOrCreate<string>(RC_SYSTEM_LANG_KEY, normalized);
  if (prev !== normalized) {
    bumpLangVersion();
  }
}

export function setAppLanguage(lang: AppLang): void {
  const prev: AppLang | undefined = AppStorage.get<AppLang>(RC_APP_LANG_KEY);
  currentLangPref = lang;
  AppStorage.setOrCreate<AppLang>(RC_APP_LANG_KEY, lang);
  if (prev !== lang) {
    bumpLangVersion();
  }
}

export function getAppLanguage(): AppLang {
  return AppStorage.get<AppLang>(RC_APP_LANG_KEY) ?? currentLangPref;
}

export function isEnglish(): boolean {
  const pref: AppLang = getAppLanguage();
  if (pref === 'en') {
    return true;
  }
  if (pref === 'zh') {
    return false;
  }
  return detectSystemIsEnglish();
}

const ZH_ENTRIES: Array<[string, string]> = [
  // Common
  ['common.appName', 'Remote Control'],
  ['common.back', '返回'],
  ['common.close', '关闭'],
  ['common.cancel', '取消'],
  ['common.confirm', '确定'],
  ['common.done', '完成'],
  ['common.retry', '重试'],
  ['common.refresh', '刷新'],
  ['common.settings', '设置'],
  ['common.rotateScreen', '切换横竖屏'],
  ['common.savedTick', '✓ 已保存'],
  ['common.copy', '复制'],
  ['common.copiedTick', '✓ 已复制'],
  ['common.on', '已开启'],
  ['common.off', '已关闭'],
  ['common.auto', '自动'],
  ['common.native', '原生'],
  ['common.delete', '删除'],
  ['common.rename', '重命名'],

  // Lobby & Devices
  ['lobby.title', 'Remote Control'],
  ['lobby.addComputer', '添加电脑'],
  ['lobby.addComputerHint', '添加电脑（长按直接扫码）'],
  ['lobby.pullToRefresh', '下拉刷新'],
  ['lobby.releaseToRefresh', '松手刷新'],
  ['lobby.scanningLan', '正在扫描局域网…'],
  ['lobby.availableDevices', '发现设备'],
  ['lobby.offlineDevices', '离线'],
  ['lobby.scanningEmpty', '正在扫描局域网内的电脑…'],
  ['lobby.unitDevices', '台'],
  ['lobby.footnote', '下拉刷新局域网电脑 · 远程连接点右上角 +（长按直接扫码）'],
  ['lobby.initFailed', '初始化失败：{0}'],
  ['devices.statusAsking', '请求互相记住'],
  ['devices.statusSentRemember', '已发送记住请求 · 等待电脑端同意'],
  ['devices.statusChecking', '检测连接中…'],
  ['devices.statusUnreachable', '无法连接'],
  ['devices.statusRefused', '对方拒绝连接'],
  ['devices.statusOffline', '离线'],
  ['devices.statusTryingDirect', '正在尝试直连'],
  ['devices.statusDirect', '直连'],
  ['devices.statusLanDirect', '局域网直连'],
  ['devices.statusRelay', '中转'],
  ['devices.statusLan', '局域网'],
  ['devices.btnRefuse', '拒绝'],
  ['devices.btnAgree', '同意'],
  ['devices.btnRemember', '记住'],
  ['devices.menuRename', '重命名'],
  ['devices.menuForget', '忘记此电脑'],
  ['devices.menuRemove', '从列表移除'],
  ['devices.menuRecheck', '重新检测连接'],
  ['devices.incomingAskTitle', '「{0}」想记住这台设备'],
  ['devices.incomingAskSubtitle', '同意后双方会保存设备信息，以后可从本设备发起连接（是否免确认由电脑端设置决定）'],
  ['devices.rechecking', '正在重新检测连接…'],

  // AddDevice & QR Scanner
  ['add.title', '添加电脑或中转'],
  ['add.scanTitle', '扫一扫连接'],
  ['add.scanSubtitle', '对准电脑屏幕二维码，或从相册选择图片'],
  ['add.orPaste', '或粘贴文字连接码 / 中转码'],
  ['add.placeholder', '粘贴 rc1… 连接码或 rcr1… 中转码'],
  ['add.pasteClipboard', '从剪贴板粘贴'],
  ['add.btnAdd', '添加'],
  ['add.pasteEmpty', '请先粘贴连接码或自建中转码'],
  ['add.pasteError', '解析失败'],
  ['scanner.title', '扫一扫'],
  ['scanner.torch', '手电筒'],
  ['scanner.alignHint', '对准电脑上的连接二维码（也支持中转码）'],
  ['scanner.invalidCode', '这不是 Remote Control 连接码'],
  ['scanner.recognized', '识别成功 · 正在添加…'],
  ['scanner.photoPicker', '相册选图'],
  ['scanner.switchPaste', '手动粘贴码'],
  ['scanner.permTitle', '需要相机权限以扫描二维码'],
  ['scanner.permSubtitle', '你也可以直接从相册选图，无需相机权限'],
  ['scanner.permGrant', '授权相机'],
  ['scanner.noQrInPhoto', '图片中未识别到有效的连接二维码'],

  // Hub
  ['hub.allApps', '全部'],
  ['hub.enterFullscreen', '进入全屏'],
  ['hub.tapFullscreen', '轻点进入全屏'],
  ['hub.minimized', '已最小化'],
  ['hub.waitingWindows', '等待同步运行中窗口（点上方画面直接进入桌面）'],
  ['hub.connecting', '连接中…'],
  ['hub.waitingConsent', '等待电脑允许…'],
  ['hub.loadingFrame', '正在加载画面…'],
  ['hub.disconnected', '连接已断开'],
  ['hub.reconnect', '重新连接'],
  ['hub.waitingDirect', '等待直连恢复…'],
  ['hub.connected', '已连接'],
  ['hub.connFailed', '连接失败'],
  ['hub.monPrimary', '主屏'],
  ['hub.monScreen', '屏幕'],
  ['hub.monVirtual', '虚拟屏'],
  ['hub.monKindPersistent', '常驻'],
  ['hub.monKindTemp', '临时'],
  ['hub.monKindAuto', '自动'],
  ['hub.createVirtualDisplay', '新建虚拟屏'],
  ['hub.closeVirtualDisplay', '关闭虚拟屏'],
  ['hub.vdModalTitle', '新建虚拟屏'],
  ['hub.vdModeAuto', '自动适配屏幕'],
  ['hub.vdModeCustom', '自定义'],
  ['hub.vdCreateBtn', '创建'],
  ['hub.vdNoDisplayTitle', '对方没有可用显示器'],
  ['hub.vdNoDisplayMacHint', 'Mac 没有可用的屏幕：请唤醒 Mac 或连接显示器，画面会自动恢复'],
  ['hub.vdNoDriverTitle', '对方没有显示器，且未安装虚拟屏驱动'],
  ['hub.vdInstallingDriver', '正在远程安装虚拟屏驱动…'],
  ['hub.vdInstallDriverBtn', '远程安装'],
  ['hub.vdDriverFailed', '虚拟屏驱动安装失败'],
  ['hub.privacyScreen', '隐私屏'],
  ['hub.privacyActive', '隐私屏已开启'],
  ['hub.privacyStarting', '正在开启…'],
  ['hub.privacyStopping', '正在关闭…'],
  ['hub.privacyTimeout', '主机尚未确认，请重试'],
  ['hub.privacyOnDesc', '断开后将自动锁定对方电脑'],
  ['hub.privacyOffDesc', '开启后，对方屏幕不再显示桌面'],
  ['hub.privacyTurnOn', '开启'],
  ['hub.privacyTurnOff', '关闭'],
  ['hub.privacyNoPerm', '仅免确认设备（我的设备）可用'],
  ['hub.privacyAutoEnable', '连接此电脑时自动开启'],
  ['hub.privacyModeLabel', '隐私方式'],
  ['hub.privacyModeSwitchHint', '关闭隐私屏后可切换'],
  ['hub.privacyModeOverlay', '黑屏遮罩'],
  ['hub.privacyModePhysical', '物理熄屏'],
  ['hub.privacyModeOverlayDesc', '叠加黑幕并隐藏光标，不改显示器布局，兼容性最好'],
  ['hub.privacyModePhysicalDesc', '切到虚拟屏并断开本地物理屏，不可用时自动回退遮罩'],
  ['hub.lockOnDisconnect', '断开后自动锁屏'],
  ['hub.lockOnDisconnectForced', '隐私屏开启期间自动生效'],

  // Session & Capsule
  ['session.backAgainDisconnect', '再滑一次断开并返回电脑列表'],
  ['session.hevcUnavailable', 'HEVC 解码不可用，请重试连接'],
  ['session.vpnDegradeHint', '检测到系统 VPN，可在代理 App「分应用代理」中排除 Remote Control'],
  ['session.returnHub', '返回导播台'],
  ['capsule.rotate', '旋转画面'],
  ['capsule.trackpad', '触控板'],
  ['capsule.directTouch', '直触'],
  ['capsule.keyboard', '键盘'],
  ['capsule.gamepad', '手柄'],
  ['capsule.files', '文件'],
  ['capsule.more', '更多'],
  ['capsule.disconnect', '断开连接'],

  // Control Center
  ['cc.title', '控制中心'],
  ['cc.display', '显示器'],
  ['cc.quality', '画质'],
  ['cc.bitrateShort', '码率'],
  ['cc.phoneSpeaker', '手机播放'],
  ['cc.relayOnlyShort', '仅走中转'],
  ['cc.statsHudShort', '状态浮窗'],
  ['cc.currentDisplay', '当前显示器'],
  ['cc.manage', '管理'],
  ['cc.allDisplays', '所有显示器'],
  ['cc.currentBadge', '当前'],
  ['cc.inUse', '使用中'],
  ['cc.switch', '切换'],
  ['cc.remove', '移除'],
  ['cc.displayTitle', '显示器与虚拟屏'],
  ['cc.displaySub', '切屏 · 新建或移除虚拟屏'],
  ['cc.displayTitleMac', '显示器'],
  ['cc.displaySubMac', '切换 Mac 的显示器'],
  ['cc.qualityTitle', '画面与连接方式'],
  ['cc.qualitySub', '分辨率 · 帧率 · 码率 · 文字清晰'],
  ['cc.resolution', '分辨率'],
  ['cc.fps', '帧率'],
  ['cc.bitrate', '码率上限'],
  ['cc.chromaTitle', '色彩与流量'],
  ['cc.chromaSave', '省流模式'],
  ['cc.chromaSharp', '文字清晰 (4:4:4)'],
  ['cc.relayOnlyTitle', '只走中转节点'],
  ['cc.relayOnlySub', '弱网或直连失败时开启（未设首选且中转失败时自动切回）'],
  ['cc.statsHudTitle', '左上角显示帧率与延迟'],
  ['cc.audioTitle', '声音'],
  ['cc.audioSubTitle', '音频编码与声道'],
  ['cc.streamToDevice', '传回本机'],
  ['cc.hostSpeaker', '对方扬声器'],
  ['cc.hostVolume', '电脑音量'],
  ['cc.audioCodec', '编码格式'],
  ['cc.audioChannel', '声道'],
  ['cc.audioStd', '标准'],
  ['cc.audioLossless', '无损 PCM'],
  ['cc.audioLosslessShort', '无损'],
  ['cc.audioStereo', '立体声'],
  ['cc.audioMono', '单声道'],
  ['cc.clipboardAuto', '自动同步剪贴板'],
  ['cc.clipboardSend', '发送本机剪贴板'],
  ['cc.clipboardUnavailable', '没有可发送的剪贴板内容'],
  ['cc.gamepadTitle', '虚拟手柄与键位'],
  ['cc.gamepadSub', 'Xbox 叠加层 · 自定义按键布局'],
  ['cc.showGamepad', '显示虚拟手柄'],
  ['cc.showGamepadSub', 'Xbox 360 映射（9 组可调键位 · 横竖屏独立）'],
  ['cc.editGamepadLayout', '编辑按键布局'],
  ['cc.editGamepadLayoutHint', '拖动 · 大小 · 显隐 · 重置'],
  ['cc.gpOpacity', '整体透明度'],
  ['cc.gpButtonHaptic', '按键触感强度'],
  ['cc.gpGameRumble', '游戏震动反馈'],
  ['cc.gpHapticStyle', '按键触感手感'],
  ['cc.gpStickEdge', '摇杆边缘轻触反馈'],
  ['cc.gpStickEdgeSub', '推至满偏时轻微震动提示'],
  ['cc.gpDriverTitle', 'ViGEm 虚拟手柄驱动'],
  ['cc.gpDriverReadySub', '主机已就绪，支持游戏直连'],
  ['cc.gpDriverReadyBadge', '已就绪'],
  ['cc.gpDriverMissingSub', '主机尚未安装驱动，点击一键安装'],
  ['cc.gpDriverInstallingSub', '正在电脑端安装虚拟手柄驱动…'],
  ['cc.gpDriverFailedSub', '驱动安装失败，请点击重试'],
  ['cc.gpDriverUnknownSub', '对方电脑版本较旧，请先更新电脑端'],
  ['cc.gpDriverOldBadge', '版本较旧'],
  ['cc.gamepadDriverMissing', '电脑未安装虚拟手柄驱动，手柄输入暂不可用'],
  ['cc.gamepadDriverInstalling', '正在电脑端安装虚拟手柄驱动…'],
  ['cc.gamepadDriverInstalled', '手柄驱动已安装'],
  ['cc.gamepadDriverFailed', '手柄驱动安装失败'],
  ['cc.installGamepadDriver', '安装手柄驱动'],
  ['cc.securityTitle', '安全与隐私'],
  ['cc.securitySub', '隐私屏 · 自动锁屏 · 系统控制'],
  ['cc.privacyOnShort', '隐私屏开'],
  ['cc.systemControlShort', '系统控制'],
  ['cc.privacyLockedBadge', '已锁定'],
  ['cc.privacyForcedLockSub', '隐私屏开启时强制锁定，防止断开泄露'],
  ['cc.lockOnDiscNormalSub', '断开远程会话时自动锁定 Windows'],
  ['cc.lockOnDiscMacSub', '断开远程会话时自动锁定 Mac'],
  ['cc.sendCtrlAltDel', '发送 Ctrl + Alt + Del'],
  ['cc.securityScreenHint', '安全界面'],
  ['cc.sentCtrlAltDel', '已发送 Ctrl + Alt + Del'],
  ['cc.forceQuitMac', '强制退出应用'],
  ['cc.sentForceQuitMac', '已发送 ⌥⌘Esc（强制退出应用）'],
  ['cc.disconnectRemote', '断开远程连接'],

  // Settings
  ['settings.title', '设置'],
  ['settings.secAppearance', '外观与语言'],
  ['settings.themeTitle', '外观主题'],
  ['settings.themeSystem', '跟随系统'],
  ['settings.themeLight', '浅色'],
  ['settings.themeDark', '深色'],
  ['settings.langTitle', '语言'],
  ['settings.langSystem', '跟随系统'],
  ['settings.langZh', '中文'],
  ['settings.langEn', 'English'],
  ['settings.secThisDevice', '本机'],
  ['settings.deviceName', '设备名称'],
  ['settings.deviceId', '设备 ID'],
  ['settings.deviceNameFootnote', '电脑上看到的这台设备的名称，留空则使用设备型号；设备 ID 可用于批量部署免确认授权'],
  ['settings.secPrimaryRelay', '首选中转'],
  ['settings.relayAuto', '不设首选（自动）'],
  ['settings.relayPrimaryFootnote', '走中转时固定走首选；它不可用时自动换到别的中转，恢复后再换回'],
  ['settings.relayAutoFootnote', '每次连接自动选最快的自建中转，变慢时中途换'],
  ['settings.secTouchFeedback', '触控与反馈'],
  ['settings.secNetwork', '网络'],
  ['settings.secAbout', '关于'],
  ['settings.version', '版本'],

  // App Update
  ['upd.idle', '手动检查，不会主动打扰'],
  ['upd.checking', '正在检查更新…'],
  ['upd.upToDate', '已是最新版本'],
  ['upd.found', '发现新版本 v{0}'],
  ['upd.foundPrefix', '发现新版本 v'],
  ['upd.downloading', '正在下载 v{0}'],
  ['upd.downloadingPrefix', '正在下载 v'],
  ['upd.readySuffix', ' 已下载'],
  ['upd.failed', '更新失败：{0}'],
  ['upd.failedPrefix', '更新失败：'],
  ['upd.checkBtn', '检查更新'],
  ['upd.checkingBtn', '检查中…'],
  ['upd.recheckBtn', '再次检查'],
  ['upd.nowBtn', '立即更新'],
  ['upd.updatingBtn', '更新中…'],
  ['upd.installBtn', '安装'],

  // Touch & Feedback Matrix
  ['fb.colMode', '操作方式'],
  ['fb.colRipple', '波纹'],
  ['fb.colHoldRing', '长按圈'],
  ['fb.colHaptic', '震动'],
  ['fb.rowTrackpad', '触控板'],
  ['fb.rowDirect', '模拟直触'],
  ['fb.rowNative', '原生多点'],
  ['fb.rowKeysWheel', '键盘与滚轮'],
  ['fb.rowUi', '界面按钮'],
  ['fb.toggleOn', '开'],
  ['fb.toggleOff', '关'],
  ['fb.hapticOff', '无'],
  ['fb.hapticLight', '轻'],
  ['fb.hapticMedium', '中'],
  ['fb.hapticStrong', '强'],
  ['fb.nativeNote', '原生多点触控的画面圆圈由 Windows 系统绘制，不受此处控制'],
  ['fb.holdCueWarning', '长按右键当前无视觉和震动提示'],
  ['fb.resetDefault', '恢复默认'],
  ['fb.navSubtitle', '波纹 · 长按圈 · 震动强度'],
  ['fb.scrollWheelTitle', '悬浮滚轮'],
  ['fb.scrollWheelSubtitle', '右下角单手滚动轮盘'],
  ['fb.panWheelTitle', '缩放平移轮盘'],
  ['fb.panWheelSubtitle', '触控板放大时显示左下角平移摇杆'],
  ['fb.threeFingerAutoImeTitle', '三指 / 四指轻点弹出系统键盘'],
  ['fb.threeFingerAutoImeSubtitle', '直触与触控板模式下同步弹出系统键盘，支持四指避开系统截屏（关闭仅展开工具栏）'],
  ['fb.tapTextAutoImeTitle', '点击输入框自动弹出系统键盘'],
  ['fb.tapTextAutoImeSubtitle', '点击远程文本输入区域时自动弹出系统键盘（默认关闭）'],

  // Virtual KBM
  ['kbm.title', '虚拟键鼠'],
  ['kbm.subtitle', 'WASD · 镜头 · 轮盘 · 自定义方案'],
  ['kbm.back', '返回'],
  ['kbm.showToggleTitle', '显示虚拟键鼠'],
  ['kbm.showToggleSub', '支持横竖屏独立布局，与虚拟手柄互斥'],
  ['kbm.stateOn', '已开启'],
  ['kbm.stateOff', '已关闭'],
  ['kbm.currentProfile', '当前方案'],
  ['kbm.manageProfiles', '管理方案'],
  ['kbm.cameraModeLabel', '空白区视角模式'],
  ['kbm.cameraFps', 'FPS 镜头'],
  ['kbm.cameraMmoRmb', 'MMO 右键拖'],
  ['kbm.cameraPassthrough', '透传触控'],
  ['kbm.sensitivityLabel', '镜头灵敏度'],
  ['kbm.opacityLabel', '按键不透明度'],
  ['kbm.editLayoutTitle', '编辑按键布局'],
  ['kbm.editLayoutHint', '拖动 · 改键 · 缩放 · 测试'],
  ['kbm.profilesTitle', '方案管理'],
  ['kbm.newProfile', '新建方案'],
  ['kbm.customSection', '自定义方案'],
  ['kbm.templatesSection', '内置模板'],
  ['kbm.emptyCustomHint', '暂无自定义方案，点击右上角新建或直接编辑内置模板'],
  ['kbm.rename', '重命名'],
  ['kbm.duplicate', '复制'],
  ['kbm.delete', '删除'],
  ['kbm.undo', '撤销'],
  ['kbm.redo', '重做'],
  ['kbm.deletedToast', '已删除'],
  ['kbm.copyShareCode', '复制当前方案分享码'],
  ['kbm.importShareCode', '导入方案分享码'],
  ['kbm.importDialogTitle', '导入虚拟键鼠方案'],
  ['kbm.importDialogPlaceholder', '粘贴 JSON 分享码'],
  ['kbm.confirm', '确定'],
  ['kbm.cancel', '取消'],
  ['kbm.shareCopied', '已复制方案分享码'],
  ['kbm.importSuccess', '已导入为新方案'],
  ['kbm.importFailed', '导入失败'],
  ['kbm.unlockCursor', '解锁指针'],
  ['kbm.restoreKbm', '恢复键鼠'],
  ['kbm.addControl', '添加控件'],
  ['kbm.testMode', '测试'],
  ['kbm.backToEdit', '返回编辑'],
  ['kbm.done', '完成'],
  ['kbm.typeKey', '按键 / 鼠标键'],
  ['kbm.typeFireAim', '开火瞄准'],
  ['kbm.typeLookOrb', '右键视角球'],
  ['kbm.typeStick', 'WASD 摇杆'],
  ['kbm.typeWheel', '6 格快捷轮盘'],
  ['kbm.propBind', '改键'],
  ['kbm.propSectors', '轮盘改键'],
  ['kbm.propMode', '模式'],
  ['kbm.propSize', '大小'],
  ['kbm.propClone', '复制'],
  ['kbm.propFixed', '固定'],
  ['kbm.triggerTap', '点按'],
  ['kbm.triggerHold', '按住'],
  ['kbm.triggerToggle', '切换'],
  ['kbm.stickFixed', '固定摇杆'],
  ['kbm.stickFree', '自由摇杆'],
  ['kbm.pickerTabCommon', '常用'],
  ['kbm.pickerTabFull', '全键盘'],
  ['kbm.pickerMouseSection', '鼠标操作'],
  ['kbm.pickerGameKeysSection', '常用游戏键'],
  ['kbm.pickerCombosSection', '常用组合键'],
  ['kbm.pickerLabelPlaceholder', '自定义简称'],
  ['kbm.pickerClear', '清空'],
  ['kbm.pickerNoKey', '未绑定'],
  ['kbm.templateFpsName', 'FPS 射击'],
  ['kbm.templateMmoName', 'MMO / ARPG'],
  ['kbm.customSuffix', '自定义'],
  ['kbm.blankTapTitle', '空白区点击左键'],
  ['kbm.blankTapSubtitle', '轻点发左键 · 长按持续按住左键'],
  ['kbm.editorTestingBadge', '试玩中 · 返回编辑'],
  ['kbm.editorSizeLabel', '大小'],
  ['kbm.editorResetLabel', '重置'],
  ['kbm.editorDiscardTitle', '放弃未保存的布局改动？'],
  ['kbm.editorKeepEditing', '继续编辑'],
  ['kbm.editorDiscardAction', '放弃修改'],
  ['kbm.discardOtherLayout', '放弃另一屏幕方向的布局改动？旋转回去可继续编辑。'],
  ['kbm.capsuleKbmDesc', '虚拟键鼠设置'],
  ['kbm.gyroModeLabel', '陀螺仪辅助瞄准'],
  ['kbm.gyroOff', '关闭'],
  ['kbm.gyroAlways', '始终开启'],
  ['kbm.gyroAimOrFire', '开镜 / 开火时'],
  ['kbm.gyroSensitivityLabel', '陀螺仪灵敏度'],
  ['kbm.gyroUnavailableHint', '当前设备无陀螺仪传感器'],
  ['kbm.pickerModifiersHint', '组合修饰键'],
  ['kbm.triggerTurbo', '连发'],
  ['kbm.turboRateLabel', '频率'],
  ['kbm.turboRateUnit', 'Hz'],
  ['kbm.turboAntiCheatHint', '连发为模拟输入，请勿在强反作弊联机游戏中使用，以免触发封号风险'],
  ['kbm.riskNoticeTitle', '虚拟键鼠使用风险提示'],
  ['kbm.riskNoticeBody', '虚拟键鼠通过模拟键盘和鼠标输入工作，适合单机、PVE 与日常桌面操作。\n\n请勿在启用强反作弊系统（如 ACE、Vanguard、EAC、BattlEye 等）的联机竞技游戏中使用。模拟输入、组合键或连发功能可能触发反作弊检测，导致账号被封禁。'],
  ['kbm.riskNoticeConfirm', '我知道了，继续使用'],
  ['kbm.riskNoticeCancel', '取消'],
  ['kbm.hapticOff', '关'],
  ['kbm.hapticLight', '轻'],
  ['kbm.hapticMedium', '中'],
  ['kbm.hapticStrong', '强'],
  ['kbm.editorHapticLabel', '震动'],
  ['kbm.shareErrorTooLarge', '分享码超过 {0} KiB'],
  ['kbm.shareErrorInvalidJson', '分享码不完整或 JSON 格式有误'],
  ['kbm.shareErrorUnsupportedVersion', '不支持此版本的分享码'],
  ['kbm.shareErrorInvalidSchema', '方案格式有误'],
  ['kbm.shareErrorTooManyControls', '每个布局最多允许 {0} 个控件'],
  ['kbm.shareErrorInvalidKeyBinding', '按键绑定无效'],
  ['kbm.shareErrorInvalidNumber', '方案中包含无效数值'],
  ['kbm.shareErrorCopyFailed', '无法复制分享码，请重试'],

  // Unlock
  ['unlock.title', '解锁远程电脑'],
  ['unlock.subtitle', '电脑当前处于锁屏状态，输入凭据以解锁'],
  ['unlock.pinTab', 'PIN 码'],
  ['unlock.passwordTab', '密码'],
  ['unlock.pinPlaceholder', '输入 Windows PIN 码'],
  ['unlock.passwordPlaceholder', '输入系统登录密码'],
  ['unlock.submit', '解锁'],
  ['unlock.unlocking', '正在解锁…'],
  ['unlock.biometricBtn', '使用生物识别自动解锁'],
  ['unlock.rememberCredential', '加密保存用于自动解锁'],
  ['unlock.failed', '解锁失败，请核对凭据后重试'],

  // Files & Text Transfer
  ['files.title', '文件传输'],
  ['files.send', '文件'],
  ['files.sendText', '发送文字'],
  ['files.sendToCount', '发送 {0} 项到电脑'],
  ['files.transfers', '收发记录'],
  ['files.receiveTitle', '接收这些文件？'],
  ['files.receive', '接收'],
  ['files.install', '安装'],
  ['files.decline', '拒绝'],
  ['files.running', '传输中'],
  ['files.sending', '正在传输'],
  ['files.notification', '传输中'],
  ['files.complete', '已完成'],
  ['files.failed', '传输失败'],
  ['files.open', '打开'],
  ['files.openFailed', '无法打开：{0}'],
  ['files.noViewer', '没有应用可打开此项，请在系统文件管理器中查看'],
  ['files.noItems', '没有可发送的内容'],
  ['files.unreadable', '无法读取所选文件'],
  ['files.skipped', '跳过 {0} 个无法读取的文件'],
  ['files.cacheError', '无法创建缓存目录'],
  ['files.startError', '未能启动文件传输'],
  ['files.transferError', '传输失败：{0}'],
  ['files.saveError', '保存失败：{0}'],
  ['files.targetOffline', '目标电脑未在线，请开机后再发'],
  ['files.targetNotConnected', '当前未连上目标电脑，请稍后重试'],
  ['files.pendingSummary', '{0} · 待收 {1} 项 · {2}'],
  ['files.received', '已接收：{0}'],
  ['files.noOnlineDevice', '暂未发现在线电脑'],
  ['files.chooseDevice', '选择一台在线电脑'],
  ['files.textPlaceholder', '输入要发送的文字或链接'],
  ['files.textReceived', '收到文字'],
  ['files.expiresHint', '30 秒后自动取消'],
  ['text.tile', '文字'],
  ['text.send', '发送'],
  ['text.sendTo', '发文字给 {0}'],
  ['text.chooseTarget', '发送文字到电脑'],
  ['text.invalid', '请输入有效文字，最多 64 KiB'],
  ['text.openLink', '打开链接'],
  ['text.from', '{0} 发来文字'],
  ['text.tapToPreview', '点按查看全文'],
  ['text.previewTitle', '收到的文字'],
  ['text.actionFailed', '操作失败，请重试'],
  ['text.receiptFailed', '未能确认收件'],

  // Doctor (Network Diagnostics)
  ['doctor.title', '网络检测'],
  ['doctor.idle', '检测当前网络、IPv6、NAT 与中转连通性'],
  ['doctor.running', '正在检测，约 3~5 秒…'],
  ['doctor.failed', '检测失败：{0}'],
  ['doctor.start', '开始检测'],
  ['doctor.busy', '检测中…'],
  ['doctor.retest', '重测'],
  ['doctor.expand', '展开 ▾'],
  ['doctor.collapse', '收起 ▴'],
  ['doctor.copyReport', '复制诊断报告'],
  ['doctor.footnote', '仅作只读检测，不会修改设备网络设置'],
];

const EN_ENTRIES: Array<[string, string]> = [
  // Common
  ['common.appName', 'Remote Control'],
  ['common.back', 'Back'],
  ['common.close', 'Close'],
  ['common.cancel', 'Cancel'],
  ['common.confirm', 'Confirm'],
  ['common.done', 'Done'],
  ['common.retry', 'Retry'],
  ['common.refresh', 'Refresh'],
  ['common.settings', 'Settings'],
  ['common.rotateScreen', 'Rotate'],
  ['common.savedTick', '✓ Saved'],
  ['common.copy', 'Copy'],
  ['common.copiedTick', '✓ Copied'],
  ['common.on', 'On'],
  ['common.off', 'Off'],
  ['common.auto', 'Auto'],
  ['common.native', 'Native'],
  ['common.delete', 'Delete'],
  ['common.rename', 'Rename'],

  // Lobby & Devices
  ['lobby.title', 'Remote Control'],
  ['lobby.addComputer', 'Add Computer'],
  ['lobby.addComputerHint', 'Add computer (long-press to scan QR)'],
  ['lobby.pullToRefresh', 'Pull to refresh'],
  ['lobby.releaseToRefresh', 'Release to refresh'],
  ['lobby.scanningLan', 'Scanning local network…'],
  ['lobby.availableDevices', 'Discovered Devices'],
  ['lobby.offlineDevices', 'Offline'],
  ['lobby.scanningEmpty', 'Scanning for computers on LAN…'],
  ['lobby.unitDevices', ''],
  ['lobby.footnote', 'Pull to refresh LAN · Tap + to connect remotely (long-press to scan)'],
  ['lobby.initFailed', 'Init failed: {0}'],
  ['devices.statusAsking', 'Wants to remember each other'],
  ['devices.statusSentRemember', 'Request sent · waiting for approval'],
  ['devices.statusChecking', 'Checking connection…'],
  ['devices.statusUnreachable', 'Unreachable'],
  ['devices.statusRefused', 'Connection refused'],
  ['devices.statusOffline', 'Offline'],
  ['devices.statusTryingDirect', 'Trying direct…'],
  ['devices.statusDirect', 'Direct'],
  ['devices.statusLanDirect', 'LAN Direct'],
  ['devices.statusRelay', 'Relay'],
  ['devices.statusLan', 'LAN'],
  ['devices.btnRefuse', 'Decline'],
  ['devices.btnAgree', 'Accept'],
  ['devices.btnRemember', 'Trust'],
  ['devices.menuRename', 'Rename'],
  ['devices.menuForget', 'Forget Computer'],
  ['devices.menuRemove', 'Remove'],
  ['devices.menuRecheck', 'Retry Connection'],
  ['devices.incomingAskTitle', '"{0}" wants to remember this device'],
  ['devices.incomingAskSubtitle', 'Once accepted, both devices remember each other so you can connect from here (auto-accept is controlled on the computer).'],
  ['devices.rechecking', 'Rechecking connection…'],

  // AddDevice & QR Scanner
  ['add.title', 'Add Computer or Relay'],
  ['add.scanTitle', 'Scan QR Code'],
  ['add.scanSubtitle', 'Point at a desktop QR code or pick an image from Photos'],
  ['add.orPaste', 'Or paste a connection / relay code'],
  ['add.placeholder', 'Paste rc1… or rcr1… code'],
  ['add.pasteClipboard', 'Paste'],
  ['add.btnAdd', 'Add'],
  ['add.pasteEmpty', 'Please paste a connection code or relay code first'],
  ['add.pasteError', 'Failed to parse code'],
  ['scanner.title', 'Scan QR'],
  ['scanner.torch', 'Flashlight'],
  ['scanner.alignHint', 'Align desktop connection or relay QR code in frame'],
  ['scanner.invalidCode', 'Not a Remote Control QR code'],
  ['scanner.recognized', 'Recognized · adding…'],
  ['scanner.photoPicker', 'Photos'],
  ['scanner.switchPaste', 'Paste Code'],
  ['scanner.permTitle', 'Camera permission required'],
  ['scanner.permSubtitle', 'Or pick an image directly from Photos without camera access'],
  ['scanner.permGrant', 'Allow Camera'],
  ['scanner.noQrInPhoto', 'No valid Remote Control QR code found in image'],

  // Hub
  ['hub.allApps', 'All'],
  ['hub.enterFullscreen', 'Fullscreen'],
  ['hub.tapFullscreen', 'Tap for Fullscreen'],
  ['hub.minimized', 'Minimized'],
  ['hub.waitingWindows', 'Waiting for windows (tap preview above for desktop)'],
  ['hub.connecting', 'Connecting…'],
  ['hub.waitingConsent', 'Waiting for desktop approval…'],
  ['hub.loadingFrame', 'Loading video…'],
  ['hub.disconnected', 'Disconnected'],
  ['hub.reconnect', 'Reconnect'],
  ['hub.waitingDirect', 'Reconnecting direct…'],
  ['hub.connected', 'Connected'],
  ['hub.connFailed', 'Connection failed'],
  ['hub.monPrimary', 'Main'],
  ['hub.monScreen', 'Display'],
  ['hub.monVirtual', 'Virtual'],
  ['hub.monKindPersistent', 'Pinned'],
  ['hub.monKindTemp', 'Temp'],
  ['hub.monKindAuto', 'Auto'],
  ['hub.createVirtualDisplay', 'New virtual display'],
  ['hub.closeVirtualDisplay', 'Close virtual display'],
  ['hub.vdModalTitle', 'New Virtual Display'],
  ['hub.vdModeAuto', 'Match Device'],
  ['hub.vdModeCustom', 'Custom'],
  ['hub.vdCreateBtn', 'Create'],
  ['hub.vdNoDisplayTitle', 'No display available on host'],
  ['hub.vdNoDisplayMacHint', 'Wake the Mac or connect a display; the picture comes back on its own'],
  ['hub.vdNoDriverTitle', 'No display and virtual driver not installed'],
  ['hub.vdInstallingDriver', 'Installing virtual display driver…'],
  ['hub.vdInstallDriverBtn', 'Install Driver'],
  ['hub.vdDriverFailed', 'Driver installation failed'],
  ['hub.privacyScreen', 'Privacy Screen'],
  ['hub.privacyActive', 'Privacy screen on'],
  ['hub.privacyStarting', 'Turning on…'],
  ['hub.privacyStopping', 'Turning off…'],
  ['hub.privacyTimeout', 'No confirmation from host. Try again.'],
  ['hub.privacyOnDesc', 'Locks the remote PC on disconnect'],
  ['hub.privacyOffDesc', 'Hides the desktop on the remote screen'],
  ['hub.privacyTurnOn', 'Turn On'],
  ['hub.privacyTurnOff', 'Turn off'],
  ['hub.privacyNoPerm', 'Available only for auto-accept devices'],
  ['hub.privacyAutoEnable', 'Auto-enable on connect'],
  ['hub.privacyModeLabel', 'Privacy Mode'],
  ['hub.privacyModeSwitchHint', 'Turn off to switch'],
  ['hub.privacyModeOverlay', 'Black Overlay'],
  ['hub.privacyModePhysical', 'Physical Off'],
  ['hub.privacyModeOverlayDesc', 'Covers screen in black & hides cursor; keeps display layout, best compatibility'],
  ['hub.privacyModePhysicalDesc', 'Switches to virtual display & disconnects physical monitors; falls back to overlay if unavailable'],
  ['hub.lockOnDisconnect', 'Lock PC on disconnect'],
  ['hub.lockOnDisconnectForced', 'Always on while privacy screen is active'],

  // Session & Capsule
  ['session.backAgainDisconnect', 'Swipe again to disconnect'],
  ['session.hevcUnavailable', 'HEVC decoding is unavailable. Try reconnecting.'],
  ['session.vpnDegradeHint', 'System VPN active — exclude Remote Control in your proxy app split-tunneling'],
  ['session.returnHub', 'Stage'],
  ['capsule.rotate', 'Rotate'],
  ['capsule.trackpad', 'Trackpad'],
  ['capsule.directTouch', 'Touch'],
  ['capsule.keyboard', 'Keyboard'],
  ['capsule.gamepad', 'Gamepad'],
  ['capsule.files', 'Files'],
  ['capsule.more', 'More'],
  ['capsule.disconnect', 'Disconnect'],

  // Control Center
  ['cc.title', 'Control Center'],
  ['cc.display', 'Display'],
  ['cc.quality', 'Quality'],
  ['cc.bitrateShort', 'Bitrate'],
  ['cc.phoneSpeaker', 'Device Audio'],
  ['cc.relayOnlyShort', 'Relay Only'],
  ['cc.statsHudShort', 'Stats Overlay'],
  ['cc.currentDisplay', 'Current Display'],
  ['cc.manage', 'Manage'],
  ['cc.allDisplays', 'All Displays'],
  ['cc.currentBadge', 'Active'],
  ['cc.inUse', 'Active'],
  ['cc.switch', 'Switch'],
  ['cc.remove', 'Remove'],
  ['cc.displayTitle', 'Displays & Virtual'],
  ['cc.displaySub', 'Switch · Create or remove virtual'],
  ['cc.displayTitleMac', 'Displays'],
  ['cc.displaySubMac', "Switch the Mac's displays"],
  ['cc.qualityTitle', 'Picture & Connection'],
  ['cc.qualitySub', 'Resolution · FPS · Bitrate · Sharp text'],
  ['cc.resolution', 'Resolution'],
  ['cc.fps', 'Frame Rate'],
  ['cc.bitrate', 'Max Bitrate'],
  ['cc.chromaTitle', 'Color & Data'],
  ['cc.chromaSave', 'Data Saver'],
  ['cc.chromaSharp', 'Sharp Text (4:4:4)'],
  ['cc.relayOnlyTitle', 'Relay Only'],
  ['cc.relayOnlySub', 'Prefer private relays (falls back to Auto unless a primary relay is set)'],
  ['cc.statsHudTitle', 'Show FPS & latency in top-left'],
  ['cc.audioTitle', 'Audio'],
  ['cc.audioSubTitle', 'Audio Codec & Channels'],
  ['cc.streamToDevice', 'Stream to Device'],
  ['cc.hostSpeaker', 'Host Speaker'],
  ['cc.hostVolume', 'Host Volume'],
  ['cc.audioCodec', 'Codec'],
  ['cc.audioChannel', 'Channels'],
  ['cc.audioStd', 'Standard'],
  ['cc.audioLossless', 'Lossless PCM'],
  ['cc.audioLosslessShort', 'Lossless'],
  ['cc.audioStereo', 'Stereo'],
  ['cc.audioMono', 'Mono'],
  ['cc.clipboardAuto', 'Sync Clipboard Automatically'],
  ['cc.clipboardSend', 'Send Local Clipboard'],
  ['cc.clipboardUnavailable', 'No supported clipboard content to send'],
  ['cc.gamepadTitle', 'Virtual Gamepad'],
  ['cc.gamepadSub', 'Xbox overlay · Custom layout'],
  ['cc.showGamepad', 'Show Virtual Gamepad'],
  ['cc.showGamepadSub', 'Xbox 360 layout (9 groups · per orientation)'],
  ['cc.editGamepadLayout', 'Edit Button Layout'],
  ['cc.editGamepadLayoutHint', 'Drag · Size · Visibility · Reset'],
  ['cc.gpOpacity', 'Overall Transparency'],
  ['cc.gpButtonHaptic', 'Button Haptics'],
  ['cc.gpGameRumble', 'Game Rumble'],
  ['cc.gpHapticStyle', 'Haptic Feel'],
  ['cc.gpStickEdge', 'Stick Edge Tick'],
  ['cc.gpStickEdgeSub', 'Subtle tick when reaching stick edge'],
  ['cc.gpDriverTitle', 'ViGEm Gamepad Driver'],
  ['cc.gpDriverReadySub', 'Host ready for direct game input'],
  ['cc.gpDriverReadyBadge', 'Ready'],
  ['cc.gpDriverMissingSub', 'Not installed on host; tap to install'],
  ['cc.gpDriverInstallingSub', 'Installing driver on remote PC…'],
  ['cc.gpDriverFailedSub', 'Installation failed, tap to retry'],
  ['cc.gpDriverUnknownSub', 'Remote PC is on an older version'],
  ['cc.gpDriverOldBadge', 'Outdated'],
  ['cc.gamepadDriverMissing', 'Virtual gamepad driver not installed on PC'],
  ['cc.gamepadDriverInstalling', 'Installing gamepad driver on PC…'],
  ['cc.gamepadDriverInstalled', 'Gamepad driver installed'],
  ['cc.gamepadDriverFailed', 'Gamepad driver install failed'],
  ['cc.installGamepadDriver', 'Install Driver'],
  ['cc.securityTitle', 'Security & Privacy'],
  ['cc.securitySub', 'Privacy screen · Auto-lock · Controls'],
  ['cc.privacyOnShort', 'Privacy On'],
  ['cc.systemControlShort', 'Controls'],
  ['cc.privacyLockedBadge', 'Locked'],
  ['cc.privacyForcedLockSub', 'Forced on while privacy screen is active'],
  ['cc.lockOnDiscNormalSub', 'Automatically lock Windows on disconnect'],
  ['cc.lockOnDiscMacSub', 'Automatically lock the Mac on disconnect'],
  ['cc.sendCtrlAltDel', 'Send Ctrl + Alt + Del'],
  ['cc.securityScreenHint', 'Security'],
  ['cc.sentCtrlAltDel', 'Sent Ctrl + Alt + Del'],
  ['cc.forceQuitMac', 'Force Quit Apps'],
  ['cc.sentForceQuitMac', 'Sent ⌥⌘Esc (Force Quit)'],
  ['cc.disconnectRemote', 'Disconnect Session'],

  // Settings
  ['settings.title', 'Settings'],
  ['settings.secAppearance', 'Appearance & Language'],
  ['settings.themeTitle', 'Theme'],
  ['settings.themeSystem', 'Auto'],
  ['settings.themeLight', 'Light'],
  ['settings.themeDark', 'Dark'],
  ['settings.langTitle', 'Language'],
  ['settings.langSystem', 'Auto'],
  ['settings.langZh', '中文'],
  ['settings.langEn', 'English'],
  ['settings.secThisDevice', 'This Device'],
  ['settings.deviceName', 'Device Name'],
  ['settings.deviceId', 'Device ID'],
  ['settings.deviceNameFootnote', 'Name shown on computers (blank uses device model); Device ID can be used with batch auto-accept'],
  ['settings.secPrimaryRelay', 'Primary Relay'],
  ['settings.relayAuto', 'Auto (Fastest)'],
  ['settings.relayPrimaryFootnote', 'Uses this relay first; fails over if unreachable and switches back once recovered'],
  ['settings.relayAutoFootnote', 'Automatically picks the best self-hosted relay and switches if it slows down'],
  ['settings.secTouchFeedback', 'Touch & Feedback'],
  ['settings.secNetwork', 'Network'],
  ['settings.secAbout', 'About'],
  ['settings.version', 'Version'],

  // App Update
  ['upd.idle', 'Manual check only'],
  ['upd.checking', 'Checking for updates…'],
  ['upd.upToDate', 'Up to date'],
  ['upd.found', 'Update available v{0}'],
  ['upd.foundPrefix', 'Update available v'],
  ['upd.downloading', 'Downloading v{0}'],
  ['upd.downloadingPrefix', 'Downloading v'],
  ['upd.readySuffix', ' ready'],
  ['upd.failed', 'Update failed: {0}'],
  ['upd.failedPrefix', 'Update failed: '],
  ['upd.checkBtn', 'Check Update'],
  ['upd.checkingBtn', 'Checking…'],
  ['upd.recheckBtn', 'Check Again'],
  ['upd.nowBtn', 'Update Now'],
  ['upd.updatingBtn', 'Updating…'],
  ['upd.installBtn', 'Install'],

  // Touch & Feedback Matrix
  ['fb.colMode', 'Mode'],
  ['fb.colRipple', 'Ripple'],
  ['fb.colHoldRing', 'Hold Ring'],
  ['fb.colHaptic', 'Haptic'],
  ['fb.rowTrackpad', 'Trackpad'],
  ['fb.rowDirect', 'Direct Touch'],
  ['fb.rowNative', 'Native Touch'],
  ['fb.rowKeysWheel', 'Keys & Wheel'],
  ['fb.rowUi', 'UI Controls'],
  ['fb.toggleOn', 'On'],
  ['fb.toggleOff', 'Off'],
  ['fb.hapticOff', 'Off'],
  ['fb.hapticLight', 'Light'],
  ['fb.hapticMedium', 'Med'],
  ['fb.hapticStrong', 'Strong'],
  ['fb.nativeNote', 'Native multi-touch circles are drawn by Windows and are not controlled here.'],
  ['fb.holdCueWarning', 'Long-press right-click currently has no visual or haptic cue.'],
  ['fb.resetDefault', 'Reset'],
  ['fb.navSubtitle', 'Ripple · hold ring · haptic strength'],
  ['fb.scrollWheelTitle', 'Floating Scroll Wheel'],
  ['fb.scrollWheelSubtitle', 'Bottom-right one-handed scroll wheel'],
  ['fb.panWheelTitle', 'Zoom Pan Wheel'],
  ['fb.panWheelSubtitle', 'Bottom-left pan joystick when zoomed in Trackpad mode'],
  ['fb.threeFingerAutoImeTitle', '3/4-Finger Tap System Keyboard'],
  ['fb.threeFingerAutoImeSubtitle', 'Also open system keyboard in Direct & Trackpad modes (4-finger avoids system screenshot; off: toolbar only)'],
  ['fb.tapTextAutoImeTitle', 'Auto-Open Keyboard on Text Tap'],
  ['fb.tapTextAutoImeSubtitle', 'Open the system keyboard automatically when tapping a remote text field (off by default)'],

  // Virtual KBM
  ['kbm.title', 'Virtual KBM'],
  ['kbm.subtitle', 'WASD · Look · Wheel · Custom Profiles'],
  ['kbm.back', 'Back'],
  ['kbm.showToggleTitle', 'Show Virtual KBM'],
  ['kbm.showToggleSub', 'Per-orientation layouts; mutually exclusive with Gamepad'],
  ['kbm.stateOn', 'On'],
  ['kbm.stateOff', 'Off'],
  ['kbm.currentProfile', 'Active Profile'],
  ['kbm.manageProfiles', 'Manage'],
  ['kbm.cameraModeLabel', 'Blank-Area Camera'],
  ['kbm.cameraFps', 'FPS Look'],
  ['kbm.cameraMmoRmb', 'MMO RMB Drag'],
  ['kbm.cameraPassthrough', 'Passthrough'],
  ['kbm.sensitivityLabel', 'Look Sensitivity'],
  ['kbm.opacityLabel', 'Control Opacity'],
  ['kbm.editLayoutTitle', 'Edit Layout'],
  ['kbm.editLayoutHint', 'Drag · Rebind · Scale · Test'],
  ['kbm.profilesTitle', 'Manage Profiles'],
  ['kbm.newProfile', 'New Profile'],
  ['kbm.customSection', 'Custom Profiles'],
  ['kbm.templatesSection', 'Built-in Templates'],
  ['kbm.emptyCustomHint', 'No custom profiles yet. Create one or edit any template.'],
  ['kbm.rename', 'Rename'],
  ['kbm.duplicate', 'Duplicate'],
  ['kbm.delete', 'Delete'],
  ['kbm.undo', 'Undo'],
  ['kbm.redo', 'Redo'],
  ['kbm.deletedToast', 'Deleted'],
  ['kbm.copyShareCode', 'Copy Share Code'],
  ['kbm.importShareCode', 'Import Share Code'],
  ['kbm.importDialogTitle', 'Import Virtual KBM Profile'],
  ['kbm.importDialogPlaceholder', 'Paste JSON share code'],
  ['kbm.confirm', 'Confirm'],
  ['kbm.cancel', 'Cancel'],
  ['kbm.shareCopied', 'Share code copied'],
  ['kbm.importSuccess', 'Imported as new profile'],
  ['kbm.importFailed', 'Import failed'],
  ['kbm.unlockCursor', 'Unlock Cursor'],
  ['kbm.restoreKbm', 'Restore KBM'],
  ['kbm.addControl', 'Add'],
  ['kbm.testMode', 'Test'],
  ['kbm.backToEdit', 'Back to Edit'],
  ['kbm.done', 'Done'],
  ['kbm.typeKey', 'Key / Mouse'],
  ['kbm.typeFireAim', 'Fire + Aim'],
  ['kbm.typeLookOrb', 'RMB Look Orb'],
  ['kbm.typeStick', 'WASD Stick'],
  ['kbm.typeWheel', '6-Sector Wheel'],
  ['kbm.propBind', 'Bind'],
  ['kbm.propSectors', 'Sectors'],
  ['kbm.propMode', 'Mode'],
  ['kbm.propSize', 'Size'],
  ['kbm.propClone', 'Clone'],
  ['kbm.propFixed', 'Fixed'],
  ['kbm.triggerTap', 'Tap'],
  ['kbm.triggerHold', 'Hold'],
  ['kbm.triggerToggle', 'Toggle'],
  ['kbm.stickFixed', 'Fixed Stick'],
  ['kbm.stickFree', 'Free Stick'],
  ['kbm.pickerTabCommon', 'Common'],
  ['kbm.pickerTabFull', 'Full Keys'],
  ['kbm.pickerMouseSection', 'Mouse Actions'],
  ['kbm.pickerGameKeysSection', 'Common Game Keys'],
  ['kbm.pickerCombosSection', 'Common Combos'],
  ['kbm.pickerLabelPlaceholder', 'Custom Label'],
  ['kbm.pickerClear', 'Clear'],
  ['kbm.pickerNoKey', 'Unbound'],
  ['kbm.templateFpsName', 'FPS Shooter'],
  ['kbm.templateMmoName', 'MMO / ARPG'],
  ['kbm.customSuffix', 'Custom'],
  ['kbm.blankTapTitle', 'Blank-area left click'],
  ['kbm.blankTapSubtitle', 'Tap left click · Hold for continuous left click'],
  ['kbm.editorTestingBadge', 'Testing · Back to Edit'],
  ['kbm.editorSizeLabel', 'Size'],
  ['kbm.editorResetLabel', 'Reset'],
  ['kbm.editorDiscardTitle', 'Discard unsaved layout changes?'],
  ['kbm.editorKeepEditing', 'Keep editing'],
  ['kbm.editorDiscardAction', 'Discard'],
  ['kbm.discardOtherLayout', 'Discard unsaved changes to the other orientation? Rotate back to keep editing it.'],
  ['kbm.capsuleKbmDesc', 'Virtual KBM settings'],
  ['kbm.gyroModeLabel', 'Gyro Aiming'],
  ['kbm.gyroOff', 'Off'],
  ['kbm.gyroAlways', 'Always'],
  ['kbm.gyroAimOrFire', 'Aim / Fire'],
  ['kbm.gyroSensitivityLabel', 'Gyro Sensitivity'],
  ['kbm.gyroUnavailableHint', 'Gyroscope not available on this device'],
  ['kbm.pickerModifiersHint', 'Modifiers'],
  ['kbm.triggerTurbo', 'Turbo'],
  ['kbm.turboRateLabel', 'Rate'],
  ['kbm.turboRateUnit', 'Hz'],
  ['kbm.turboAntiCheatHint', 'Turbo uses simulated input. Do not use in competitive games with strict anti-cheat to avoid bans.'],
  ['kbm.riskNoticeTitle', 'Virtual KBM Anti-Cheat Notice'],
  ['kbm.riskNoticeBody', 'Virtual KBM works via simulated keyboard and mouse input and is intended for single-player, PVE, and desktop use.\n\nDo not use it in online competitive games with strict anti-cheat (such as ACE, Vanguard, EAC, or BattlEye). Simulated input, key combos, or Turbo may trigger anti-cheat and result in account bans.'],
  ['kbm.riskNoticeConfirm', 'I Understand, Continue'],
  ['kbm.riskNoticeCancel', 'Cancel'],
  ['kbm.hapticOff', 'Off'],
  ['kbm.hapticLight', 'Light'],
  ['kbm.hapticMedium', 'Med'],
  ['kbm.hapticStrong', 'Strong'],
  ['kbm.editorHapticLabel', 'Haptic'],
  ['kbm.shareErrorTooLarge', 'Share code exceeds {0} KiB'],
  ['kbm.shareErrorInvalidJson', 'Invalid or incomplete JSON'],
  ['kbm.shareErrorUnsupportedVersion', 'Unsupported share code version'],
  ['kbm.shareErrorInvalidSchema', 'Invalid profile format'],
  ['kbm.shareErrorTooManyControls', 'Limit: {0} controls per layout'],
  ['kbm.shareErrorInvalidKeyBinding', 'Invalid key binding'],
  ['kbm.shareErrorInvalidNumber', 'Invalid numeric value'],
  ['kbm.shareErrorCopyFailed', 'Could not copy the share code. Try again.'],

  // Unlock
  ['unlock.title', 'Unlock Remote PC'],
  ['unlock.subtitle', 'The remote computer is locked. Enter credentials to unlock.'],
  ['unlock.pinTab', 'PIN'],
  ['unlock.passwordTab', 'Password'],
  ['unlock.pinPlaceholder', 'Enter Windows PIN'],
  ['unlock.passwordPlaceholder', 'Enter login password'],
  ['unlock.submit', 'Unlock'],
  ['unlock.unlocking', 'Unlocking…'],
  ['unlock.biometricBtn', 'Auto-unlock with Biometrics'],
  ['unlock.rememberCredential', 'Save encrypted for auto-unlock'],
  ['unlock.failed', 'Unlock failed. Check your credentials and try again.'],

  // Files & Text Transfer
  ['files.title', 'File Transfer'],
  ['files.send', 'Files'],
  ['files.sendText', 'Send Text'],
  ['files.sendToCount', 'Send to a computer ({0})'],
  ['files.transfers', 'Transfers'],
  ['files.receiveTitle', 'Accept these files?'],
  ['files.receive', 'Receive'],
  ['files.install', 'Install'],
  ['files.decline', 'Decline'],
  ['files.running', 'Transferring'],
  ['files.sending', 'Transferring'],
  ['files.notification', 'Transfer in progress'],
  ['files.complete', 'Completed'],
  ['files.failed', 'Transfer failed'],
  ['files.open', 'Open'],
  ['files.openFailed', 'Cannot open: {0}'],
  ['files.noViewer', 'No app can open this item. Find it in Files.'],
  ['files.noItems', 'Nothing to send'],
  ['files.unreadable', 'Cannot read selected files'],
  ['files.skipped', 'Skipped: {0} unreadable'],
  ['files.cacheError', 'Cannot create a temporary folder'],
  ['files.startError', 'Could not start the transfer'],
  ['files.transferError', 'Transfer failed: {0}'],
  ['files.saveError', 'Save failed: {0}'],
  ['files.targetOffline', 'This computer is offline. Turn it on before sending.'],
  ['files.targetNotConnected', 'Not connected to this computer yet. Try again.'],
  ['files.pendingSummary', '{0} · {1} to receive · {2}'],
  ['files.received', 'Received: {0}'],
  ['files.noOnlineDevice', 'No online computers found yet'],
  ['files.chooseDevice', 'Choose an online computer'],
  ['files.textPlaceholder', 'Enter text or link to send'],
  ['files.textReceived', 'Incoming text'],
  ['files.expiresHint', 'Expires in 30s'],
  ['text.tile', 'Text'],
  ['text.send', 'Send'],
  ['text.sendTo', 'Send text to {0}'],
  ['text.chooseTarget', 'Send text to a computer'],
  ['text.invalid', 'Enter valid text up to 64 KiB'],
  ['text.openLink', 'Open link'],
  ['text.from', 'Text from {0}'],
  ['text.tapToPreview', 'Tap to preview'],
  ['text.previewTitle', 'Received text'],
  ['text.actionFailed', 'Action failed. Try again.'],
  ['text.receiptFailed', 'Could not send receipt'],

  // Doctor (Network Diagnostics)
  ['doctor.title', 'Network Diagnostics'],
  ['doctor.idle', 'Check network, IPv6, NAT, and relay reachability'],
  ['doctor.running', 'Running diagnostics (~3–5s)…'],
  ['doctor.failed', 'Failed: {0}'],
  ['doctor.start', 'Run Check'],
  ['doctor.busy', 'Checking…'],
  ['doctor.retest', 'Retest'],
  ['doctor.expand', 'Show ▾'],
  ['doctor.collapse', 'Hide ▴'],
  ['doctor.copyReport', 'Copy Report'],
  ['doctor.footnote', 'Read-only diagnostics; never changes device network settings'],
];

const ZH_MAP: Map<string, string> = new Map<string, string>(ZH_ENTRIES);
const EN_MAP: Map<string, string> = new Map<string, string>(EN_ENTRIES);

/**
 * Look up a localized string by dot-key (e.g. `t('lobby.title')`),
 * optionally interpolating `{0}`, `{1}`, ... positional arguments.
 */
export function t(key: string, args?: Array<string | number>): string {
  const table = isEnglish() ? EN_MAP : ZH_MAP;
  let value = table.get(key) ?? ZH_MAP.get(key) ?? key;
  if (args && args.length > 0) {
    for (let i = 0; i < args.length; i++) {
      value = value.split(`{${i}}`).join(String(args[i]));
    }
  }
  return value;
}

/** Formatter matching Android `RcStrings.countDevices`. */
export function countDevices(n: number): string {
  return isEnglish() ? `${n}` : `${n} ${t('lobby.unitDevices')}`;
}

/** 1-based sequential ordinal among virtual displays in the current monitor list (matching Windows viewer). */
export function virtualMonitorOrdinal(monitors: MonitorInfo[], pos: number): number {
  if (pos < 0 || pos >= monitors.length || !monitors[pos].isVirtual) {
    return 0;
  }
  let count = 0;
  for (let i = 0; i <= pos; i++) {
    if (monitors[i].isVirtual) {
      count++;
    }
  }
  return count;
}

/** Formatter matching Windows desktop viewer numbering for virtual displays. */
export function monitorTitle(index: number, primary: boolean, isVirtual: boolean, virtualOrdinal: number): string {
  if (isVirtual) {
    return virtualOrdinal > 0 ? `${t('hub.monVirtual')} ${virtualOrdinal}` : `${t('hub.monVirtual')} ${index + 1}`;
  }
  if (primary) {
    return `${t('hub.monPrimary')} ${index + 1}`;
  }
  return `${t('hub.monScreen')} ${index + 1}`;
}

/** Formatter matching Android `RcStrings.monitorKind`. */
export function monitorKind(kind: number): string {
  if (kind === 1) {
    return t('hub.monKindPersistent');
  }
  if (kind === 2) {
    return t('hub.monKindTemp');
  }
  if (kind === 3) {
    return t('hub.monKindAuto');
  }
  return '';
}

/** Formatter matching Android `RcStrings.fileTargetUnavailable`. */
export function fileTargetUnavailable(status: string): string {
  return status === 'offline' ? t('files.targetOffline') : t('files.targetNotConnected');
}

/** Formatter matching Android `RcStrings.fileTransferError`. */
export function fileTransferError(reason?: string): string {
  if (!reason || reason.trim().length === 0) {
    return t('files.failed');
  }
  return t('files.transferError', [reason]);
}

/**
 * Translate native Rust engine status messages when the UI is in English.
 */
export function localizeNativeMessage(raw: string): string {
  if (!isEnglish()) {
    return raw;
  }
  if (raw === '连接码已识别，正在与对方握手…') {
    return 'Connection code recognized, handshaking...';
  }
  if (raw === '连接码已识别。中转未响应，正在尝试直连电脑…') {
    return 'Relay unreachable; trying direct connection...';
  }
  if (raw === '连接码已识别，但中转未响应，也没有可用的直连地址。请让两台设备连同一 Wi-Fi，或检查中转网络后重试。') {
    return 'Relay unreachable and no direct address available. Connect both devices to the same Wi-Fi or check the relay network.';
  }
  if (raw.startsWith('中转未接受该连接码') || raw.startsWith('中转未找到有效邀请')) {
    return 'Relay rejected the connection code (used, expired, or device removed from relay). Confirm the PC is still on this relay and generate a new code.';
  }
  const handshakePrefix = '连接码已识别，但中转握手失败：';
  if (raw.startsWith(handshakePrefix)) {
    return `Connection code recognized, but relay handshake failed: ${raw.substring(handshakePrefix.length)}`;
  }
  if (raw === '对方已把这台设备从设备列表中删除') {
    return 'The computer removed this device from its list';
  }
  if (raw === '连接码已过期（超过 1 小时），请在对方重新复制') {
    return 'Connection code expired (> 1 hour). Copy a new one on the PC.';
  }
  if (raw === '连接码已被其他设备使用，请在对方重新复制') {
    return 'Connection code was already used. Copy a new one on the PC.';
  }
  if (raw === '连接码无效或对方软件已重启，请重新复制') {
    return 'Connection code is invalid or the computer restarted. Copy a new one.';
  }
  return raw;
}
