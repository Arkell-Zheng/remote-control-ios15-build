import { AppLanguage } from '../model/Models';
import type { MonitorInfo } from '../model/Models';
import {
  KBM_MAX_CONTROLS,
  KBM_MAX_SHARE_BYTES,
  KbmImportErrorCode,
} from '../input/VirtualKbmModels';
import type { KbmStrings } from '../input/VirtualKbmModels';

export interface RcStringsData {
  readonly isEn: boolean;

  // Common
  readonly back: string;
  readonly close: string;
  readonly cancel: string;
  readonly confirm: string;
  readonly retry: string;
  readonly settings: string;
  readonly rotateScreen: string;
  readonly savedTick: string;

  // Settings
  readonly secAppearance: string;
  readonly themeTitle: string;
  readonly themeSystem: string;
  readonly themeLight: string;
  readonly themeDark: string;
  readonly langTitle: string;
  readonly langSystem: string;
  readonly langZh: string;
  readonly langEn: string;
  readonly secThisDevice: string;
  readonly deviceNameLabel: string;
  readonly deviceIdLabel: string;
  readonly copyBtn: string;
  readonly copiedTick: string;
  readonly deviceNameFootnote: string;
  readonly secPrimaryRelay: string;
  readonly relayAuto: string;
  readonly relayPrimaryFootnote: string;
  readonly relayAutoFootnote: string;
  readonly secNetwork: string;
  readonly netCheckTitle: string;
  readonly netCheckIdle: string;
  readonly netCheckRunning: string;
  readonly netCheckFailedPrefix: string;
  readonly netCheckStart: string;
  readonly netCheckBusy: string;
  readonly netCheckExpand: string;
  readonly netCheckCollapse: string;
  readonly netCheckRetest: string;
  readonly netCheckCopyReport: string;
  readonly netCheckFootnote: string;
  readonly secAbout: string;
  readonly updIdle: string;
  readonly updChecking: string;
  readonly updUpToDate: string;
  readonly updFoundPrefix: string;
  readonly updDownloadingPrefix: string;
  readonly updReadySuffix: string;
  readonly updFailedPrefix: string;
  readonly updCheckBtn: string;
  readonly updCheckingBtn: string;
  readonly updRecheckBtn: string;
  readonly updNowBtn: string;
  readonly updUpdatingBtn: string;
  readonly updInstallBtn: string;

  // Devices Home
  readonly addComputerDesc: string;
  readonly pullToRefresh: string;
  readonly releaseToRefresh: string;
  readonly scanningLan: string;
  readonly availableComputers: string;
  readonly offlineComputers: string;
  readonly scanningLanEmpty: string;
  readonly unitDevices: string;
  readonly homeFootnote: string;
  readonly initFailedPrefix: string;
  readonly statusAsking: string;
  readonly statusSentRemember: string;
  readonly statusChecking: string;
  readonly statusUnreachable: string;
  readonly statusRefused: string;
  readonly statusOffline: string;
  readonly statusTryingDirect: string;
  readonly statusDirect: string;
  readonly statusLanDirect: string;
  readonly statusRelay: string;
  readonly statusLan: string;
  readonly btnRefuse: string;
  readonly btnAgree: string;
  readonly btnRemember: string;
  readonly menuRename: string;
  readonly menuForget: string;
  readonly menuRemove: string;
  readonly menuRecheck: string;
  readonly addSheetTitle: string;
  readonly scanHeroTitle: string;
  readonly scanHeroSubtitle: string;
  readonly addSheetOr: string;
  readonly pastePlaceholder: string;
  readonly pasteFromClipboard: string;
  readonly btnAdd: string;

  // QR Scanner
  readonly scannerTitle: string;
  readonly scannerTorch: string;
  readonly scannerAlignHint: string;
  readonly scannerInvalidCode: string;
  readonly scannerRecognized: string;
  readonly scannerPhotoPicker: string;
  readonly scannerSwitchPaste: string;
  readonly scannerPermTitle: string;
  readonly scannerPermSubtitle: string;
  readonly scannerPermGrant: string;
  readonly scannerNoQrInPhoto: string;

  // Hub
  readonly hubAllApps: string;
  readonly hubEnterFullscreen: string;
  readonly hubTapFullscreen: string;
  readonly hubMinimized: string;
  readonly hubWaitingWindows: string;
  readonly hubConnecting: string;
  readonly hubWaitingConsent: string;
  readonly hubLoadingFrame: string;
  readonly hubDisconnected: string;
  readonly hubReconnect: string;
  readonly hubWaitingDirect: string;
  readonly hubConnected: string;
  readonly hubConnFailed: string;
  readonly monPrimary: string;
  readonly monScreen: string;
  readonly monVirtual: string;
  readonly monKindPersistent: string;
  readonly monKindTemp: string;
  readonly monKindAuto: string;
  readonly closeVirtualDisplay: string;
  readonly privacyScreen: string;
  readonly privacyActive: string;
  readonly privacyStarting: string;
  readonly privacyStopping: string;
  readonly privacyTimeout: string;
  readonly privacyOnDesc: string;
  readonly privacyOffDesc: string;
  readonly privacyActiveBtn: string;
  readonly privacyTurnOnBtn: string;
  readonly privacyNoPerm: string;
  readonly privacyAutoEnable: string;
  readonly lockOnDisconnect: string;
  readonly lockOnDisconnectForcedDesc: string;
  readonly createVirtualDisplay: string;

  // Fullscreen
  readonly fsTrackpad: string;
  readonly fsDirectTouch: string;
  readonly fsKeyboard: string;
  readonly fsGamepad: string;
  readonly fsMenu: string;
  readonly gamepadDriverMissing: string;
  readonly gamepadDriverInstalling: string;
  readonly gamepadDriverInstalled: string;
  readonly gamepadDriverFailed: string;
  readonly btnInstallGamepadDriver: string;
  readonly fsDisconnect: string;
  readonly fsDisplay: string;
  readonly fsQuality: string;
  readonly fsResolution: string;
  readonly fsFps: string;
  readonly fsBitrate: string;
  readonly fsAuto: string;
  readonly fsNative: string;
  readonly fsAudio: string;
  readonly fsPhoneSpeaker: string;
  readonly fsPcVolume: string;
  readonly fsLossless: string;
  readonly fsStereo: string;
  readonly fsMono: string;
  readonly fsRelayOnly: string;
  readonly fsStatsHud: string;
  readonly fsVpnDegradeHint: string;
  readonly fsReturnHub: string;

  // Fullscreen Control Center (P2 1+4)
  readonly fsCurrentDisplay: string;
  readonly fsManage: string;
  readonly fsHostSpeaker: string;
  readonly fsStreamToPhone: string;
  readonly fsClipboardAuto: string;
  readonly fsClipboardSend: string;
  readonly fsClipboardUnavailable: string;
  readonly fsNavDisplayTitle: string;
  readonly fsNavDisplaySub: string;
  readonly fsNavDisplaySubMac: string;
  readonly fsNavDisplayTitleMac: string;
  readonly fsNavQualityTitle: string;
  readonly fsNavQualitySub: string;
  readonly fsNavGamepadTitle: string;
  readonly fsNavGamepadSub: string;
  readonly fsNavSecurityTitle: string;
  readonly fsNavSecuritySub: string;
  readonly fsStateOn: string;
  readonly fsStateOff: string;
  readonly fsPrivacyOnShort: string;
  readonly fsSystemControlShort: string;
  readonly fsAllDisplays: string;
  readonly fsCurrentBadge: string;
  readonly fsInUse: string;
  readonly fsSwitch: string;
  readonly fsRemove: string;
  readonly fsBitrateLimit: string;
  readonly fsChromaTitle: string;
  readonly fsChromaSave: string;
  readonly fsChromaSharp: string;
  readonly fsRelayOnlyTitle: string;
  readonly fsRelayOnlySub: string;
  readonly fsShowStatsHudTitle: string;
  readonly fsAudioSubTitle: string;
  readonly fsAudioCodec: string;
  readonly fsAudioChannel: string;
  readonly fsAudioStd: string;
  readonly fsAudioLosslessShort: string;
  readonly fsShowGamepad: string;
  readonly fsShowGamepadSub: string;
  readonly fsEditGamepadLayout: string;
  readonly fsEditGamepadLayoutHint: string;
  readonly fsGpOpacity: string;
  readonly fsGpButtonHaptic: string;
  readonly fsGpGameRumble: string;
  readonly fsGpHapticStyle: string;
  readonly fsGpStickEdge: string;
  readonly fsGpStickEdgeSub: string;
  readonly fsGpDriverTitle: string;
  readonly fsGpDriverReadySub: string;
  readonly fsGpDriverReadyBadge: string;
  readonly fsGpDriverMissingSub: string;
  readonly fsGpDriverInstallingSub: string;
  readonly fsGpDriverFailedSub: string;
  readonly fsGpDriverUnknownSub: string;
  readonly fsGpDriverOldBadge: string;
  readonly fsPrivacyLockedBadge: string;
  readonly fsPrivacyForcedLockSub: string;
  readonly fsLockOnDiscNormalSub: string;
  readonly fsLockOnDiscMacSub: string;
  readonly fsSendCtrlAltDel: string;
  readonly fsSecurityScreenHint: string;
  readonly fsSentCtrlAltDel: string;
  readonly fsForceQuitMac: string;
  readonly fsSentForceQuitMac: string;
  readonly fsDisconnectRemote: string;

  // Virtual Display & MainActivity
  readonly vdModalTitle: string;
  readonly vdModeAuto: string;
  readonly vdModeCustom: string;
  readonly vdCreateBtn: string;
  readonly vdNoDisplayTitle: string;
  readonly vdNoDisplayMacHint: string;
  readonly vdNoDriverTitle: string;
  readonly vdInstallingDriver: string;
  readonly vdInstallDriverBtn: string;
  readonly vdDriverFailed: string;
  readonly toastBackAgain: string;
  readonly toastRechecking: string;
  readonly incomingAskTitleFmt: string;
  readonly incomingAskSubtitle: string;
}

/** 1-based sequential ordinal among virtual displays in the current monitor list (matching Windows viewer). */
export function virtualMonitorOrdinal(monitors: readonly MonitorInfo[], pos: number): number {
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

export class RcStrings implements RcStringsData {
  readonly isEn: boolean;

  // Common
  readonly back: string;
  readonly close: string;
  readonly cancel: string;
  readonly confirm: string;
  readonly retry: string;
  readonly settings: string;
  readonly rotateScreen: string;
  readonly savedTick: string;

  // Settings
  readonly secAppearance: string;
  readonly themeTitle: string;
  readonly themeSystem: string;
  readonly themeLight: string;
  readonly themeDark: string;
  readonly langTitle: string;
  readonly langSystem: string;
  readonly langZh: string;
  readonly langEn: string;
  readonly secThisDevice: string;
  readonly deviceNameLabel: string;
  readonly deviceIdLabel: string;
  readonly copyBtn: string;
  readonly copiedTick: string;
  readonly deviceNameFootnote: string;
  readonly secPrimaryRelay: string;
  readonly relayAuto: string;
  readonly relayPrimaryFootnote: string;
  readonly relayAutoFootnote: string;
  readonly secNetwork: string;
  readonly netCheckTitle: string;
  readonly netCheckIdle: string;
  readonly netCheckRunning: string;
  readonly netCheckFailedPrefix: string;
  readonly netCheckStart: string;
  readonly netCheckBusy: string;
  readonly netCheckExpand: string;
  readonly netCheckCollapse: string;
  readonly netCheckRetest: string;
  readonly netCheckCopyReport: string;
  readonly netCheckFootnote: string;
  readonly secAbout: string;
  readonly updIdle: string;
  readonly updChecking: string;
  readonly updUpToDate: string;
  readonly updFoundPrefix: string;
  readonly updDownloadingPrefix: string;
  readonly updReadySuffix: string;
  readonly updFailedPrefix: string;
  readonly updCheckBtn: string;
  readonly updCheckingBtn: string;
  readonly updRecheckBtn: string;
  readonly updNowBtn: string;
  readonly updUpdatingBtn: string;
  readonly updInstallBtn: string;

  // Devices Home
  readonly addComputerDesc: string;
  readonly pullToRefresh: string;
  readonly releaseToRefresh: string;
  readonly scanningLan: string;
  readonly availableComputers: string;
  readonly offlineComputers: string;
  readonly scanningLanEmpty: string;
  readonly unitDevices: string;
  readonly homeFootnote: string;
  readonly initFailedPrefix: string;
  readonly statusAsking: string;
  readonly statusSentRemember: string;
  readonly statusChecking: string;
  readonly statusUnreachable: string;
  readonly statusRefused: string;
  readonly statusOffline: string;
  readonly statusTryingDirect: string;
  readonly statusDirect: string;
  readonly statusLanDirect: string;
  readonly statusRelay: string;
  readonly statusLan: string;
  readonly btnRefuse: string;
  readonly btnAgree: string;
  readonly btnRemember: string;
  readonly menuRename: string;
  readonly menuForget: string;
  readonly menuRemove: string;
  readonly menuRecheck: string;
  readonly addSheetTitle: string;
  readonly scanHeroTitle: string;
  readonly scanHeroSubtitle: string;
  readonly addSheetOr: string;
  readonly pastePlaceholder: string;
  readonly pasteFromClipboard: string;
  readonly btnAdd: string;

  // QR Scanner
  readonly scannerTitle: string;
  readonly scannerTorch: string;
  readonly scannerAlignHint: string;
  readonly scannerInvalidCode: string;
  readonly scannerRecognized: string;
  readonly scannerPhotoPicker: string;
  readonly scannerSwitchPaste: string;
  readonly scannerPermTitle: string;
  readonly scannerPermSubtitle: string;
  readonly scannerPermGrant: string;
  readonly scannerNoQrInPhoto: string;

  // Hub
  readonly hubAllApps: string;
  readonly hubEnterFullscreen: string;
  readonly hubTapFullscreen: string;
  readonly hubMinimized: string;
  readonly hubWaitingWindows: string;
  readonly hubConnecting: string;
  readonly hubWaitingConsent: string;
  readonly hubLoadingFrame: string;
  readonly hubDisconnected: string;
  readonly hubReconnect: string;
  readonly hubWaitingDirect: string;
  readonly hubConnected: string;
  readonly hubConnFailed: string;
  readonly monPrimary: string;
  readonly monScreen: string;
  readonly monVirtual: string;
  readonly monKindPersistent: string;
  readonly monKindTemp: string;
  readonly monKindAuto: string;
  readonly closeVirtualDisplay: string;
  readonly privacyScreen: string;
  readonly privacyActive: string;
  readonly privacyStarting: string;
  readonly privacyStopping: string;
  readonly privacyTimeout: string;
  readonly privacyOnDesc: string;
  readonly privacyOffDesc: string;
  readonly privacyActiveBtn: string;
  readonly privacyTurnOnBtn: string;
  readonly privacyNoPerm: string;
  readonly privacyAutoEnable: string;
  readonly lockOnDisconnect: string;
  readonly lockOnDisconnectForcedDesc: string;
  readonly createVirtualDisplay: string;

  // Fullscreen
  readonly fsTrackpad: string;
  readonly fsDirectTouch: string;
  readonly fsKeyboard: string;
  readonly fsGamepad: string;
  readonly fsMenu: string;
  readonly gamepadDriverMissing: string;
  readonly gamepadDriverInstalling: string;
  readonly gamepadDriverInstalled: string;
  readonly gamepadDriverFailed: string;
  readonly btnInstallGamepadDriver: string;
  readonly fsDisconnect: string;
  readonly fsDisplay: string;
  readonly fsQuality: string;
  readonly fsResolution: string;
  readonly fsFps: string;
  readonly fsBitrate: string;
  readonly fsAuto: string;
  readonly fsNative: string;
  readonly fsAudio: string;
  readonly fsPhoneSpeaker: string;
  readonly fsPcVolume: string;
  readonly fsLossless: string;
  readonly fsStereo: string;
  readonly fsMono: string;
  readonly fsRelayOnly: string;
  readonly fsStatsHud: string;
  readonly fsVpnDegradeHint: string;
  readonly fsReturnHub: string;

  // Fullscreen Control Center (P2 1+4)
  readonly fsCurrentDisplay: string;
  readonly fsManage: string;
  readonly fsHostSpeaker: string;
  readonly fsStreamToPhone: string;
  readonly fsClipboardAuto: string;
  readonly fsClipboardSend: string;
  readonly fsClipboardUnavailable: string;
  readonly fsNavDisplayTitle: string;
  readonly fsNavDisplaySub: string;
  readonly fsNavDisplaySubMac: string;
  readonly fsNavDisplayTitleMac: string;
  readonly fsNavQualityTitle: string;
  readonly fsNavQualitySub: string;
  readonly fsNavGamepadTitle: string;
  readonly fsNavGamepadSub: string;
  readonly fsNavSecurityTitle: string;
  readonly fsNavSecuritySub: string;
  readonly fsStateOn: string;
  readonly fsStateOff: string;
  readonly fsPrivacyOnShort: string;
  readonly fsSystemControlShort: string;
  readonly fsAllDisplays: string;
  readonly fsCurrentBadge: string;
  readonly fsInUse: string;
  readonly fsSwitch: string;
  readonly fsRemove: string;
  readonly fsBitrateLimit: string;
  readonly fsChromaTitle: string;
  readonly fsChromaSave: string;
  readonly fsChromaSharp: string;
  readonly fsRelayOnlyTitle: string;
  readonly fsRelayOnlySub: string;
  readonly fsShowStatsHudTitle: string;
  readonly fsAudioSubTitle: string;
  readonly fsAudioCodec: string;
  readonly fsAudioChannel: string;
  readonly fsAudioStd: string;
  readonly fsAudioLosslessShort: string;
  readonly fsShowGamepad: string;
  readonly fsShowGamepadSub: string;
  readonly fsEditGamepadLayout: string;
  readonly fsEditGamepadLayoutHint: string;
  readonly fsGpOpacity: string;
  readonly fsGpButtonHaptic: string;
  readonly fsGpGameRumble: string;
  readonly fsGpHapticStyle: string;
  readonly fsGpStickEdge: string;
  readonly fsGpStickEdgeSub: string;
  readonly fsGpDriverTitle: string;
  readonly fsGpDriverReadySub: string;
  readonly fsGpDriverReadyBadge: string;
  readonly fsGpDriverMissingSub: string;
  readonly fsGpDriverInstallingSub: string;
  readonly fsGpDriverFailedSub: string;
  readonly fsGpDriverUnknownSub: string;
  readonly fsGpDriverOldBadge: string;
  readonly fsPrivacyLockedBadge: string;
  readonly fsPrivacyForcedLockSub: string;
  readonly fsLockOnDiscNormalSub: string;
  readonly fsLockOnDiscMacSub: string;
  readonly fsSendCtrlAltDel: string;
  readonly fsSecurityScreenHint: string;
  readonly fsSentCtrlAltDel: string;
  readonly fsForceQuitMac: string;
  readonly fsSentForceQuitMac: string;
  readonly fsDisconnectRemote: string;

  // Virtual Display & MainActivity
  readonly vdModalTitle: string;
  readonly vdModeAuto: string;
  readonly vdModeCustom: string;
  readonly vdCreateBtn: string;
  readonly vdNoDisplayTitle: string;
  readonly vdNoDisplayMacHint: string;
  readonly vdNoDriverTitle: string;
  readonly vdInstallingDriver: string;
  readonly vdInstallDriverBtn: string;
  readonly vdDriverFailed: string;
  readonly toastBackAgain: string;
  readonly toastRechecking: string;
  readonly incomingAskTitleFmt: string;
  readonly incomingAskSubtitle: string;

  constructor(data: RcStringsData) {
    this.isEn = data.isEn;

    this.back = data.back;
    this.close = data.close;
    this.cancel = data.cancel;
    this.confirm = data.confirm;
    this.retry = data.retry;
    this.settings = data.settings;
    this.rotateScreen = data.rotateScreen;
    this.savedTick = data.savedTick;

    this.secAppearance = data.secAppearance;
    this.themeTitle = data.themeTitle;
    this.themeSystem = data.themeSystem;
    this.themeLight = data.themeLight;
    this.themeDark = data.themeDark;
    this.langTitle = data.langTitle;
    this.langSystem = data.langSystem;
    this.langZh = data.langZh;
    this.langEn = data.langEn;
    this.secThisDevice = data.secThisDevice;
    this.deviceNameLabel = data.deviceNameLabel;
    this.deviceIdLabel = data.deviceIdLabel;
    this.copyBtn = data.copyBtn;
    this.copiedTick = data.copiedTick;
    this.deviceNameFootnote = data.deviceNameFootnote;
    this.secPrimaryRelay = data.secPrimaryRelay;
    this.relayAuto = data.relayAuto;
    this.relayPrimaryFootnote = data.relayPrimaryFootnote;
    this.relayAutoFootnote = data.relayAutoFootnote;
    this.secNetwork = data.secNetwork;
    this.netCheckTitle = data.netCheckTitle;
    this.netCheckIdle = data.netCheckIdle;
    this.netCheckRunning = data.netCheckRunning;
    this.netCheckFailedPrefix = data.netCheckFailedPrefix;
    this.netCheckStart = data.netCheckStart;
    this.netCheckBusy = data.netCheckBusy;
    this.netCheckExpand = data.netCheckExpand;
    this.netCheckCollapse = data.netCheckCollapse;
    this.netCheckRetest = data.netCheckRetest;
    this.netCheckCopyReport = data.netCheckCopyReport;
    this.netCheckFootnote = data.netCheckFootnote;
    this.secAbout = data.secAbout;
    this.updIdle = data.updIdle;
    this.updChecking = data.updChecking;
    this.updUpToDate = data.updUpToDate;
    this.updFoundPrefix = data.updFoundPrefix;
    this.updDownloadingPrefix = data.updDownloadingPrefix;
    this.updReadySuffix = data.updReadySuffix;
    this.updFailedPrefix = data.updFailedPrefix;
    this.updCheckBtn = data.updCheckBtn;
    this.updCheckingBtn = data.updCheckingBtn;
    this.updRecheckBtn = data.updRecheckBtn;
    this.updNowBtn = data.updNowBtn;
    this.updUpdatingBtn = data.updUpdatingBtn;
    this.updInstallBtn = data.updInstallBtn;

    this.addComputerDesc = data.addComputerDesc;
    this.pullToRefresh = data.pullToRefresh;
    this.releaseToRefresh = data.releaseToRefresh;
    this.scanningLan = data.scanningLan;
    this.availableComputers = data.availableComputers;
    this.offlineComputers = data.offlineComputers;
    this.scanningLanEmpty = data.scanningLanEmpty;
    this.unitDevices = data.unitDevices;
    this.homeFootnote = data.homeFootnote;
    this.initFailedPrefix = data.initFailedPrefix;
    this.statusAsking = data.statusAsking;
    this.statusSentRemember = data.statusSentRemember;
    this.statusChecking = data.statusChecking;
    this.statusUnreachable = data.statusUnreachable;
    this.statusRefused = data.statusRefused;
    this.statusOffline = data.statusOffline;
    this.statusTryingDirect = data.statusTryingDirect;
    this.statusDirect = data.statusDirect;
    this.statusLanDirect = data.statusLanDirect;
    this.statusRelay = data.statusRelay;
    this.statusLan = data.statusLan;
    this.btnRefuse = data.btnRefuse;
    this.btnAgree = data.btnAgree;
    this.btnRemember = data.btnRemember;
    this.menuRename = data.menuRename;
    this.menuForget = data.menuForget;
    this.menuRemove = data.menuRemove;
    this.menuRecheck = data.menuRecheck;
    this.addSheetTitle = data.addSheetTitle;
    this.scanHeroTitle = data.scanHeroTitle;
    this.scanHeroSubtitle = data.scanHeroSubtitle;
    this.addSheetOr = data.addSheetOr;
    this.pastePlaceholder = data.pastePlaceholder;
    this.pasteFromClipboard = data.pasteFromClipboard;
    this.btnAdd = data.btnAdd;

    this.scannerTitle = data.scannerTitle;
    this.scannerTorch = data.scannerTorch;
    this.scannerAlignHint = data.scannerAlignHint;
    this.scannerInvalidCode = data.scannerInvalidCode;
    this.scannerRecognized = data.scannerRecognized;
    this.scannerPhotoPicker = data.scannerPhotoPicker;
    this.scannerSwitchPaste = data.scannerSwitchPaste;
    this.scannerPermTitle = data.scannerPermTitle;
    this.scannerPermSubtitle = data.scannerPermSubtitle;
    this.scannerPermGrant = data.scannerPermGrant;
    this.scannerNoQrInPhoto = data.scannerNoQrInPhoto;

    this.hubAllApps = data.hubAllApps;
    this.hubEnterFullscreen = data.hubEnterFullscreen;
    this.hubTapFullscreen = data.hubTapFullscreen;
    this.hubMinimized = data.hubMinimized;
    this.hubWaitingWindows = data.hubWaitingWindows;
    this.hubConnecting = data.hubConnecting;
    this.hubWaitingConsent = data.hubWaitingConsent;
    this.hubLoadingFrame = data.hubLoadingFrame;
    this.hubDisconnected = data.hubDisconnected;
    this.hubReconnect = data.hubReconnect;
    this.hubWaitingDirect = data.hubWaitingDirect;
    this.hubConnected = data.hubConnected;
    this.hubConnFailed = data.hubConnFailed;
    this.monPrimary = data.monPrimary;
    this.monScreen = data.monScreen;
    this.monVirtual = data.monVirtual;
    this.monKindPersistent = data.monKindPersistent;
    this.monKindTemp = data.monKindTemp;
    this.monKindAuto = data.monKindAuto;
    this.closeVirtualDisplay = data.closeVirtualDisplay;
    this.privacyScreen = data.privacyScreen;
    this.privacyActive = data.privacyActive;
    this.privacyStarting = data.privacyStarting;
    this.privacyStopping = data.privacyStopping;
    this.privacyTimeout = data.privacyTimeout;
    this.privacyOnDesc = data.privacyOnDesc;
    this.privacyOffDesc = data.privacyOffDesc;
    this.privacyActiveBtn = data.privacyActiveBtn;
    this.privacyTurnOnBtn = data.privacyTurnOnBtn;
    this.privacyNoPerm = data.privacyNoPerm;
    this.privacyAutoEnable = data.privacyAutoEnable;
    this.lockOnDisconnect = data.lockOnDisconnect;
    this.lockOnDisconnectForcedDesc = data.lockOnDisconnectForcedDesc;
    this.createVirtualDisplay = data.createVirtualDisplay;

    this.fsTrackpad = data.fsTrackpad;
    this.fsDirectTouch = data.fsDirectTouch;
    this.fsKeyboard = data.fsKeyboard;
    this.fsGamepad = data.fsGamepad;
    this.fsMenu = data.fsMenu;
    this.gamepadDriverMissing = data.gamepadDriverMissing;
    this.gamepadDriverInstalling = data.gamepadDriverInstalling;
    this.gamepadDriverInstalled = data.gamepadDriverInstalled;
    this.gamepadDriverFailed = data.gamepadDriverFailed;
    this.btnInstallGamepadDriver = data.btnInstallGamepadDriver;
    this.fsDisconnect = data.fsDisconnect;
    this.fsDisplay = data.fsDisplay;
    this.fsQuality = data.fsQuality;
    this.fsResolution = data.fsResolution;
    this.fsFps = data.fsFps;
    this.fsBitrate = data.fsBitrate;
    this.fsAuto = data.fsAuto;
    this.fsNative = data.fsNative;
    this.fsAudio = data.fsAudio;
    this.fsPhoneSpeaker = data.fsPhoneSpeaker;
    this.fsPcVolume = data.fsPcVolume;
    this.fsLossless = data.fsLossless;
    this.fsStereo = data.fsStereo;
    this.fsMono = data.fsMono;
    this.fsRelayOnly = data.fsRelayOnly;
    this.fsStatsHud = data.fsStatsHud;
    this.fsVpnDegradeHint = data.fsVpnDegradeHint;
    this.fsReturnHub = data.fsReturnHub;

    this.fsCurrentDisplay = data.fsCurrentDisplay;
    this.fsManage = data.fsManage;
    this.fsHostSpeaker = data.fsHostSpeaker;
    this.fsStreamToPhone = data.fsStreamToPhone;
    this.fsClipboardAuto = data.fsClipboardAuto;
    this.fsClipboardSend = data.fsClipboardSend;
    this.fsClipboardUnavailable = data.fsClipboardUnavailable;
    this.fsNavDisplayTitle = data.fsNavDisplayTitle;
    this.fsNavDisplaySub = data.fsNavDisplaySub;
    this.fsNavDisplaySubMac = data.fsNavDisplaySubMac;
    this.fsNavDisplayTitleMac = data.fsNavDisplayTitleMac;
    this.fsNavQualityTitle = data.fsNavQualityTitle;
    this.fsNavQualitySub = data.fsNavQualitySub;
    this.fsNavGamepadTitle = data.fsNavGamepadTitle;
    this.fsNavGamepadSub = data.fsNavGamepadSub;
    this.fsNavSecurityTitle = data.fsNavSecurityTitle;
    this.fsNavSecuritySub = data.fsNavSecuritySub;
    this.fsStateOn = data.fsStateOn;
    this.fsStateOff = data.fsStateOff;
    this.fsPrivacyOnShort = data.fsPrivacyOnShort;
    this.fsSystemControlShort = data.fsSystemControlShort;
    this.fsAllDisplays = data.fsAllDisplays;
    this.fsCurrentBadge = data.fsCurrentBadge;
    this.fsInUse = data.fsInUse;
    this.fsSwitch = data.fsSwitch;
    this.fsRemove = data.fsRemove;
    this.fsBitrateLimit = data.fsBitrateLimit;
    this.fsChromaTitle = data.fsChromaTitle;
    this.fsChromaSave = data.fsChromaSave;
    this.fsChromaSharp = data.fsChromaSharp;
    this.fsRelayOnlyTitle = data.fsRelayOnlyTitle;
    this.fsRelayOnlySub = data.fsRelayOnlySub;
    this.fsShowStatsHudTitle = data.fsShowStatsHudTitle;
    this.fsAudioSubTitle = data.fsAudioSubTitle;
    this.fsAudioCodec = data.fsAudioCodec;
    this.fsAudioChannel = data.fsAudioChannel;
    this.fsAudioStd = data.fsAudioStd;
    this.fsAudioLosslessShort = data.fsAudioLosslessShort;
    this.fsShowGamepad = data.fsShowGamepad;
    this.fsShowGamepadSub = data.fsShowGamepadSub;
    this.fsEditGamepadLayout = data.fsEditGamepadLayout;
    this.fsEditGamepadLayoutHint = data.fsEditGamepadLayoutHint;
    this.fsGpOpacity = data.fsGpOpacity;
    this.fsGpButtonHaptic = data.fsGpButtonHaptic;
    this.fsGpGameRumble = data.fsGpGameRumble;
    this.fsGpHapticStyle = data.fsGpHapticStyle;
    this.fsGpStickEdge = data.fsGpStickEdge;
    this.fsGpStickEdgeSub = data.fsGpStickEdgeSub;
    this.fsGpDriverTitle = data.fsGpDriverTitle;
    this.fsGpDriverReadySub = data.fsGpDriverReadySub;
    this.fsGpDriverReadyBadge = data.fsGpDriverReadyBadge;
    this.fsGpDriverMissingSub = data.fsGpDriverMissingSub;
    this.fsGpDriverInstallingSub = data.fsGpDriverInstallingSub;
    this.fsGpDriverFailedSub = data.fsGpDriverFailedSub;
    this.fsGpDriverUnknownSub = data.fsGpDriverUnknownSub;
    this.fsGpDriverOldBadge = data.fsGpDriverOldBadge;
    this.fsPrivacyLockedBadge = data.fsPrivacyLockedBadge;
    this.fsPrivacyForcedLockSub = data.fsPrivacyForcedLockSub;
    this.fsLockOnDiscNormalSub = data.fsLockOnDiscNormalSub;
    this.fsLockOnDiscMacSub = data.fsLockOnDiscMacSub;
    this.fsSendCtrlAltDel = data.fsSendCtrlAltDel;
    this.fsSecurityScreenHint = data.fsSecurityScreenHint;
    this.fsSentCtrlAltDel = data.fsSentCtrlAltDel;
    this.fsForceQuitMac = data.fsForceQuitMac;
    this.fsSentForceQuitMac = data.fsSentForceQuitMac;
    this.fsDisconnectRemote = data.fsDisconnectRemote;

    this.vdModalTitle = data.vdModalTitle;
    this.vdModeAuto = data.vdModeAuto;
    this.vdModeCustom = data.vdModeCustom;
    this.vdCreateBtn = data.vdCreateBtn;
    this.vdNoDisplayTitle = data.vdNoDisplayTitle;
    this.vdNoDisplayMacHint = data.vdNoDisplayMacHint;
    this.vdNoDriverTitle = data.vdNoDriverTitle;
    this.vdInstallingDriver = data.vdInstallingDriver;
    this.vdInstallDriverBtn = data.vdInstallDriverBtn;
    this.vdDriverFailed = data.vdDriverFailed;
    this.toastBackAgain = data.toastBackAgain;
    this.toastRechecking = data.toastRechecking;
    this.incomingAskTitleFmt = data.incomingAskTitleFmt;
    this.incomingAskSubtitle = data.incomingAskSubtitle;
  }

  get hevcRetryConnection(): string {
    return this.isEn ? 'HEVC decoding is unavailable. Try reconnecting.' : 'HEVC 解码不可用，请重试连接';
  }

  get unlockCredSaved(): string {
    return this.isEn ? 'Unlock credential saved securely' : '已加密保存解锁凭据';
  }

  get unlockCredSaveFailed(): string {
    return this.isEn ? 'Failed to save unlock credential' : '保存解锁凭据失败';
  }

  get unlockCredCleared(): string {
    return this.isEn ? 'Unlock credential cleared' : '已清除解锁凭据';
  }

  get unlockCredMissing(): string {
    return this.isEn ? 'No unlock credential saved for this device' : '尚未为该设备保存解锁凭据';
  }

  unlockResultError(reasonCode: number): string {
    switch (reasonCode) {
      case 2:
        return this.isEn
          ? 'Host does not support remote auto-unlock (requires background service)'
          : '被控端不支持远程自动解锁（需安装后台服务）';
      case 3:
        return this.isEn ? 'Unlock rate-limited, try again shortly' : '解锁尝试过于频繁，请稍后重试';
      case 4:
        return this.isEn ? 'Lock screen did not respond in time' : '等待锁屏输入框超时';
      case 5:
        return this.isEn
          ? 'Unlock failed — check your PIN or password'
          : '自动解锁未成功，请核对 PIN 或密码';
      default:
        return this.isEn ? 'Unlock failed' : '远程解锁失败';
    }
  }

  // Privacy Mode
  get privacyModeLabel(): string {
    return this.isEn ? 'Privacy Mode' : '隐私方式';
  }
  get privacyModeSwitchHint(): string {
    return this.isEn ? 'Turn off to switch' : '关闭隐私屏后可切换';
  }
  get privacyModeOverlay(): string {
    return this.isEn ? 'Black Overlay' : '黑屏遮罩';
  }
  get privacyModePhysical(): string {
    return this.isEn ? 'Physical Off' : '物理熄屏';
  }
  get privacyModeOverlayDesc(): string {
    return this.isEn
      ? 'Covers screen in black & hides cursor; keeps display layout, best compatibility'
      : '叠加黑幕并隐藏光标，不改显示器布局，兼容性最好';
  }
  get privacyModePhysicalDesc(): string {
    return this.isEn
      ? 'Switches to virtual display & disconnects physical monitors; falls back to overlay if unavailable'
      : '切到虚拟屏并断开本地物理屏，不可用时自动回退遮罩';
  }

  // Touch & Feedback Matrix
  get secTouchFeedback(): string {
    return this.isEn ? 'Touch & Feedback' : '触控与反馈';
  }
  get fbColMode(): string {
    return this.isEn ? 'Mode' : '操作方式';
  }
  get fbColRipple(): string {
    return this.isEn ? 'Ripple' : '波纹';
  }
  get fbColHoldRing(): string {
    return this.isEn ? 'Hold Ring' : '长按圈';
  }
  get fbColHaptic(): string {
    return this.isEn ? 'Haptic' : '震动';
  }
  get fbRowTrackpad(): string {
    return this.isEn ? 'Trackpad' : '触控板';
  }
  get fbRowDirect(): string {
    return this.isEn ? 'Direct Touch' : '模拟直触';
  }
  get fbRowNative(): string {
    return this.isEn ? 'Native Touch' : '原生多点';
  }
  get fbRowKeysWheel(): string {
    return this.isEn ? 'Keys & Wheel' : '键盘与滚轮';
  }
  get fbRowUi(): string {
    return this.isEn ? 'UI Controls' : '界面按钮';
  }
  get fbToggleOn(): string {
    return this.isEn ? 'On' : '开';
  }
  get fbToggleOff(): string {
    return this.isEn ? 'Off' : '关';
  }
  get fbHapticOff(): string {
    return this.isEn ? 'Off' : '无';
  }
  get fbHapticLight(): string {
    return this.isEn ? 'Light' : '轻';
  }
  get fbHapticMedium(): string {
    return this.isEn ? 'Med' : '中';
  }
  get fbHapticStrong(): string {
    return this.isEn ? 'Strong' : '强';
  }
  get fbNativeNote(): string {
    return this.isEn
      ? 'Native multi-touch circles are drawn by Windows and are not controlled here.'
      : '原生多点触控的画面圆圈由 Windows 系统绘制，不受此处控制';
  }
  get fbHoldCueWarning(): string {
    return this.isEn
      ? 'Long-press right-click currently has no visual or haptic cue.'
      : '长按右键当前无视觉和震动提示';
  }
  get fbResetDefault(): string {
    return this.isEn ? 'Reset' : '恢复默认';
  }
  get fbNavSubtitle(): string {
    return this.isEn ? 'Ripple · hold ring · haptic strength' : '波纹 · 长按圈 · 震动强度';
  }
  get fbScrollWheelTitle(): string {
    return this.isEn ? 'Floating Scroll Wheel' : '悬浮滚轮';
  }
  get fbScrollWheelSubtitle(): string {
    return this.isEn ? 'Bottom-right one-handed scroll wheel' : '右下角单手滚动轮盘';
  }
  get fbPanWheelTitle(): string {
    return this.isEn ? 'Zoom Pan Wheel' : '缩放平移轮盘';
  }
  get fbPanWheelSubtitle(): string {
    return this.isEn ? 'Bottom-left pan joystick when zoomed in Trackpad mode' : '触控板放大时显示左下角平移摇杆';
  }
  get fbThreeFingerAutoImeTitle(): string {
    return this.isEn ? '3/4-Finger Tap System Keyboard' : '三指 / 四指轻点弹出系统键盘';
  }
  get fbThreeFingerAutoImeSubtitle(): string {
    return this.isEn
      ? 'Also open system keyboard in Direct & Trackpad modes (4-finger avoids system screenshot; off: toolbar only)'
      : '直触与触控板模式下同步弹出系统键盘，支持四指避开系统截屏（关闭仅展开工具栏）';
  }
  get fbTapTextAutoImeTitle(): string {
    return this.isEn ? 'Auto-Open Keyboard on Text Tap' : '点击输入框自动弹出系统键盘';
  }
  get fbTapTextAutoImeSubtitle(): string {
    return this.isEn
      ? 'Open the system keyboard automatically when tapping a remote text field (off by default)'
      : '点击远程文本输入区域时自动弹出系统键盘（默认关闭）';
  }

  // File transfer
  fileSendTo(count: number): string {
    return this.isEn ? `Send to a computer (${count})` : `发送 ${count} 项到电脑`;
  }
  get fileOffline(): string {
    return this.isEn ? 'No online computers found yet' : '暂未发现在线电脑';
  }
  get fileRefresh(): string {
    return this.isEn ? 'Refresh' : '刷新';
  }
  get fileSend(): string {
    return this.isEn ? 'Files' : '文件';
  }
  get textTile(): string {
    return this.isEn ? 'Text' : '文字';
  }
  get textSend(): string {
    return this.isEn ? 'Send' : '发送';
  }
  textSendTo(name: string): string {
    return this.isEn ? `Send text to ${name}` : `发文字给 ${name}`;
  }
  get textChooseTarget(): string {
    return this.isEn ? 'Send text to a computer' : '发送文字到电脑';
  }
  get textInvalid(): string {
    return this.isEn ? 'Enter valid text up to 64 KiB' : '请输入有效文字，最多 64 KiB';
  }
  get textOpenLink(): string {
    return this.isEn ? 'Open link' : '打开链接';
  }
  get textReceived(): string {
    return this.isEn ? 'Incoming text' : '收到文字';
  }
  textFrom(name: string): string {
    return this.isEn ? `Text from ${name}` : `${name} 发来文字`;
  }
  get textInputPlaceholder(): string {
    return this.isEn ? 'Enter text or link to send' : '输入要发送的文字或链接';
  }
  get textTapToPreview(): string {
    return this.isEn ? 'Tap to preview' : '点按查看全文';
  }
  get textPreviewTitle(): string {
    return this.isEn ? 'Received text' : '收到的文字';
  }
  get textActionFailed(): string {
    return this.isEn ? 'Action failed. Try again.' : '操作失败，请重试';
  }
  get textReceiptFailed(): string {
    return this.isEn ? 'Could not send receipt' : '未能确认收件';
  }
  get fileIncomingSection(): string {
    return this.isEn ? 'Transfers' : '收发记录';
  }
  get fileConfirmCountdown(): string {
    return this.isEn ? 'Expires in 30s' : '30 秒后自动取消';
  }
  get fileChooseDeviceHint(): string {
    return this.isEn ? 'Choose an online computer' : '选择一台在线电脑';
  }
  get fileRunning(): string {
    return this.isEn ? 'Transferring' : '传输中';
  }
  get fileComplete(): string {
    return this.isEn ? 'Completed' : '已完成';
  }
  fileOpenFailed(reason: string | null): string {
    return this.isEn ? `Cannot open: ${reason}` : `无法打开：${reason}`;
  }
  get fileNoViewer(): string {
    return this.isEn
      ? 'No app can open this item. Find it in Files.'
      : '没有应用可打开此项，请在系统文件管理器中查看';
  }
  get fileOpen(): string {
    return this.isEn ? 'Open' : '打开';
  }
  get fileNoItems(): string {
    return this.isEn ? 'Nothing to send' : '没有可发送的内容';
  }
  get fileUnreadable(): string {
    return this.isEn ? 'Cannot read selected files' : '无法读取所选文件';
  }
  fileSkipped(count: number): string {
    return this.isEn ? `Skipped: ${count} unreadable` : `跳过 ${count} 个无法读取的文件`;
  }
  get fileCacheError(): string {
    return this.isEn ? 'Cannot create a temporary folder' : '无法创建缓存目录';
  }
  get fileStartError(): string {
    return this.isEn ? 'Could not start the transfer' : '未能启动文件传输';
  }
  get fileFailed(): string {
    return this.isEn ? 'Transfer failed' : '传输失败';
  }
  fileTransferError(reason: string | null): string {
    if (reason === null || reason.trim().length === 0) {
      return this.fileFailed;
    }
    return this.isEn ? `${this.fileFailed}: ${reason}` : `${this.fileFailed}：${reason}`;
  }
  fileSaveError(reason: string | null): string {
    return this.isEn ? `Save failed: ${reason}` : `保存失败：${reason}`;
  }
  get fileSending(): string {
    return this.isEn ? 'Transferring' : '正在传输';
  }
  get fileNotification(): string {
    return this.isEn ? 'Transfer in progress' : '传输中';
  }
  get fileTargetOffline(): string {
    return this.isEn ? 'This computer is offline. Turn it on before sending.' : '目标电脑未在线，请开机后再发';
  }
  get fileTargetNotConnected(): string {
    return this.isEn ? 'Not connected to this computer yet. Try again.' : '当前未连上目标电脑，请稍后重试';
  }
  fileTargetUnavailable(status: string): string {
    return status === 'offline' ? this.fileTargetOffline : this.fileTargetNotConnected;
  }
  get pasteEmptyError(): string {
    return this.isEn
      ? 'Please paste a connection code or relay code first'
      : '请先粘贴连接码或自建中转码';
  }
  get pasteParseError(): string {
    return this.isEn ? 'Failed to parse code' : '解析失败';
  }
  localizeNativeMessage(raw: string): string {
    if (!this.isEn) {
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
    const relayHandshakePrefix: string = '连接码已识别，但中转握手失败：';
    if (raw.startsWith(relayHandshakePrefix)) {
      return `Connection code recognized, but relay handshake failed: ${raw.slice(relayHandshakePrefix.length)}`;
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
  get fileReceiveTitle(): string {
    return this.isEn ? 'Accept these files?' : '接收这些文件？';
  }
  get fileReceive(): string {
    return this.isEn ? 'Receive' : '接收';
  }
  get fileInstall(): string {
    return this.isEn ? 'Install' : '安装';
  }
  filePendingSummary(name: string, count: number, size: string): string {
    return this.isEn ? `${name} · ${count} to receive · ${size}` : `${name} · 待收 ${count} 项 · ${size}`;
  }
  fileReceived(name: string): string {
    return this.isEn ? `Received: ${name}` : `已接收：${name}`;
  }

  countDevices(n: number): string {
    return this.isEn ? `${n}` : `${n} ${this.unitDevices}`;
  }
  incomingAskTitle(name: string): string {
    return this.isEn ? `"${name}" wants to remember this device` : `「${name}」想记住这台手机`;
  }
  monitorTitle(index: number, primary: boolean, isVirtual: boolean, virtualOrdinal: number): string {
    if (isVirtual) {
      return virtualOrdinal > 0 ? `${this.monVirtual} ${virtualOrdinal}` : `${this.monVirtual} ${index + 1}`;
    }
    if (primary) {
      return `${this.monPrimary} ${index + 1}`;
    }
    return `${this.monScreen} ${index + 1}`;
  }
  monitorKind(kind: number): string {
    switch (kind) {
      case 1:
        return this.monKindPersistent;
      case 2:
        return this.monKindTemp;
      case 3:
        return this.monKindAuto;
      default:
        return '';
    }
  }

  get kbmStrings(): KbmStrings {
    return this.isEn ? EnKbmStrings : ZhKbmStrings;
  }
}

export type AppStrings = RcStrings;

export function kbmRedo(strings: KbmStrings): string {
  return strings.isEn ? 'Redo' : '重做';
}

export function kbmDiscardOtherLayout(strings: KbmStrings): string {
  return strings.isEn
    ? 'Discard unsaved changes to the other orientation? Rotate back to keep editing it.'
    : '放弃另一屏幕方向的布局改动？旋转回去可继续编辑。';
}

export function kbmShareError(strings: KbmStrings, code: KbmImportErrorCode | null): string {
  const isEn: boolean = strings.isEn;
  switch (code) {
    case KbmImportErrorCode.TOO_LARGE:
      return isEn
        ? `Share code exceeds ${Math.floor(KBM_MAX_SHARE_BYTES / 1024)} KiB`
        : `分享码超过 ${Math.floor(KBM_MAX_SHARE_BYTES / 1024)} KiB`;
    case KbmImportErrorCode.INVALID_JSON:
      return isEn ? 'Invalid or incomplete JSON' : '分享码不完整或 JSON 格式有误';
    case KbmImportErrorCode.UNSUPPORTED_VERSION:
      return isEn ? 'Unsupported share code version' : '不支持此版本的分享码';
    case KbmImportErrorCode.INVALID_SCHEMA:
      return isEn ? 'Invalid profile format' : '方案格式有误';
    case KbmImportErrorCode.TOO_MANY_CONTROLS:
      return isEn
        ? `Limit: ${KBM_MAX_CONTROLS} controls per layout`
        : `每个布局最多允许 ${KBM_MAX_CONTROLS} 个控件`;
    case KbmImportErrorCode.INVALID_KEY_BINDING:
      return isEn ? 'Invalid key binding' : '按键绑定无效';
    case KbmImportErrorCode.INVALID_NUMBER:
      return isEn ? 'Invalid numeric value' : '方案中包含无效数值';
    case null:
    default:
      return isEn ? 'Could not copy the share code. Try again.' : '无法复制分享码，请重试';
  }
}

export const ZhKbmStrings: KbmStrings = {
  isEn: false,
  title: '虚拟键鼠',
  subtitle: 'WASD · 镜头 · 轮盘 · 自定义方案',
  back: '返回',
  showToggleTitle: '显示虚拟键鼠',
  showToggleSub: '支持横竖屏独立布局，与虚拟手柄互斥',
  stateOn: '已开启',
  stateOff: '已关闭',
  currentProfile: '当前方案',
  manageProfiles: '管理方案',
  cameraModeLabel: '空白区视角模式',
  cameraFps: 'FPS 镜头',
  cameraMmoRmb: 'MMO 右键拖',
  cameraPassthrough: '透传触控',
  sensitivityLabel: '镜头灵敏度',
  opacityLabel: '按键不透明度',
  editLayoutTitle: '编辑按键布局',
  editLayoutHint: '拖动 · 改键 · 缩放 · 测试',
  profilesTitle: '方案管理',
  newProfile: '新建方案',
  customSection: '自定义方案',
  templatesSection: '内置模板',
  emptyCustomHint: '暂无自定义方案，点击右上角新建或直接编辑内置模板',
  rename: '重命名',
  duplicate: '复制',
  delete: '删除',
  undo: '撤销',
  deletedToast: '已删除',
  copyShareCode: '复制当前方案分享码',
  importShareCode: '导入方案分享码',
  importDialogTitle: '导入虚拟键鼠方案',
  importDialogPlaceholder: '粘贴 JSON 分享码',
  confirm: '确定',
  cancel: '取消',
  shareCopied: '已复制方案分享码',
  importSuccess: '已导入为新方案',
  importFailed: '导入失败',
  unlockCursor: '解锁指针',
  restoreKbm: '恢复键鼠',
  addControl: '添加控件',
  testMode: '测试',
  backToEdit: '返回编辑',
  done: '完成',
  typeKey: '按键 / 鼠标键',
  typeFireAim: '开火瞄准',
  typeLookOrb: '右键视角球',
  typeStick: 'WASD 摇杆',
  typeWheel: '6 格快捷轮盘',
  propBind: '改键',
  propSectors: '轮盘改键',
  propMode: '模式',
  propSize: '大小',
  propClone: '复制',
  propFixed: '固定',
  triggerTap: '点按',
  triggerHold: '按住',
  triggerToggle: '切换',
  stickFixed: '固定摇杆',
  stickFree: '自由摇杆',
  pickerTabCommon: '常用',
  pickerTabFull: '全键盘',
  pickerMouseSection: '鼠标操作',
  pickerGameKeysSection: '常用游戏键',
  pickerCombosSection: '常用组合键',
  pickerLabelPlaceholder: '自定义简称',
  pickerClear: '清空',
  pickerNoKey: '未绑定',
  templateFpsName: 'FPS 射击',
  templateMmoName: 'MMO / ARPG',
  customSuffix: '自定义',
  blankTapTitle: '空白区点击左键',
  blankTapSubtitle: '轻点发左键 · 长按持续按住左键',
  editorTestingBadge: '试玩中 · 返回编辑',
  editorSizeLabel: '大小',
  editorResetLabel: '重置',
  editorDiscardTitle: '放弃未保存的布局改动？',
  editorKeepEditing: '继续编辑',
  editorDiscardAction: '放弃修改',
  capsuleKbmDesc: '虚拟键鼠设置',
  gyroModeLabel: '陀螺仪辅助瞄准',
  gyroOff: '关闭',
  gyroAlways: '始终开启',
  gyroAimOrFire: '开镜 / 开火时',
  gyroSensitivityLabel: '陀螺仪灵敏度',
  gyroUnavailableHint: '当前设备无陀螺仪传感器',
  pickerModifiersHint: '组合修饰键',
  triggerTurbo: '连发',
  turboRateLabel: '频率',
  turboRateUnit: 'Hz',
  turboAntiCheatHint: '连发为模拟输入，请勿在强反作弊联机游戏中使用，以免触发封号风险',
  riskNoticeTitle: '虚拟键鼠使用风险提示',
  riskNoticeBody:
    '虚拟键鼠通过模拟键盘和鼠标输入工作，适合单机、PVE 与日常桌面操作。\n\n请勿在启用强反作弊系统（如 ACE、Vanguard、EAC、BattlEye 等）的联机竞技游戏中使用。模拟输入、组合键或连发功能可能触发反作弊检测，导致账号被封禁。',
  riskNoticeConfirm: '我知道了，继续使用',
  riskNoticeCancel: '取消',
  hapticOff: '关',
  hapticLight: '轻',
  hapticMedium: '中',
  hapticStrong: '强',
  editorHapticLabel: '震动',
};

export const EnKbmStrings: KbmStrings = {
  isEn: true,
  title: 'Virtual KBM',
  subtitle: 'WASD · Look · Wheel · Custom Profiles',
  back: 'Back',
  showToggleTitle: 'Show Virtual KBM',
  showToggleSub: 'Per-orientation layouts; mutually exclusive with Gamepad',
  stateOn: 'On',
  stateOff: 'Off',
  currentProfile: 'Active Profile',
  manageProfiles: 'Manage',
  cameraModeLabel: 'Blank-Area Camera',
  cameraFps: 'FPS Look',
  cameraMmoRmb: 'MMO RMB Drag',
  cameraPassthrough: 'Passthrough',
  sensitivityLabel: 'Look Sensitivity',
  opacityLabel: 'Control Opacity',
  editLayoutTitle: 'Edit Layout',
  editLayoutHint: 'Drag · Rebind · Scale · Test',
  profilesTitle: 'Manage Profiles',
  newProfile: 'New Profile',
  customSection: 'Custom Profiles',
  templatesSection: 'Built-in Templates',
  emptyCustomHint: 'No custom profiles yet. Create one or edit any template.',
  rename: 'Rename',
  duplicate: 'Duplicate',
  delete: 'Delete',
  undo: 'Undo',
  deletedToast: 'Deleted',
  copyShareCode: 'Copy Share Code',
  importShareCode: 'Import Share Code',
  importDialogTitle: 'Import Virtual KBM Profile',
  importDialogPlaceholder: 'Paste JSON share code',
  confirm: 'Confirm',
  cancel: 'Cancel',
  shareCopied: 'Share code copied',
  importSuccess: 'Imported as new profile',
  importFailed: 'Import failed',
  unlockCursor: 'Unlock Cursor',
  restoreKbm: 'Restore KBM',
  addControl: 'Add',
  testMode: 'Test',
  backToEdit: 'Back to Edit',
  done: 'Done',
  typeKey: 'Key / Mouse',
  typeFireAim: 'Fire + Aim',
  typeLookOrb: 'RMB Look Orb',
  typeStick: 'WASD Stick',
  typeWheel: '6-Sector Wheel',
  propBind: 'Bind',
  propSectors: 'Sectors',
  propMode: 'Mode',
  propSize: 'Size',
  propClone: 'Clone',
  propFixed: 'Fixed',
  triggerTap: 'Tap',
  triggerHold: 'Hold',
  triggerToggle: 'Toggle',
  stickFixed: 'Fixed Stick',
  stickFree: 'Free Stick',
  pickerTabCommon: 'Common',
  pickerTabFull: 'Full Keys',
  pickerMouseSection: 'Mouse Actions',
  pickerGameKeysSection: 'Common Game Keys',
  pickerCombosSection: 'Common Combos',
  pickerLabelPlaceholder: 'Custom Label',
  pickerClear: 'Clear',
  pickerNoKey: 'Unbound',
  templateFpsName: 'FPS Shooter',
  templateMmoName: 'MMO / ARPG',
  customSuffix: 'Custom',
  blankTapTitle: 'Blank-area left click',
  blankTapSubtitle: 'Tap left click · Hold for continuous left click',
  editorTestingBadge: 'Testing · Back to Edit',
  editorSizeLabel: 'Size',
  editorResetLabel: 'Reset',
  editorDiscardTitle: 'Discard unsaved layout changes?',
  editorKeepEditing: 'Keep editing',
  editorDiscardAction: 'Discard',
  capsuleKbmDesc: 'Virtual KBM settings',
  gyroModeLabel: 'Gyro Aiming',
  gyroOff: 'Off',
  gyroAlways: 'Always',
  gyroAimOrFire: 'Aim / Fire',
  gyroSensitivityLabel: 'Gyro Sensitivity',
  gyroUnavailableHint: 'Gyroscope not available on this device',
  pickerModifiersHint: 'Modifiers',
  triggerTurbo: 'Turbo',
  turboRateLabel: 'Rate',
  turboRateUnit: 'Hz',
  turboAntiCheatHint:
    'Turbo uses simulated input. Do not use in competitive games with strict anti-cheat to avoid bans.',
  riskNoticeTitle: 'Virtual KBM Anti-Cheat Notice',
  riskNoticeBody:
    'Virtual KBM works via simulated keyboard and mouse input and is intended for single-player, PVE, and desktop use.\n\nDo not use it in online competitive games with strict anti-cheat (such as ACE, Vanguard, EAC, or BattlEye). Simulated input, key combos, or Turbo may trigger anti-cheat and result in account bans.',
  riskNoticeConfirm: 'I Understand, Continue',
  riskNoticeCancel: 'Cancel',
  hapticOff: 'Off',
  hapticLight: 'Light',
  hapticMedium: 'Med',
  hapticStrong: 'Strong',
  editorHapticLabel: 'Haptic',
};

export const ZhRcStrings: RcStrings = new RcStrings({
  isEn: false,
  back: '返回',
  close: '关闭',
  cancel: '取消',
  confirm: '确定',
  retry: '重试',
  settings: '设置',
  rotateScreen: '切换横竖屏',
  savedTick: '✓ 已保存',

  secAppearance: '外观与语言',
  themeTitle: '外观主题',
  themeSystem: '跟随系统',
  themeLight: '浅色',
  themeDark: '深色',
  langTitle: '语言',
  langSystem: '跟随系统',
  langZh: '中文',
  langEn: 'English',
  secThisDevice: '本机',
  deviceNameLabel: '设备名称',
  deviceIdLabel: '设备 ID',
  copyBtn: '复制',
  copiedTick: '✓ 已复制',
  deviceNameFootnote: '电脑上看到的这台手机的名称，留空则使用手机型号；设备 ID 可用于批量部署免确认授权',
  secPrimaryRelay: '首选中转',
  relayAuto: '不设首选（自动）',
  relayPrimaryFootnote: '走中转时固定走首选；它不可用时自动换到别的中转，恢复后再换回',
  relayAutoFootnote: '每次连接自动选最快的自建中转，变慢时中途换',
  secNetwork: '网络',
  netCheckTitle: '网络检测',
  netCheckIdle: '检测当前网络、IPv6、NAT 与中转连通性',
  netCheckRunning: '正在检测，约 3~5 秒…',
  netCheckFailedPrefix: '检测失败：',
  netCheckStart: '开始检测',
  netCheckBusy: '检测中…',
  netCheckExpand: '展开 ▾',
  netCheckCollapse: '收起 ▴',
  netCheckRetest: '重测',
  netCheckCopyReport: '复制诊断报告',
  netCheckFootnote: '仅作只读检测，不会修改手机网络设置',
  secAbout: '关于',
  updIdle: '手动检查，不会主动打扰',
  updChecking: '正在检查更新…',
  updUpToDate: '已是最新版本',
  updFoundPrefix: '发现新版本 v',
  updDownloadingPrefix: '正在下载 v',
  updReadySuffix: ' 已下载',
  updFailedPrefix: '更新失败：',
  updCheckBtn: '检查更新',
  updCheckingBtn: '检查中…',
  updRecheckBtn: '再次检查',
  updNowBtn: '立即更新',
  updUpdatingBtn: '更新中…',
  updInstallBtn: '安装',

  addComputerDesc: '添加电脑（长按直接扫码）',
  pullToRefresh: '下拉刷新',
  releaseToRefresh: '松手刷新',
  scanningLan: '正在扫描局域网…',
  availableComputers: '发现设备',
  offlineComputers: '离线',
  scanningLanEmpty: '正在扫描局域网内的电脑…',
  unitDevices: '台',
  homeFootnote: '下拉刷新局域网电脑 · 远程连接点右上角 +（长按直接扫码）',
  initFailedPrefix: '初始化失败：',
  statusAsking: '请求互相记住',
  statusSentRemember: '已发送记住请求 · 等待电脑端同意',
  statusChecking: '检测连接中…',
  statusUnreachable: '无法连接',
  statusRefused: '对方拒绝连接',
  statusOffline: '离线',
  statusTryingDirect: '正在尝试直连',
  statusDirect: '直连',
  statusLanDirect: '局域网直连',
  statusRelay: '中转',
  statusLan: '局域网',
  btnRefuse: '拒绝',
  btnAgree: '同意',
  btnRemember: '记住',
  menuRename: '重命名',
  menuForget: '忘记此电脑',
  menuRemove: '从列表移除',
  menuRecheck: '重新检测连接',
  addSheetTitle: '添加电脑或中转',
  scanHeroTitle: '扫一扫连接',
  scanHeroSubtitle: '对准电脑屏幕二维码，或从相册选择图片',
  addSheetOr: '或粘贴文字连接码 / 中转码',
  pastePlaceholder: '粘贴 rc1… 连接码或 rcr1… 中转码',
  pasteFromClipboard: '从剪贴板粘贴',
  btnAdd: '添加',

  scannerTitle: '扫一扫',
  scannerTorch: '手电筒',
  scannerAlignHint: '对准电脑上的连接二维码（也支持中转码）',
  scannerInvalidCode: '这不是 Remote Control 连接码',
  scannerRecognized: '识别成功 · 正在添加…',
  scannerPhotoPicker: '相册选图',
  scannerSwitchPaste: '手动粘贴码',
  scannerPermTitle: '需要相机权限以扫描二维码',
  scannerPermSubtitle: '你也可以直接从相册选图，无需相机权限',
  scannerPermGrant: '授权相机',
  scannerNoQrInPhoto: '图片中未识别到有效的连接二维码',

  hubAllApps: '全部',
  hubEnterFullscreen: '进入全屏',
  hubTapFullscreen: '轻点进入全屏',
  hubMinimized: '已最小化',
  hubWaitingWindows: '等待同步运行中窗口（点上方画面直接进入桌面）',
  hubConnecting: '连接中…',
  hubWaitingConsent: '等待电脑允许…',
  hubLoadingFrame: '正在加载画面…',
  hubDisconnected: '连接已断开',
  hubReconnect: '重新连接',
  hubWaitingDirect: '等待直连恢复…',
  hubConnected: '已连接',
  hubConnFailed: '连接失败',
  monPrimary: '主屏',
  monScreen: '屏幕',
  monVirtual: '虚拟屏',
  monKindPersistent: '常驻',
  monKindTemp: '临时',
  monKindAuto: '自动',
  closeVirtualDisplay: '关闭虚拟屏',
  privacyScreen: '隐私屏',
  privacyActive: '隐私屏已开启',
  privacyStarting: '正在开启…',
  privacyStopping: '正在关闭…',
  privacyTimeout: '主机尚未确认，请重试',
  privacyOnDesc: '断开后将自动锁定对方电脑',
  privacyOffDesc: '开启后，对方屏幕不再显示桌面',
  privacyActiveBtn: '关闭',
  privacyTurnOnBtn: '开启',
  privacyNoPerm: '仅免确认设备（我的设备）可用',
  privacyAutoEnable: '连接此电脑时自动开启',
  lockOnDisconnect: '断开后自动锁屏',
  lockOnDisconnectForcedDesc: '隐私屏开启期间自动生效',
  createVirtualDisplay: '新建虚拟屏',

  fsTrackpad: '触控板',
  fsDirectTouch: '直触',
  fsKeyboard: '键盘',
  fsGamepad: '手柄',
  fsMenu: '更多',
  gamepadDriverMissing: '电脑未安装虚拟手柄驱动，手柄输入暂不可用',
  gamepadDriverInstalling: '正在电脑端安装虚拟手柄驱动…',
  gamepadDriverInstalled: '手柄驱动已安装',
  gamepadDriverFailed: '手柄驱动安装失败',
  btnInstallGamepadDriver: '安装手柄驱动',
  fsDisconnect: '断开连接',
  fsDisplay: '显示器',
  fsQuality: '画质',
  fsResolution: '分辨率',
  fsFps: '帧率',
  fsBitrate: '码率',
  fsAuto: '自动',
  fsNative: '原生',
  fsAudio: '声音',
  fsPhoneSpeaker: '手机播放',
  fsPcVolume: '电脑音量',
  fsLossless: '无损 PCM',
  fsStereo: '立体声',
  fsMono: '单声道',
  fsRelayOnly: '仅走中转',
  fsStatsHud: '状态浮窗',
  fsVpnDegradeHint: '检测到系统 VPN，可在代理 App「分应用代理」中排除 Remote Control',
  fsReturnHub: '返回导播台',
  fsCurrentDisplay: '当前显示器',
  fsManage: '管理',
  fsHostSpeaker: '对方扬声器',
  fsStreamToPhone: '传回手机',
  fsClipboardAuto: '自动同步剪贴板',
  fsClipboardSend: '发送本机剪贴板',
  fsClipboardUnavailable: '没有可发送的剪贴板内容',
  fsNavDisplayTitle: '显示器与虚拟屏',
  fsNavDisplaySub: '切屏 · 新建或移除虚拟屏',
  fsNavDisplaySubMac: '切换 Mac 的显示器',
  fsNavDisplayTitleMac: '显示器',
  fsNavQualityTitle: '画面与连接方式',
  fsNavQualitySub: '分辨率 · 帧率 · 码率 · 文字清晰',
  fsNavGamepadTitle: '虚拟手柄与键位',
  fsNavGamepadSub: 'Xbox 叠加层 · 自定义按键布局',
  fsNavSecurityTitle: '安全与隐私',
  fsNavSecuritySub: '隐私屏 · 自动锁屏 · 系统控制',
  fsStateOn: '已开启',
  fsStateOff: '已关闭',
  fsPrivacyOnShort: '隐私屏开',
  fsSystemControlShort: '系统控制',
  fsAllDisplays: '所有显示器',
  fsCurrentBadge: '当前',
  fsInUse: '使用中',
  fsSwitch: '切换',
  fsRemove: '移除',
  fsBitrateLimit: '码率上限',
  fsChromaTitle: '色彩与流量',
  fsChromaSave: '省流模式',
  fsChromaSharp: '文字清晰 (4:4:4)',
  fsRelayOnlyTitle: '只走中转节点',
  fsRelayOnlySub: '弱网或直连失败时开启（未设首选且中转失败时自动切回）',
  fsShowStatsHudTitle: '左上角显示帧率与延迟',
  fsAudioSubTitle: '音频编码与声道',
  fsAudioCodec: '编码格式',
  fsAudioChannel: '声道',
  fsAudioStd: '标准',
  fsAudioLosslessShort: '无损',
  fsShowGamepad: '显示虚拟手柄',
  fsShowGamepadSub: 'Xbox 360 映射（9 组可调键位 · 横竖屏独立）',
  fsEditGamepadLayout: '编辑按键布局',
  fsEditGamepadLayoutHint: '拖动 · 大小 · 显隐 · 重置',
  fsGpOpacity: '整体透明度',
  fsGpButtonHaptic: '按键触感强度',
  fsGpGameRumble: '游戏震动反馈',
  fsGpHapticStyle: '按键触感手感',
  fsGpStickEdge: '摇杆边缘轻触反馈',
  fsGpStickEdgeSub: '推至满偏时轻微震动提示',
  fsGpDriverTitle: 'ViGEm 虚拟手柄驱动',
  fsGpDriverReadySub: '主机已就绪，支持游戏直连',
  fsGpDriverReadyBadge: '已就绪',
  fsGpDriverMissingSub: '主机尚未安装驱动，点击一键安装',
  fsGpDriverInstallingSub: '正在电脑端安装虚拟手柄驱动…',
  fsGpDriverFailedSub: '驱动安装失败，请点击重试',
  fsGpDriverUnknownSub: '对方电脑版本较旧，请先更新电脑端',
  fsGpDriverOldBadge: '版本较旧',
  fsPrivacyLockedBadge: '已锁定',
  fsPrivacyForcedLockSub: '隐私屏开启时强制锁定，防止断开泄露',
  fsLockOnDiscNormalSub: '断开远程会话时自动锁定 Windows',
  fsLockOnDiscMacSub: '断开远程会话时自动锁定 Mac',
  fsSendCtrlAltDel: '发送 Ctrl + Alt + Del',
  fsSecurityScreenHint: '安全界面',
  fsSentCtrlAltDel: '已发送 Ctrl + Alt + Del',
  fsForceQuitMac: '强制退出应用',
  fsSentForceQuitMac: '已发送 ⌥⌘Esc（强制退出应用）',
  fsDisconnectRemote: '断开远程连接',

  vdModalTitle: '新建虚拟屏',
  vdModeAuto: '自动适配手机',
  vdModeCustom: '自定义',
  vdCreateBtn: '创建',
  vdNoDisplayTitle: '对方没有可用显示器',
  vdNoDisplayMacHint: 'Mac 没有可用的屏幕：请唤醒 Mac 或连接显示器，画面会自动恢复',
  vdNoDriverTitle: '对方没有显示器，且未安装虚拟屏驱动',
  vdInstallingDriver: '正在远程安装虚拟屏驱动…',
  vdInstallDriverBtn: '远程安装',
  vdDriverFailed: '虚拟屏驱动安装失败',
  toastBackAgain: '再滑一次断开并返回电脑列表',
  toastRechecking: '正在重新检测连接…',
  incomingAskTitleFmt: '「%s」想记住这台手机',
  incomingAskSubtitle: '同意后双方会保存设备信息，以后可从本设备发起连接（是否免确认由电脑端设置决定）',
});

export const EnRcStrings: RcStrings = new RcStrings({
  isEn: true,
  back: 'Back',
  close: 'Close',
  cancel: 'Cancel',
  confirm: 'Confirm',
  retry: 'Retry',
  settings: 'Settings',
  rotateScreen: 'Rotate',
  savedTick: '✓ Saved',

  secAppearance: 'Appearance & Language',
  themeTitle: 'Theme',
  themeSystem: 'Auto',
  themeLight: 'Light',
  themeDark: 'Dark',
  langTitle: 'Language',
  langSystem: 'Auto',
  langZh: '中文',
  langEn: 'English',
  secThisDevice: 'This Device',
  deviceNameLabel: 'Device Name',
  deviceIdLabel: 'Device ID',
  copyBtn: 'Copy',
  copiedTick: '✓ Copied',
  deviceNameFootnote: 'Name shown on computers (blank uses phone model); Device ID can be used with `set allow`',
  secPrimaryRelay: 'Primary Relay',
  relayAuto: 'Auto (Fastest)',
  relayPrimaryFootnote: 'Uses this relay first; fails over if unreachable and switches back once recovered',
  relayAutoFootnote: 'Automatically picks the best self-hosted relay and switches if it slows down',
  secNetwork: 'Network',
  netCheckTitle: 'Network Diagnostics',
  netCheckIdle: 'Check network, IPv6, NAT, and relay reachability',
  netCheckRunning: 'Running diagnostics (~3–5s)…',
  netCheckFailedPrefix: 'Failed: ',
  netCheckStart: 'Run Check',
  netCheckBusy: 'Checking…',
  netCheckExpand: 'Show ▾',
  netCheckCollapse: 'Hide ▴',
  netCheckRetest: 'Retest',
  netCheckCopyReport: 'Copy Report',
  netCheckFootnote: 'Read-only diagnostics; never changes device network settings',
  secAbout: 'About',
  updIdle: 'Manual check only',
  updChecking: 'Checking for updates…',
  updUpToDate: 'Up to date',
  updFoundPrefix: 'Update available v',
  updDownloadingPrefix: 'Downloading v',
  updReadySuffix: ' ready',
  updFailedPrefix: 'Update failed: ',
  updCheckBtn: 'Check Update',
  updCheckingBtn: 'Checking…',
  updRecheckBtn: 'Check Again',
  updNowBtn: 'Update Now',
  updUpdatingBtn: 'Updating…',
  updInstallBtn: 'Install',

  addComputerDesc: 'Add computer (long-press to scan QR)',
  pullToRefresh: 'Pull to refresh',
  releaseToRefresh: 'Release to refresh',
  scanningLan: 'Scanning local network…',
  availableComputers: 'Discovered Devices',
  offlineComputers: 'Offline',
  scanningLanEmpty: 'Scanning for computers on LAN…',
  unitDevices: '',
  homeFootnote: 'Pull to refresh LAN · Tap + to connect remotely (long-press to scan)',
  initFailedPrefix: 'Init failed: ',
  statusAsking: 'Wants to remember each other',
  statusSentRemember: 'Request sent · waiting for approval',
  statusChecking: 'Checking connection…',
  statusUnreachable: 'Unreachable',
  statusRefused: 'Connection refused',
  statusOffline: 'Offline',
  statusTryingDirect: 'Trying direct…',
  statusDirect: 'Direct',
  statusLanDirect: 'LAN Direct',
  statusRelay: 'Relay',
  statusLan: 'LAN',
  btnRefuse: 'Decline',
  btnAgree: 'Accept',
  btnRemember: 'Trust',
  menuRename: 'Rename',
  menuForget: 'Forget Computer',
  menuRemove: 'Remove',
  menuRecheck: 'Retry Connection',
  addSheetTitle: 'Add Computer or Relay',
  scanHeroTitle: 'Scan QR Code',
  scanHeroSubtitle: 'Point at a desktop QR code or pick an image from Photos',
  addSheetOr: 'Or paste a connection / relay code',
  pastePlaceholder: 'Paste rc1… or rcr1… code',
  pasteFromClipboard: 'Paste',
  btnAdd: 'Add',

  scannerTitle: 'Scan QR',
  scannerTorch: 'Flashlight',
  scannerAlignHint: 'Align desktop connection or relay QR code in frame',
  scannerInvalidCode: 'Not a Remote Control QR code',
  scannerRecognized: 'Recognized · adding…',
  scannerPhotoPicker: 'Photos',
  scannerSwitchPaste: 'Paste Code',
  scannerPermTitle: 'Camera permission required',
  scannerPermSubtitle: 'Or pick an image directly from Photos without camera access',
  scannerPermGrant: 'Allow Camera',
  scannerNoQrInPhoto: 'No valid Remote Control QR code found in image',

  hubAllApps: 'All',
  hubEnterFullscreen: 'Fullscreen',
  hubTapFullscreen: 'Tap for Fullscreen',
  hubMinimized: 'Minimized',
  hubWaitingWindows: 'Waiting for windows (tap preview above for desktop)',
  hubConnecting: 'Connecting…',
  hubWaitingConsent: 'Waiting for desktop approval…',
  hubLoadingFrame: 'Loading video…',
  hubDisconnected: 'Disconnected',
  hubReconnect: 'Reconnect',
  hubWaitingDirect: 'Reconnecting direct…',
  hubConnected: 'Connected',
  hubConnFailed: 'Connection failed',
  monPrimary: 'Main',
  monScreen: 'Display',
  monVirtual: 'Virtual',
  monKindPersistent: 'Pinned',
  monKindTemp: 'Temp',
  monKindAuto: 'Auto',
  closeVirtualDisplay: 'Close virtual display',
  privacyScreen: 'Privacy Screen',
  privacyActive: 'Privacy screen on',
  privacyStarting: 'Turning on…',
  privacyStopping: 'Turning off…',
  privacyTimeout: 'No confirmation from host. Try again.',
  privacyOnDesc: 'Locks the remote PC on disconnect',
  privacyOffDesc: 'Hides the desktop on the remote screen',
  privacyActiveBtn: 'Turn off',
  privacyTurnOnBtn: 'Turn On',
  privacyNoPerm: 'Available only for auto-accept devices',
  privacyAutoEnable: 'Auto-enable on connect',
  lockOnDisconnect: 'Lock PC on disconnect',
  lockOnDisconnectForcedDesc: 'Always on while privacy screen is active',
  createVirtualDisplay: 'New virtual display',

  fsTrackpad: 'Trackpad',
  fsDirectTouch: 'Touch',
  fsKeyboard: 'Keyboard',
  fsGamepad: 'Gamepad',
  fsMenu: 'More',
  gamepadDriverMissing: 'Virtual gamepad driver not installed on PC',
  gamepadDriverInstalling: 'Installing gamepad driver on PC…',
  gamepadDriverInstalled: 'Gamepad driver installed',
  gamepadDriverFailed: 'Gamepad driver install failed',
  btnInstallGamepadDriver: 'Install Driver',
  fsDisconnect: 'Disconnect',
  fsDisplay: 'Display',
  fsQuality: 'Quality',
  fsResolution: 'Resolution',
  fsFps: 'Frame Rate',
  fsBitrate: 'Bitrate',
  fsAuto: 'Auto',
  fsNative: 'Native',
  fsAudio: 'Audio',
  fsPhoneSpeaker: 'Device Audio',
  fsPcVolume: 'Host Volume',
  fsLossless: 'Lossless PCM',
  fsStereo: 'Stereo',
  fsMono: 'Mono',
  fsRelayOnly: 'Relay Only',
  fsStatsHud: 'Stats Overlay',
  fsVpnDegradeHint: "System VPN active — exclude Remote Control in your proxy app's split-tunneling",
  fsReturnHub: 'Stage',
  fsCurrentDisplay: 'Current Display',
  fsManage: 'Manage',
  fsHostSpeaker: 'Host Speaker',
  fsStreamToPhone: 'Stream to Phone',
  fsClipboardAuto: 'Sync Clipboard Automatically',
  fsClipboardSend: 'Send Local Clipboard',
  fsClipboardUnavailable: 'No supported clipboard content to send',
  fsNavDisplayTitle: 'Displays & Virtual',
  fsNavDisplaySub: 'Switch · Create or remove virtual',
  fsNavDisplaySubMac: "Switch the Mac's displays",
  fsNavDisplayTitleMac: 'Displays',
  fsNavQualityTitle: 'Picture & Connection',
  fsNavQualitySub: 'Resolution · FPS · Bitrate · Sharp text',
  fsNavGamepadTitle: 'Virtual Gamepad',
  fsNavGamepadSub: 'Xbox overlay · Custom layout',
  fsNavSecurityTitle: 'Security & Privacy',
  fsNavSecuritySub: 'Privacy screen · Auto-lock · Controls',
  fsStateOn: 'On',
  fsStateOff: 'Off',
  fsPrivacyOnShort: 'Privacy On',
  fsSystemControlShort: 'Controls',
  fsAllDisplays: 'All Displays',
  fsCurrentBadge: 'Active',
  fsInUse: 'Active',
  fsSwitch: 'Switch',
  fsRemove: 'Remove',
  fsBitrateLimit: 'Max Bitrate',
  fsChromaTitle: 'Color & Data',
  fsChromaSave: 'Data Saver',
  fsChromaSharp: 'Sharp Text (4:4:4)',
  fsRelayOnlyTitle: 'Relay Only',
  fsRelayOnlySub: 'Prefer private relays (falls back to Auto unless a primary relay is set)',
  fsShowStatsHudTitle: 'Show FPS & latency in top-left',
  fsAudioSubTitle: 'Audio Codec & Channels',
  fsAudioCodec: 'Codec',
  fsAudioChannel: 'Channels',
  fsAudioStd: 'Standard',
  fsAudioLosslessShort: 'Lossless',
  fsShowGamepad: 'Show Virtual Gamepad',
  fsShowGamepadSub: 'Xbox 360 layout (9 groups · per orientation)',
  fsEditGamepadLayout: 'Edit Button Layout',
  fsEditGamepadLayoutHint: 'Drag · Size · Visibility · Reset',
  fsGpOpacity: 'Overall Transparency',
  fsGpButtonHaptic: 'Button Haptics',
  fsGpGameRumble: 'Game Rumble',
  fsGpHapticStyle: 'Haptic Feel',
  fsGpStickEdge: 'Stick Edge Tick',
  fsGpStickEdgeSub: 'Subtle tick when reaching stick edge',
  fsGpDriverTitle: 'ViGEm Gamepad Driver',
  fsGpDriverReadySub: 'Host ready for direct game input',
  fsGpDriverReadyBadge: 'Ready',
  fsGpDriverMissingSub: 'Not installed on host; tap to install',
  fsGpDriverInstallingSub: 'Installing driver on remote PC…',
  fsGpDriverFailedSub: 'Installation failed, tap to retry',
  fsGpDriverUnknownSub: 'Remote PC is on an older version',
  fsGpDriverOldBadge: 'Outdated',
  fsPrivacyLockedBadge: 'Locked',
  fsPrivacyForcedLockSub: 'Forced on while privacy screen is active',
  fsLockOnDiscNormalSub: 'Automatically lock Windows on disconnect',
  fsLockOnDiscMacSub: 'Automatically lock the Mac on disconnect',
  fsSendCtrlAltDel: 'Send Ctrl + Alt + Del',
  fsSecurityScreenHint: 'Security',
  fsSentCtrlAltDel: 'Sent Ctrl + Alt + Del',
  fsForceQuitMac: 'Force Quit Apps',
  fsSentForceQuitMac: 'Sent ⌥⌘Esc (Force Quit)',
  fsDisconnectRemote: 'Disconnect Session',

  vdModalTitle: 'New Virtual Display',
  vdModeAuto: 'Match Phone',
  vdModeCustom: 'Custom',
  vdCreateBtn: 'Create',
  vdNoDisplayTitle: 'No display available on host',
  vdNoDisplayMacHint: 'Wake the Mac or connect a display; the picture comes back on its own',
  vdNoDriverTitle: 'No display and virtual driver not installed',
  vdInstallingDriver: 'Installing virtual display driver…',
  vdInstallDriverBtn: 'Install Driver',
  vdDriverFailed: 'Driver installation failed',
  toastBackAgain: 'Swipe again to disconnect',
  toastRechecking: 'Rechecking connection…',
  incomingAskTitleFmt: '"%s" wants to remember this device',
  incomingAskSubtitle:
    'Once accepted, both devices remember each other so you can connect from here (auto-accept is controlled on the computer).',
});

export function resolveAppLanguage(pref: AppLanguage, systemIsChinese: boolean): 'zh' | 'en' {
  switch (pref) {
    case AppLanguage.Zh:
      return 'zh';
    case AppLanguage.En:
      return 'en';
    case AppLanguage.System:
    default:
      return systemIsChinese ? 'zh' : 'en';
  }
}

export function stringsFor(lang: 'zh' | 'en'): RcStrings {
  return lang === 'en' ? EnRcStrings : ZhRcStrings;
}

export function resolveRcStrings(lang: AppLanguage, systemIsChinese: boolean = true): RcStrings {
  return stringsFor(resolveAppLanguage(lang, systemIsChinese));
}
