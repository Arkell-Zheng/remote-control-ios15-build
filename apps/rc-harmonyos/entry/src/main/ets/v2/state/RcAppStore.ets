import { common } from '@kit.AbilityKit';
import { preferences } from '@kit.ArkData';
import { util } from '@kit.ArkTS';
import { deviceInfo, pasteboard } from '@kit.BasicServicesKit';
import { fileIo } from '@kit.CoreFileKit';
import { image } from '@kit.ImageKit';
import { hilog } from '@kit.PerformanceAnalysisKit';
import {
  applyThemeMode,
  getActiveAbilityContext,
  setPreferredOrientation,
  setSystemBarVisible,
} from '../../entryability/EntryAbility';
import { RcNative } from '../nativebridge/RcNative';
import type { MediaStats } from 'libentry.so';
import {
  AppLanguage,
  AppLayer,
  AudioState,
  DeviceItem,
  EasyTierRoom,
  EasyTierState,
  FeedbackPrefs,
  FullscreenOrientation,
  GDRIVER_UNKNOWN,
  GamepadState,
  HINT_NO_DISPLAY,
  MonitorInfo,
  NETWORK_CHECK_IDLE,
  NETWORK_CHECK_RUNNING,
  normalizePhoneDisplaySpec,
  PhoneDisplaySpec,
  QualityPrefs,
  RcUiState,
  RunningWindowItem,
  SessionPhase,
  StreamMeta,
  ThemeMode,
  TouchMode,
  VdisplayPref,
  VDRIVER_INSTALLED,
  VDRIVER_NOT_INSTALLED,
} from '../model/Models';
import type {
  CursorGlyph,
  NetworkCheckPhase,
  NetworkCheckReport,
  OwnRelay,
  PasteFeedback,
  UnlockVaultMeta,
} from '../model/Models';
import {
  KBM_DEFAULT_PROFILE_ID,
  KbmBlankTapMode,
  KbmCameraMode,
  KbmControl,
  KbmGyroMode,
  KbmPillPositions,
  KbmProfile,
} from '../input/VirtualKbmModels';
import type { KbmImportResult, KbmPillPos } from '../input/VirtualKbmModels';
import { VirtualKbmCodec, VirtualKbmStore } from '../input/VirtualKbmStore';
import type { KeyValueStore, PreferenceValue } from '../input/VirtualKbmStore';
import { GamepadController } from '../input/GamepadController';
import { DockIconNormalizer } from '../ui/DockIconNormalizer';
import type { DockIconAsset } from '../ui/DockIconNormalizer';
import type {
  FileOfferItem,
  ReceivedFileItem,
  ReceivedTextItem,
  SharedTransferItems,
} from '../ui/FileActions';
import { stringsFor } from '../ui/AppStrings';
import { appPrefsStore } from './AppPrefs';
import { restoreRoomCode } from './EasyTierPrefs';
import { openRoomCode, sealRoomCode } from './EasyTierVault';
import type { AppPrefsSnapshot } from './PrefsModel';
import { ClipboardPayload } from './ClipboardSyncLogic';
import { ClipboardSyncManager } from './ClipboardSyncManager';
import { filePicker } from './FilePicker';
import type { PickedFile } from './FilePicker';
import {
  clearTransferCache,
  isWebLink,
  transferFileName,
  validTransferText,
} from './FileTransfers';
import type { TransferCacheFs } from './FileTransfers';
import { hostCursorStore } from './HostCursorStore';
import { liveStatsStore } from './LiveStatsStore';
import {
  parseAppIconMeta,
  parseClipboardMeta,
  parseCursorShapeMeta,
  parseNativeEvent,
  parseNetworkCheckReport,
  parseWindowThumbMeta,
  reduceMonitors,
  reduceSessionState,
  reduceWindows,
  withDecodedFrame,
} from './NativeEventMap';
import type {
  ParsedCursorShapeMeta,
  ParsedNativeEvent,
  ParsedTransferJob,
} from './NativeEventMap';
import { NetworkWatcher } from './NetworkWatcher';
import { SessionService } from './SessionService';
import { UnlockVault } from './UnlockVault';
import { windowEnv } from './WindowEnvStore';

const LOG_DOMAIN: number = 0x0000;
const LOG_TAG: string = 'RcAppStore';
const KBM_PREFS_NAME: string = 'rc_virtual_kbm';
const DECODE_COALESCE_MS: number = 24;
const TOAST_AUTO_CLEAR_MS: number = 2600;
const WATCH_WINDOWS_OFF: number = 0;
const WATCH_WINDOWS_HUB: number = 2;
const MAX_DEVICE_NAME_LEN: number = 32;
const EASYTIER_CODE_PREFIX: string = 'rcet1:';
const EASYTIER_CODE_MAX_LEN: number = 512;
const EASYTIER_PORT_RE: RegExp = /^\d+$/;

export interface EasyTierPublicPeer {
  readonly labelZh: string;
  readonly labelEn: string;
  readonly url: string;
}

export const EASYTIER_PUBLIC_PEERS: ReadonlyArray<EasyTierPublicPeer> = [
  { labelZh: '浙江电信', labelEn: 'ZJ Telecom', url: 'tcp://ros.scpsl.com.cn:11010' },
  { labelZh: '张家口', labelEn: 'Zhangjiakou', url: 'tcp://boi.de5.net:11010' },
  { labelZh: '厦门唯爱', labelEn: 'Xiamen', url: 'tcp://easytier.weiai.org.cn:11010' },
  { labelZh: '海波', labelEn: 'Haibo', url: 'tcp://225284.xyz:11010' },
];

interface EasyTierWirePayload {
  n: string;
  s: string;
  p: string[];
}

const etBase64Helper: util.Base64Helper = new util.Base64Helper();
const etTextEncoder: util.TextEncoder = new util.TextEncoder();
const etTextDecoder: util.TextDecoder = util.TextDecoder.create('utf-8', { ignoreBOM: true });

function normalizeEasyTierPeers(peers: ReadonlyArray<string>): string[] {
  const seen: Set<string> = new Set<string>();
  const out: string[] = [];
  for (let i = 0; i < peers.length; i++) {
    const trimmed: string = peers[i].trim();
    if (trimmed.length > 0 && !seen.has(trimmed)) {
      seen.add(trimmed);
      out.push(trimmed);
    }
  }
  return out;
}

function newTransferIdHex(): string {
  return util.generateRandomUUID(false).replace(/-/g, '').toLowerCase();
}

function isValidEasyTierPeer(peer: string): boolean {
  if (/\s/.test(peer)) {
    return false;
  }
  const sepIdx: number = peer.indexOf('://');
  if (sepIdx <= 0) {
    return false;
  }
  const scheme: string = peer.slice(0, sepIdx);
  let allowPath: boolean = false;
  if (scheme === 'tcp' || scheme === 'udp' || scheme === 'wg' || scheme === 'quic') {
    allowPath = false;
  } else if (scheme === 'ws' || scheme === 'wss') {
    allowPath = true;
  } else {
    return false;
  }
  const rest: string = peer.slice(sepIdx + 3);
  if (rest.length === 0 || /[?#@]/.test(rest)) {
    return false;
  }
  const slashIdx: number = rest.indexOf('/');
  let authority: string;
  if (slashIdx >= 0) {
    if (!allowPath) {
      return false;
    }
    authority = rest.slice(0, slashIdx);
  } else {
    authority = rest;
  }
  const colonIdx: number = authority.lastIndexOf(':');
  if (colonIdx <= 0 || colonIdx === authority.length - 1) {
    return false;
  }
  const host: string = authority.slice(0, colonIdx);
  const portStr: string = authority.slice(colonIdx + 1);
  if (!EASYTIER_PORT_RE.test(portStr)) {
    return false;
  }
  const port: number = Number(portStr);
  if (port < 1 || port > 65535) {
    return false;
  }
  if (host.startsWith('[')) {
    if (!host.endsWith(']')) {
      return false;
    }
    const inner: string = host.slice(1, host.length - 1);
    return inner.length > 0 && inner.indexOf(':') >= 0 && /^[0-9a-fA-F:.]+$/.test(inner);
  }
  return !/[:\[\]]/.test(host);
}

function areValidEasyTierPeers(peers: ReadonlyArray<string>): boolean {
  if (peers.length === 0) {
    return false;
  }
  for (let i = 0; i < peers.length; i++) {
    if (!isValidEasyTierPeer(peers[i])) {
      return false;
    }
  }
  return true;
}

export function encodeEasyTierRoom(room: EasyTierRoom): string {
  const payload: EasyTierWirePayload = {
    n: room.name.trim(),
    s: room.password,
    p: normalizeEasyTierPeers(room.peers),
  };
  const json: string = JSON.stringify(payload);
  const bytes: Uint8Array = etTextEncoder.encodeInto(json);
  const stdB64: string = etBase64Helper.encodeToStringSync(bytes);
  const urlB64: string = stdB64.replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/g, '');
  return `${EASYTIER_CODE_PREFIX}${urlB64}`;
}

export function parseEasyTierCode(code: string): EasyTierRoom | null {
  const trimmed: string = code.trim();
  if (trimmed.length > EASYTIER_CODE_MAX_LEN || !trimmed.startsWith(EASYTIER_CODE_PREFIX)) {
    return null;
  }
  const b64url: string = trimmed.slice(EASYTIER_CODE_PREFIX.length);
  if (b64url.length === 0) {
    return null;
  }
  try {
    let stdB64: string = b64url.replace(/-/g, '+').replace(/_/g, '/');
    const rem: number = stdB64.length % 4;
    if (rem === 2) {
      stdB64 += '==';
    } else if (rem === 3) {
      stdB64 += '=';
    } else if (rem === 1) {
      return null;
    }
    const bytes: Uint8Array = etBase64Helper.decodeSync(stdB64);
    const jsonStr: string = etTextDecoder.decodeToString(bytes);
    const parsed: Record<string, Object> = JSON.parse(jsonStr) as Record<string, Object>;
    const rawName: Object | undefined = parsed['n'];
    const rawSecret: Object | undefined = parsed['s'];
    const rawPeers: Object | undefined = parsed['p'];
    if (typeof rawName !== 'string' || typeof rawSecret !== 'string' || !Array.isArray(rawPeers)) {
      return null;
    }
    const name: string = (rawName as string).trim();
    const secret: string = rawSecret as string;
    if (name.length === 0 || secret.length === 0) {
      return null;
    }
    const peerList: string[] = [];
    const arr: Object[] = rawPeers as Object[];
    for (let i = 0; i < arr.length; i++) {
      if (typeof arr[i] !== 'string') {
        return null;
      }
      peerList.push(arr[i] as string);
    }
    const cleanPeers: string[] = normalizeEasyTierPeers(peerList);
    if (!areValidEasyTierPeers(cleanPeers)) {
      return null;
    }
    return new EasyTierRoom(name, secret, cleanPeers);
  } catch {
    return null;
  }
}

interface PendingCursorDecode {
  readonly id: number;
  readonly glyph: CursorGlyph;
  readonly data: ArrayBuffer;
  readonly cursorGen: number;
}

class ArkDataKeyValueAdapter implements KeyValueStore {
  private readonly store: preferences.Preferences;

  constructor(store: preferences.Preferences) {
    this.store = store;
  }

  get(key: string): PreferenceValue | undefined {
    try {
      if (!this.store.hasSync(key)) {
        return undefined;
      }
      const val: preferences.ValueType = this.store.getSync(key, '');
      if (typeof val === 'string' || typeof val === 'number' || typeof val === 'boolean') {
        return val;
      }
      return undefined;
    } catch {
      return undefined;
    }
  }

  put(values: ReadonlyMap<string, PreferenceValue>): void {
    try {
      values.forEach((value: PreferenceValue, key: string): void => {
        this.store.putSync(key, value);
      });
      this.store.flush().catch(() => {});
    } catch {
      hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Failed to persist virtual KBM prefs.');
    }
  }
}

class OhosTransferCacheFs implements TransferCacheFs {
  join(base: string, name: string): string {
    return `${base}/${name}`;
  }

  normalize(path: string): string {
    return path.replace(/\/+/g, '/').replace(/\/$/, '');
  }

  isDirectory(path: string): boolean {
    try {
      if (!fileIo.accessSync(path)) {
        return false;
      }
      return fileIo.statSync(path).isDirectory();
    } catch {
      return false;
    }
  }

  listNames(dir: string): string[] {
    try {
      return fileIo.listFileSync(dir);
    } catch {
      return [];
    }
  }

  deleteRecursive(path: string): boolean {
    try {
      const stat: fileIo.Stat = fileIo.statSync(path);
      if (stat.isDirectory()) {
        fileIo.rmdirSync(path);
      } else {
        fileIo.unlinkSync(path);
      }
      return true;
    } catch {
      return false;
    }
  }
}

function releasePixelMapQuietly(pm: image.PixelMap | null | undefined): void {
  if (pm === null || pm === undefined) {
    return;
  }
  try {
    pm.release().catch(() => {});
  } catch {
    // Ignore already-freed PixelMap.
  }
}

function defaultModelName(): string {
  try {
    const name: string = deviceInfo.marketName || deviceInfo.productModel || 'HarmonyOS';
    return name.trim().length > 0 ? name.trim() : 'HarmonyOS';
  } catch {
    return 'HarmonyOS';
  }
}

/**
 * Primary ArkUI State Management V2 application store for Remote Control v2.
 * Sole owner of RcNative event/binary registration, surface ownership, session lifecycle,
 * coalesced PixelMap decoding, clipboard sync, gamepad/KBM state, and file transfers.
 *
 * All low-frequency RcUiState fields are exposed directly as top-level `@Trace` properties
 * so ArkUI V2 components subscribe with fine-grained property tracking.
 */
@ObservedV2
export class RcAppStore {
  // ---- Devices & identity ----
  @Trace devices: DeviceItem[] = [];
  @Trace localDeviceId: string = '';
  @Trace ownRelayCount: number = 0;
  @Trace ownRelays: OwnRelay[] = [];
  @Trace easyTier: EasyTierState = new EasyTierState();
  @Trace customName: string = '';
  @Trace modelName: string = defaultModelName();
  @Trace initError: string | null = null;
  @Trace proxyVpnActive: boolean = false;

  // ---- Navigation & session ----
  @Trace layer: AppLayer = AppLayer.Devices;
  @Trace activeDevice: DeviceItem | null = null;
  @Trace sessionPhase: SessionPhase = SessionPhase.Idle;
  @Trace sessionMessage: string = '';
  @Trace streamMeta: StreamMeta = new StreamMeta();
  @Trace hasFirstFrame: boolean = false;
  @Trace hintCode: number = 0;
  @Trace hintMessage: string = '';
  @Trace toastMessage: string | null = null;

  // ---- Quality, audio & display ----
  @Trace quality: QualityPrefs = new QualityPrefs();
  @Trace audio: AudioState = new AudioState();
  @Trace monitors: MonitorInfo[] = [];
  @Trace currentMonitorIndex: number = 0;
  @Trace windows: RunningWindowItem[] = [];
  @Trace activeWindow: RunningWindowItem | null = null;
  @Trace vdriverStatus: number = VDRIVER_NOT_INSTALLED;
  @Trace vdriverError: string = '';
  @Trace vdisplayError: string | null = null;
  @Trace vdisplayPref: VdisplayPref = new VdisplayPref();
  @Trace sessionMonitorDpi: Map<string, number> = new Map<string, number>();
  @Trace phoneSpec: PhoneDisplaySpec = new PhoneDisplaySpec();
  @Trace createDisplayOpen: boolean = false;
  @Trace createDisplayForNoDisplay: boolean = false;
  @Trace noDisplayDismissed: boolean = false;

  // ---- Input, gamepad & virtual KBM ----
  @Trace touchMode: TouchMode = TouchMode.Trackpad;
  @Trace nativeMultiTouch: boolean = false;
  @Trace hostSupportsMultiTouch: boolean = false;
  @Trace hostMac: boolean = false;
  @Trace fullscreenOrientation: FullscreenOrientation = FullscreenOrientation.Auto;
  @Trace remoteRelativeMouse: boolean = false;
  @Trace gamepadDriverStatus: number = GDRIVER_UNKNOWN;
  @Trace gamepadDriverError: string = '';
  @Trace gamepadDriverBannerDismissed: boolean = false;
  @Trace virtualGamepadOpen: boolean = false;
  @Trace physicalGamepadCount: number = 0;
  @Trace virtualKbmOpen: boolean = false;
  @Trace virtualKbmActiveProfileId: string = KBM_DEFAULT_PROFILE_ID;
  @Trace virtualKbmRiskNoticeAcknowledged: boolean = false;
  @Trace kbmProfiles: KbmProfile[] = [];
  @Trace kbmActiveProfile: KbmProfile | null = null;
  @Trace kbmPillPositions: KbmPillPositions = new KbmPillPositions();
  @Trace kbmUndoVisible: boolean = false;

  // ---- Privacy & remote unlock ----
  @Trace privacyScreen: boolean = false;
  @Trace privacyPhysical: boolean = false;
  @Trace privacyAllowed: boolean = false;
  @Trace privacyNotice: string = '';
  @Trace pendingPrivacy: boolean | null = null;
  @Trace remoteLocked: boolean = false;
  @Trace remoteCanUnlock: boolean = false;
  @Trace unlockVaultMeta: Map<string, UnlockVaultMeta> = new Map<string, UnlockVaultMeta>();

  // ---- Preferences, paste & diagnostics ----
  @Trace themeMode: ThemeMode = ThemeMode.System;
  @Trace appLanguage: AppLanguage = AppLanguage.System;
  @Trace feedbackPrefs: FeedbackPrefs = new FeedbackPrefs();
  @Trace clipboardSyncEnabled: boolean = true;
  @Trace pasteFeedback: PasteFeedback | null = null;
  @Trace pasteBusy: boolean = false;
  @Trace networkCheck: NetworkCheckPhase = NETWORK_CHECK_IDLE;

  // ---- Hub visual assets (decoded PixelMaps + revision counter) ----
  @Trace hubAssetsRevision: number = 0;
  readonly appIcons: Map<string, image.PixelMap> = new Map<string, image.PixelMap>();
  readonly dockIcons: Map<string, DockIconAsset> = new Map<string, DockIconAsset>();
  readonly windowThumbs: Map<string, image.PixelMap> = new Map<string, image.PixelMap>();

  // ---- File & text transfers ----
  @Trace pendingOffers: FileOfferItem[] = [];
  @Trace receivingPeers: Set<string> = new Set<string>();
  @Trace receivedTexts: ReceivedTextItem[] = [];
  @Trace lastReceivedFile: ReceivedFileItem | null = null;
  @Trace sharedItems: SharedTransferItems | null = null;
  @Trace incomingTextBanner: ReceivedTextItem | null = null;
  @Trace previewTextItem: ReceivedTextItem | null = null;
  @Trace sendTextTarget: DeviceItem | null = null;

  // ---- Internal runtime state ----
  private initialized: boolean = false;
  private savedRoomCode: string = '';
  private easyTierWork: Promise<boolean> = Promise.resolve(true);
  private activeSessionToken: number = 0;
  private nextSessionToken: number = 1;
  private sessionGeneration: number = 0;
  private surfaceOwnerLayer: AppLayer | null = null;
  private surfaceOwnerId: string = '';
  private inForeground: boolean = true;
  private toastTimer: number = -1;
  private kbmUndoTimer: number = -1;
  private decodeTimer: number = -1;
  private hubAssetsBumpTimer: number = -1;
  private textSeq: number = 0;
  private autoUnlockAttemptedToken: number = 0;

  private readonly pendingAppIcons: Map<string, ArrayBuffer> = new Map<string, ArrayBuffer>();
  private readonly pendingWindowThumbs: Map<string, ArrayBuffer> = new Map<string, ArrayBuffer>();
  private readonly pendingCursorShapes: Map<number, PendingCursorDecode> = new Map<number, PendingCursorDecode>();

  private sessionService: SessionService | null = null;
  private networkWatcher: NetworkWatcher | null = null;
  private clipboardSync: ClipboardSyncManager | null = null;
  private kbmStore: VirtualKbmStore | null = null;
  private gamepadController: GamepadController | null = null;
  private imeTargetListener: ((seq: number, field: number) => void) | null = null;
  private virtualRumbleListener: ((largeMotor: number, smallMotor: number) => void) | null = null;
  private stopVirtualRumbleListener: (() => void) | null = null;

  get dpiMonitor(): MonitorInfo | null {
    if (this.sessionPhase !== SessionPhase.Connected) {
      return null;
    }
    if (this.currentMonitorIndex < 0 || this.currentMonitorIndex >= this.monitors.length) {
      return null;
    }
    const mon: MonitorInfo = this.monitors[this.currentMonitorIndex];
    return mon.id.length > 0 && mon.dpiSteps.length > 0 ? mon : null;
  }

  getActiveSessionToken(): number {
    return this.activeSessionToken;
  }

  getGamepadController(): GamepadController | null {
    return this.gamepadController;
  }

  setImeTargetListener(listener: ((seq: number, field: number) => void) | null): void {
    this.imeTargetListener = listener;
  }

  setVirtualRumbleListeners(
    onRumble: ((largeMotor: number, smallMotor: number) => void) | null,
    onStop: (() => void) | null,
  ): void {
    this.virtualRumbleListener = onRumble;
    this.stopVirtualRumbleListener = onStop;
  }

  snapshotUiState(): RcUiState {
    return new RcUiState({
      easyTier: this.easyTier,
      layer: this.layer,
      localDeviceId: this.localDeviceId,
      ownRelayCount: this.ownRelayCount,
      ownRelays: this.ownRelays,
      activeDevice: this.activeDevice,
      sessionPhase: this.sessionPhase,
      sessionMessage: this.sessionMessage,
      streamMeta: this.streamMeta,
      quality: this.quality,
      audio: this.audio,
      monitors: this.monitors,
      currentMonitorIndex: this.currentMonitorIndex,
      windows: this.windows,
      activeWindow: this.activeWindow,
      vdriverStatus: this.vdriverStatus,
      vdriverError: this.vdriverError,
      vdisplayError: this.vdisplayError,
      gamepadDriverStatus: this.gamepadDriverStatus,
      gamepadDriverError: this.gamepadDriverError,
      gamepadDriverBannerDismissed: this.gamepadDriverBannerDismissed,
      virtualGamepadOpen: this.virtualGamepadOpen,
      virtualKbmOpen: this.virtualKbmOpen,
      virtualKbmActiveProfileId: this.virtualKbmActiveProfileId,
      virtualKbmRiskNoticeAcknowledged: this.virtualKbmRiskNoticeAcknowledged,
      physicalGamepadCount: this.physicalGamepadCount,
      privacyScreen: this.privacyScreen,
      privacyPhysical: this.privacyPhysical,
      privacyAllowed: this.privacyAllowed,
      privacyNotice: this.privacyNotice,
      pendingPrivacy: this.pendingPrivacy,
      remoteLocked: this.remoteLocked,
      remoteCanUnlock: this.remoteCanUnlock,
      unlockVaultMeta: this.unlockVaultMeta,
      vdisplayPref: this.vdisplayPref,
      sessionMonitorDpi: this.sessionMonitorDpi,
      phoneSpec: this.phoneSpec,
      createDisplayOpen: this.createDisplayOpen,
      createDisplayForNoDisplay: this.createDisplayForNoDisplay,
      noDisplayDismissed: this.noDisplayDismissed,
      hintCode: this.hintCode,
      hintMessage: this.hintMessage,
      pasteFeedback: this.pasteFeedback,
      pasteBusy: this.pasteBusy,
      hasFirstFrame: this.hasFirstFrame,
      touchMode: this.touchMode,
      nativeMultiTouch: this.nativeMultiTouch,
      hostSupportsMultiTouch: this.hostSupportsMultiTouch,
      hostMac: this.hostMac,
      fullscreenOrientation: this.fullscreenOrientation,
      remoteRelativeMouse: this.remoteRelativeMouse,
      toastMessage: this.toastMessage,
      initError: this.initError,
      customName: this.customName,
      modelName: this.modelName,
      themeMode: this.themeMode,
      appLanguage: this.appLanguage,
      feedbackPrefs: this.feedbackPrefs,
      networkCheck: this.networkCheck,
      proxyVpnActive: this.proxyVpnActive,
    });
  }

  /**
   * Idempotent one-time bootstrap: loads preferences, vault metadata, KBM store,
   * clipboard/network/session/gamepad controllers, registers RcNative handlers,
   * and initializes the Rust core.
   */
  ensureInitialized(context?: common.UIAbilityContext): void {
    if (this.initialized) {
      return;
    }
    this.initialized = true;
    const ctx: common.UIAbilityContext | undefined = context ?? getActiveAbilityContext();

    appPrefsStore.initSync(ctx);
    windowEnv.syncFromStorage();
    const snap: AppPrefsSnapshot = appPrefsStore.get();

    this.themeMode = snap.themeMode;
    this.appLanguage = snap.language;
    this.customName = snap.deviceName;
    this.touchMode = snap.touchMode;
    this.fullscreenOrientation = snap.fullscreenOrientation;
    this.nativeMultiTouch = snap.nativeMultiTouch;
    this.clipboardSyncEnabled = snap.clipboardSyncEnabled;
    this.quality = new QualityPrefs({ showStatsHud: snap.showStatsHud });
    this.feedbackPrefs = appPrefsStore.loadFeedbackPrefs();
    this.unlockVaultMeta = UnlockVault.listMeta(ctx);
    this.easyTier = new EasyTierState({ installed: true });

    this.initKbmStore(ctx, snap);
    this.initControllers(ctx);

    if (ctx) {
      clearTransferCache(ctx.cacheDir, new Set<string>(), new OhosTransferCacheFs());
      filePicker.cleanupStagedFiles(undefined, ctx);
    }

    RcNative.setEventHandler((eventJson: string): void => {
      this.handleNativeEventJson(eventJson);
    });
    RcNative.setBinaryHandler((kind: string, sessionToken: number, metaJson: string, data: ArrayBuffer): void => {
      this.handleNativeBinary(kind, sessionToken, metaJson, data);
    });

    const filesDir: string = ctx ? ctx.filesDir : '';
    const effectiveName: string = this.customName.length > 0 ? this.customName : this.modelName;
    try {
      const err: string = RcNative.init(filesDir, effectiveName);
      if (err && err.length > 0) {
        this.initError = err;
        hilog.error(LOG_DOMAIN, LOG_TAG, 'RcNative.init failed: %{public}s', err);
      } else {
        this.initError = null;
        RcNative.setSelfForm((deviceInfo.deviceType === 'tablet' || deviceInfo.deviceType === '2in1') ? 4 : 3);
        RcNative.setLanguage(windowEnv.effectiveLang);
        RcNative.setHevcSupported(RcNative.hasHevcHwDecoder());
        RcNative.setAudioEnabled(true);
      }
    } catch (e) {
      this.initError = String(e);
      hilog.error(LOG_DOMAIN, LOG_TAG, 'RcNative.init threw: %{public}s', this.initError);
    }
    this.easyTierWork = this.restoreEasyTier();
  }

  private initKbmStore(ctx: common.UIAbilityContext | undefined, snap: AppPrefsSnapshot): void {
    let kv: KeyValueStore | undefined = undefined;
    if (ctx) {
      try {
        const pref: preferences.Preferences = preferences.getPreferencesSync(ctx, { name: KBM_PREFS_NAME });
        kv = new ArkDataKeyValueAdapter(pref);
      } catch {
        kv = undefined;
      }
    }
    this.kbmStore = new VirtualKbmStore(kv);
    if (snap.virtualKbmRiskNoticeAcknowledged && !this.kbmStore.riskNoticeAcknowledged) {
      this.kbmStore.acknowledgeRiskNotice();
    }
    this.syncKbmStateFromStore();
  }

  private initControllers(ctx: common.UIAbilityContext | undefined): void {
    if (ctx) {
      this.sessionService = new SessionService(ctx);
    }
    this.networkWatcher = new NetworkWatcher((active: boolean): void => {
      this.proxyVpnActive = active;
    });
    this.networkWatcher.prime();
    this.networkWatcher.start();

    this.clipboardSync = new ClipboardSyncManager(
      (token: number): boolean => token === this.activeSessionToken && this.sessionPhase === SessionPhase.Connected,
      (token: number, payload: ClipboardPayload, _manual: boolean): void => {
        if (token !== this.activeSessionToken || this.sessionPhase !== SessionPhase.Connected) {
          return;
        }
        if (payload.text !== null) {
          RcNative.sendClipboardText(payload.text);
        } else if (payload.format === ClipboardPayload.PNG) {
          RcNative.sendClipboardImage(payload.bytes.slice().buffer);
        }
      },
      (): void => {
        this.showToast(stringsFor(windowEnv.effectiveLang).fsClipboardUnavailable);
      },
    );
    this.clipboardSync.enabled(this.clipboardSyncEnabled);

    this.gamepadController = new GamepadController({
      onSendState: (state: GamepadState): void => {
        if (this.sessionPhase === SessionPhase.Connected) {
          RcNative.sendGamepadState(
            state.slot,
            state.activeMask,
            state.buttons,
            state.lt,
            state.rt,
            state.lx,
            state.ly,
            state.rx,
            state.ry,
          );
        }
      },
      onPhysicalCountChanged: (count: number): void => {
        if (this.physicalGamepadCount !== count) {
          this.physicalGamepadCount = count;
        }
      },
      onVirtualRumble: (largeMotor: number, smallMotor: number): void => {
        if (this.virtualRumbleListener !== null) {
          this.virtualRumbleListener(largeMotor, smallMotor);
        }
      },
      onStopVirtualRumble: (): void => {
        if (this.stopVirtualRumbleListener !== null) {
          this.stopVirtualRumbleListener();
        }
      },
    });
    this.gamepadController.start();
  }

  // ---- Lifecycle hooks ----

  onForeground(): void {
    this.inForeground = true;
    windowEnv.syncFromStorage({ pageVisible: true });
    if (this.initialized) {
      RcNative.onForeground();
      RcNative.setAudioEnabled(true);
      this.clipboardSync?.resume();
    }
  }

  onBackground(): void {
    this.inForeground = false;
    windowEnv.syncFromStorage({ pageVisible: false });
    if (this.initialized) {
      RcNative.onBackground();
    }
  }

  onWindowFocusChanged(focused: boolean): void {
    this.clipboardSync?.focus(focused);
  }

  onDestroy(): void {
    this.clearDecodeTimer();
    this.clearHubAssetsBumpTimer();
    this.clearToastTimer();
    this.clearKbmUndoTimer();
    this.clipboardSync?.close();
    this.gamepadController?.stop();
    this.networkWatcher?.stop();
    this.sessionService?.stop();
    this.releaseAllHubAssets();
    hostCursorStore.reset();
    liveStatsStore.reset();
    RcNative.clearEventHandlers();
  }

  updatePhoneDisplaySpec(screenW: number, screenH: number, screenHz: number): void {
    const spec: PhoneDisplaySpec = normalizePhoneDisplaySpec(screenW, screenH, screenHz);
    if (spec.width !== this.phoneSpec.width || spec.height !== this.phoneSpec.height || spec.hz !== this.phoneSpec.hz) {
      this.phoneSpec = spec;
    }
  }

  // ---- Strict Surface Ownership ----

  attachSurface(layer: AppLayer, surfaceId: string): boolean {
    if (surfaceId.length === 0) {
      return false;
    }
    this.surfaceOwnerLayer = layer;
    this.surfaceOwnerId = surfaceId;
    return RcNative.attachSurface(surfaceId);
  }

  detachSurface(layer: AppLayer, surfaceId: string): void {
    if (this.surfaceOwnerLayer !== layer || this.surfaceOwnerId !== surfaceId) {
      return;
    }
    this.surfaceOwnerLayer = null;
    this.surfaceOwnerId = '';
    RcNative.detachSurface(surfaceId);
  }

  setSurfaceSize(surfaceId: string, width: number, height: number): void {
    if (this.surfaceOwnerId !== surfaceId || width <= 0 || height <= 0) {
      return;
    }
    RcNative.setSurfaceSize(surfaceId, Math.round(width), Math.round(height));
  }

  // ---- Native Event Dispatch ----

  private handleNativeEventJson(rawJson: string): void {
    const ev: ParsedNativeEvent | null = parseNativeEvent(rawJson);
    if (ev === null) {
      return;
    }
    switch (ev.kind) {
      case 'devicesUpdated': {
        this.localDeviceId = ev.payload.localDeviceId;
        this.ownRelayCount = ev.payload.ownRelayCount;
        this.ownRelays = ev.payload.ownRelays;
        const existingById: Map<string, DeviceItem> = new Map<string, DeviceItem>();
        for (let i = 0; i < this.devices.length; i++) {
          existingById.set(this.devices[i].id, this.devices[i]);
        }
        const merged: DeviceItem[] = [];
        for (let i = 0; i < ev.payload.devices.length; i++) {
          const incoming: DeviceItem = ev.payload.devices[i];
          const existing: DeviceItem | undefined = existingById.get(incoming.id);
          if (existing !== undefined) {
            existing.updateFrom(incoming);
            merged.push(existing);
          } else {
            merged.push(incoming);
          }
        }
        this.devices = merged;
        if (this.activeDevice !== null) {
          const activeId: string = this.activeDevice.id;
          for (let i = 0; i < merged.length; i++) {
            if (merged[i].id === activeId) {
              this.activeDevice = merged[i];
              break;
            }
          }
        }
        return;
      }
      case 'filePending': {
        this.upsertPendingOffer({
          peer: ev.payload.peer,
          batch: ev.payload.batch,
          count: ev.payload.count,
          textCount: ev.payload.textCount,
          bytes: ev.payload.bytes,
          confirm: ev.payload.confirm,
          textPreview: ev.payload.textPreview,
        });
        return;
      }
      case 'fileTransfersUpdated': {
        this.handleFileTransfersUpdated(ev.payload.peer, ev.payload.jobs);
        return;
      }
      default:
        break;
    }

    // Session-scoped events must match activeSessionToken (except 0/global notices).
    if (ev.sessionToken !== 0 && ev.sessionToken !== this.activeSessionToken) {
      return;
    }

    switch (ev.kind) {
      case 'sessionState': {
        const next: RcUiState = reduceSessionState(this.snapshotUiState(), ev.phase, ev.message);
        this.sessionPhase = next.sessionPhase;
        this.sessionMessage = stringsFor(windowEnv.effectiveLang).localizeNativeMessage(next.sessionMessage);
        this.hintCode = next.hintCode;
        this.hintMessage = next.hintMessage;
        this.hasFirstFrame = next.hasFirstFrame;
        if (ev.phase === SessionPhase.Connected) {
          this.sessionService?.start();
          this.clipboardSync?.session(this.activeSessionToken);
          this.applyQualityToNative();
          RcNative.setWatchWindows(this.layer === AppLayer.Hub ? WATCH_WINDOWS_HUB : WATCH_WINDOWS_OFF);
        } else if (ev.phase === SessionPhase.Disconnected || ev.phase === SessionPhase.Error || ev.phase === SessionPhase.Idle) {
          this.sessionService?.stop();
          this.clipboardSync?.session(null);
          this.gamepadController?.disconnectAll();
          liveStatsStore.reset();
        }
        break;
      }
      case 'streamInfo': {
        this.streamMeta = ev.meta;
        if (!this.hasFirstFrame && this.activeSessionToken !== 0) {
          const ms: MediaStats = RcNative.getMediaStats();
          if (ms.decodedFrames > 0) {
            this.hasFirstFrame = true;
          }
        }
        break;
      }
      case 'decodedFrame': {
        const current: RcUiState = this.snapshotUiState();
        const updated: RcUiState = withDecodedFrame(
          current,
          this.activeSessionToken,
          ev.sessionToken,
          ev.width,
          ev.height,
        );
        if (updated !== current) {
          this.hasFirstFrame = updated.hasFirstFrame;
          this.streamMeta = updated.streamMeta;
        }
        break;
      }
      case 'monitors': {
        const updated: RcUiState = reduceMonitors(this.snapshotUiState(), ev.monitors, ev.currentIndex);
        this.monitors = updated.monitors;
        this.currentMonitorIndex = updated.currentMonitorIndex;
        break;
      }
      case 'windows': {
        const preserveOrder: boolean = this.layer === AppLayer.Hub;
        const updated: RcUiState = reduceWindows(this.snapshotUiState(), ev.windows, preserveOrder);
        this.windows = updated.windows;
        this.activeWindow = updated.activeWindow;
        break;
      }
      case 'stats': {
        liveStatsStore.apply(ev.stats);
        if (!this.hasFirstFrame && this.activeSessionToken !== 0) {
          if (RcNative.getMediaStats().decodedFrames > 0) {
            this.hasFirstFrame = true;
          }
        }
        break;
      }
      case 'hint': {
        this.hintCode = ev.code;
        this.hintMessage = stringsFor(windowEnv.effectiveLang).localizeNativeMessage(ev.message);
        if (ev.code === HINT_NO_DISPLAY && !this.noDisplayDismissed &&
          !this.hostMac && this.vdriverStatus === VDRIVER_INSTALLED) {
          this.openCreateDisplay(true);
        }
        break;
      }
      case 'notice': {
        if (ev.message.length > 0) {
          this.showToast(stringsFor(windowEnv.effectiveLang).localizeNativeMessage(ev.message));
        }
        break;
      }
      case 'cursorUse': {
        hostCursorStore.useCursor(ev.id);
        break;
      }
      case 'cursorHidden': {
        hostCursorStore.setCursorHidden();
        break;
      }
      case 'cursorMeta': {
        hostCursorStore.setCursorMeta(ev.cursorKind);
        break;
      }
      case 'cursorPos': {
        hostCursorStore.updatePosition(ev.visible, ev.x, ev.y);
        break;
      }
      case 'imeTarget': {
        if (this.imeTargetListener !== null) {
          this.imeTargetListener(ev.seq, ev.field);
        }
        break;
      }
      case 'relativeMouse': {
        this.remoteRelativeMouse = ev.active;
        break;
      }
      case 'touchCapability': {
        this.hostSupportsMultiTouch = ev.supported;
        break;
      }
      case 'hostMac': {
        this.hostMac = ev.mac;
        if (this.activeDevice !== null) {
          appPrefsStore.saveHostMac(this.activeDevice.id, ev.mac);
        }
        break;
      }
      case 'vdisplayError': {
        this.vdisplayError = ev.message.length > 0 ? ev.message : null;
        if (this.vdisplayError !== null && !this.createDisplayOpen) {
          this.showToast(stringsFor(windowEnv.effectiveLang).localizeNativeMessage(this.vdisplayError));
        }
        break;
      }
      case 'vdriverStatus': {
        this.vdriverStatus = ev.status;
        this.vdriverError = ev.error;
        break;
      }
      case 'vdisplayPref': {
        this.vdisplayPref = ev.pref;
        break;
      }
      case 'gamepadDriverStatus': {
        this.gamepadDriverStatus = ev.status;
        this.gamepadDriverError = ev.error;
        break;
      }
      case 'gamepadRumble': {
        this.gamepadController?.onRumble(ev.slot, ev.largeMotor, ev.smallMotor);
        break;
      }
      case 'privacyScreenState': {
        this.privacyScreen = ev.on;
        this.privacyAllowed = ev.allowed;
        this.privacyPhysical = ev.physical;
        this.privacyNotice = ev.error;
        this.pendingPrivacy = null;
        break;
      }
      case 'lockState': {
        this.remoteLocked = ev.locked;
        this.remoteCanUnlock = ev.canUnlock;
        if (!ev.locked) {
          this.autoUnlockAttemptedToken = 0;
        } else if (ev.canUnlock) {
          this.maybeAutoUnlock();
        }
        break;
      }
      case 'unlockResult': {
        if (!ev.ok) {
          this.showToast(stringsFor(windowEnv.effectiveLang).unlockResultError(ev.reasonCode));
        }
        break;
      }
      case 'routeChanged': {
        if (this.quality.relayOnly !== ev.relayOnly) {
          this.quality = new QualityPrefs({
            resPreset: this.quality.resPreset,
            fpsPreset: this.quality.fpsPreset,
            mbpsPreset: this.quality.mbpsPreset,
            yuv444: this.quality.yuv444,
            relayOnly: ev.relayOnly,
            showStatsHud: this.quality.showStatsHud,
          });
        }
        break;
      }
      case 'audioState': {
        this.audio = ev.audio;
        break;
      }
      default:
        break;
    }
  }

  private handleNativeBinary(kind: string, sessionToken: number, metaJson: string, data: ArrayBuffer): void {
    if (sessionToken !== 0 && sessionToken !== this.activeSessionToken) {
      return;
    }
    if (kind === 'clipboard') {
      const meta = parseClipboardMeta(metaJson);
      if (meta !== null) {
        this.clipboardSync?.remote(sessionToken, meta.format, new Uint8Array(data));
      }
      return;
    }
    if (kind === 'appIcon') {
      const meta = parseAppIconMeta(metaJson);
      if (meta !== null && data.byteLength > 0) {
        this.pendingAppIcons.set(meta.appKey, data.slice(0));
        this.scheduleCoalescedDecode();
      }
      return;
    }
    if (kind === 'windowThumb') {
      const meta = parseWindowThumbMeta(metaJson);
      if (meta !== null && data.byteLength > 0) {
        this.pendingWindowThumbs.set(meta.hwndKey, data.slice(0));
        this.scheduleCoalescedDecode();
      }
      return;
    }
    if (kind === 'cursorShape') {
      const meta: ParsedCursorShapeMeta | null = parseCursorShapeMeta(metaJson);
      if (meta !== null && data.byteLength >= meta.glyph.width * meta.glyph.height * 4) {
        this.pendingCursorShapes.set(meta.id, {
          id: meta.id,
          glyph: meta.glyph,
          data: data.slice(0),
          cursorGen: hostCursorStore.getSessionGeneration(),
        });
        this.scheduleCoalescedDecode();
      }
    }
  }

  private scheduleCoalescedDecode(): void {
    if (this.decodeTimer >= 0) {
      return;
    }
    this.decodeTimer = setTimeout((): void => {
      this.decodeTimer = -1;
      this.drainPendingBinaryDecodes();
    }, DECODE_COALESCE_MS);
  }

  private clearDecodeTimer(): void {
    if (this.decodeTimer >= 0) {
      clearTimeout(this.decodeTimer);
      this.decodeTimer = -1;
    }
    this.pendingAppIcons.clear();
    this.pendingWindowThumbs.clear();
    this.pendingCursorShapes.clear();
  }

  private drainPendingBinaryDecodes(): void {
    const gen: number = this.sessionGeneration;

    if (this.pendingCursorShapes.size > 0) {
      const cursors: PendingCursorDecode[] = Array.from(this.pendingCursorShapes.values());
      this.pendingCursorShapes.clear();
      for (let i = 0; i < cursors.length; i++) {
        this.decodeCursorShapeAsync(cursors[i]);
      }
    }

    if (this.pendingAppIcons.size > 0) {
      const icons: Array<[string, ArrayBuffer]> = Array.from(this.pendingAppIcons.entries());
      this.pendingAppIcons.clear();
      for (let i = 0; i < icons.length; i++) {
        this.decodeAppIconAsync(gen, icons[i][0], icons[i][1]);
      }
    }

    if (this.pendingWindowThumbs.size > 0) {
      const thumbs: Array<[string, ArrayBuffer]> = Array.from(this.pendingWindowThumbs.entries());
      this.pendingWindowThumbs.clear();
      for (let i = 0; i < thumbs.length; i++) {
        this.decodeWindowThumbAsync(gen, thumbs[i][0], thumbs[i][1]);
      }
    }
  }

  private decodeCursorShapeAsync(item: PendingCursorDecode): void {
    const opts: image.InitializationOptions = {
      size: { width: item.glyph.width, height: item.glyph.height },
      srcPixelFormat: image.PixelMapFormat.RGBA_8888,
      pixelFormat: image.PixelMapFormat.RGBA_8888,
      alphaType: image.AlphaType.UNPREMUL,
    };
    image.createPixelMap(item.data, opts)
      .then((pm: image.PixelMap): void => {
        hostCursorStore.putDecodedGlyph(item.cursorGen, item.id, item.glyph, pm);
      })
      .catch(() => {
        hilog.warn(LOG_DOMAIN, LOG_TAG, 'Failed to decode cursor glyph %{public}d', item.id);
      });
  }

  private scheduleHubAssetsBump(): void {
    if (this.hubAssetsBumpTimer >= 0) {
      return;
    }
    this.hubAssetsBumpTimer = setTimeout((): void => {
      this.hubAssetsBumpTimer = -1;
      this.hubAssetsRevision += 1;
    }, DECODE_COALESCE_MS);
  }

  private clearHubAssetsBumpTimer(): void {
    if (this.hubAssetsBumpTimer >= 0) {
      clearTimeout(this.hubAssetsBumpTimer);
      this.hubAssetsBumpTimer = -1;
    }
  }

  private decodeAppIconAsync(gen: number, appKey: string, data: ArrayBuffer): void {
    const src: image.ImageSource = image.createImageSource(data);
    src.createPixelMap({ desiredPixelFormat: image.PixelMapFormat.RGBA_8888 })
      .then(async (pm: image.PixelMap): Promise<void> => {
        if (gen !== this.sessionGeneration) {
          releasePixelMapQuietly(pm);
          return;
        }
        const dockAsset: DockIconAsset = await DockIconNormalizer.normalize(pm);
        if (gen !== this.sessionGeneration) {
          releasePixelMapQuietly(pm);
          if (dockAsset.bitmap !== pm) {
            releasePixelMapQuietly(dockAsset.bitmap);
          }
          return;
        }
        const prevApp: image.PixelMap | undefined = this.appIcons.get(appKey);
        const prevDock: DockIconAsset | undefined = this.dockIcons.get(appKey);
        this.appIcons.set(appKey, pm);
        this.dockIcons.set(appKey, dockAsset);
        this.scheduleHubAssetsBump();
        if (prevApp !== undefined && prevApp !== pm) {
          releasePixelMapQuietly(prevApp);
        }
        if (prevDock !== undefined && prevDock.bitmap !== dockAsset.bitmap && prevDock.bitmap !== prevApp) {
          releasePixelMapQuietly(prevDock.bitmap);
        }
      })
      .catch(() => {
        hilog.warn(LOG_DOMAIN, LOG_TAG, 'Failed to decode appIcon for %{public}s', appKey);
      })
      .finally((): void => {
        src.release().catch(() => {});
      });
  }

  private decodeWindowThumbAsync(gen: number, hwndKey: string, data: ArrayBuffer): void {
    const src: image.ImageSource = image.createImageSource(data);
    src.createPixelMap({ desiredPixelFormat: image.PixelMapFormat.RGBA_8888 })
      .then((pm: image.PixelMap): void => {
        if (gen !== this.sessionGeneration) {
          releasePixelMapQuietly(pm);
          return;
        }
        const prev: image.PixelMap | undefined = this.windowThumbs.get(hwndKey);
        this.windowThumbs.set(hwndKey, pm);
        this.scheduleHubAssetsBump();
        if (prev !== undefined && prev !== pm) {
          releasePixelMapQuietly(prev);
        }
      })
      .catch(() => {
        hilog.warn(LOG_DOMAIN, LOG_TAG, 'Failed to decode windowThumb for %{public}s', hwndKey);
      })
      .finally((): void => {
        src.release().catch(() => {});
      });
  }

  private releaseAllHubAssets(): void {
    const released: Set<image.PixelMap> = new Set<image.PixelMap>();
    this.appIcons.forEach((pm: image.PixelMap): void => {
      released.add(pm);
    });
    this.dockIcons.forEach((asset: DockIconAsset): void => {
      released.add(asset.bitmap);
    });
    this.windowThumbs.forEach((pm: image.PixelMap): void => {
      released.add(pm);
    });
    this.appIcons.clear();
    this.dockIcons.clear();
    this.windowThumbs.clear();
    this.hubAssetsRevision += 1;
    released.forEach((pm: image.PixelMap): void => {
      releasePixelMapQuietly(pm);
    });
  }

  // ---- Session & Layer Actions ----

  connectDevice(device: DeviceItem, displayOverride: string = ''): void {
    this.ensureInitialized();
    this.resetSessionStateInternal();

    const token: number = this.nextSessionToken++;
    this.activeSessionToken = token;
    this.sessionGeneration += 1;

    const quality: QualityPrefs = appPrefsStore.loadDeviceQualityPrefs(device.id, this.quality.showStatsHud);
    const knownMac: boolean = appPrefsStore.loadHostMac(device.id);

    this.activeDevice = device;
    this.quality = quality;
    this.hostMac = knownMac;
    this.layer = AppLayer.Hub;
    this.sessionPhase = SessionPhase.Connecting;
    this.sessionMessage = '';

    const spec: PhoneDisplaySpec = this.phoneSpec;
    const targetFps: number = quality.fpsPreset > 0 ? quality.fpsPreset : Math.min(spec.hz, 60);
    const err: string = RcNative.connect(
      device.id,
      spec.width,
      spec.height,
      targetFps,
      quality.relayOnly,
      spec.width,
      spec.height,
      spec.hz,
      WATCH_WINDOWS_HUB,
      token,
      displayOverride,
    );
    if (err && err.length > 0) {
      this.sessionPhase = SessionPhase.Error;
      this.sessionMessage = stringsFor(windowEnv.effectiveLang).localizeNativeMessage(err);
    }
  }

  disconnectSession(): void {
    RcNative.disconnect();
    this.resetSessionStateInternal();
    this.layer = AppLayer.Devices;
  }

  enterFullscreen(windowItem?: RunningWindowItem | null): void {
    if (windowItem !== undefined && windowItem !== null) {
      this.activeWindow = windowItem;
      RcNative.focusWindow(windowItem.id);
    }
    this.layer = AppLayer.Fullscreen;
    RcNative.setWatchWindows(WATCH_WINDOWS_OFF);
  }

  exitFullscreen(): void {
    this.virtualGamepadOpen = false;
    this.virtualKbmOpen = false;
    this.gamepadController?.setVirtualActive(false);
    this.layer = AppLayer.Hub;
    RcNative.setWatchWindows(WATCH_WINDOWS_HUB);
  }

  backToDevices(): void {
    this.disconnectSession();
  }

  confirmInitialDisplay(): boolean {
    if (this.activeSessionToken <= 0) {
      return false;
    }
    return RcNative.confirmInitialDisplay(this.activeSessionToken);
  }

  requestKeyframe(): void {
    RcNative.requestKeyframe();
  }

  fallbackToH264(): boolean {
    if (this.activeSessionToken <= 0) {
      return false;
    }
    return RcNative.fallbackToH264(this.activeSessionToken);
  }

  private resetSessionStateInternal(): void {
    this.activeSessionToken = 0;
    this.sessionGeneration += 1;
    this.clearDecodeTimer();
    this.clearHubAssetsBumpTimer();
    this.releaseAllHubAssets();
    hostCursorStore.reset();
    liveStatsStore.reset();
    this.clipboardSync?.session(null);
    this.gamepadController?.disconnectAll();
    this.sessionService?.stop();

    const cleared: RcUiState = this.snapshotUiState().withoutSession();
    this.activeDevice = cleared.activeDevice;
    this.sessionPhase = cleared.sessionPhase;
    this.sessionMessage = cleared.sessionMessage;
    this.monitors = cleared.monitors;
    this.currentMonitorIndex = cleared.currentMonitorIndex;
    this.windows = cleared.windows;
    this.activeWindow = cleared.activeWindow;
    this.vdriverStatus = cleared.vdriverStatus;
    this.vdriverError = cleared.vdriverError;
    this.vdisplayError = cleared.vdisplayError;
    this.gamepadDriverStatus = cleared.gamepadDriverStatus;
    this.gamepadDriverError = cleared.gamepadDriverError;
    this.gamepadDriverBannerDismissed = cleared.gamepadDriverBannerDismissed;
    this.virtualGamepadOpen = cleared.virtualGamepadOpen;
    this.virtualKbmOpen = cleared.virtualKbmOpen;
    this.physicalGamepadCount = cleared.physicalGamepadCount;
    this.privacyScreen = cleared.privacyScreen;
    this.privacyPhysical = cleared.privacyPhysical;
    this.privacyAllowed = cleared.privacyAllowed;
    this.privacyNotice = cleared.privacyNotice;
    this.pendingPrivacy = cleared.pendingPrivacy;
    this.remoteLocked = cleared.remoteLocked;
    this.remoteCanUnlock = cleared.remoteCanUnlock;
    this.vdisplayPref = cleared.vdisplayPref;
    this.sessionMonitorDpi = cleared.sessionMonitorDpi;
    this.createDisplayOpen = cleared.createDisplayOpen;
    this.createDisplayForNoDisplay = cleared.createDisplayForNoDisplay;
    this.noDisplayDismissed = cleared.noDisplayDismissed;
    this.hintCode = cleared.hintCode;
    this.hintMessage = cleared.hintMessage;
    this.hasFirstFrame = cleared.hasFirstFrame;
    this.hostSupportsMultiTouch = cleared.hostSupportsMultiTouch;
    this.hostMac = cleared.hostMac;
    this.quality = cleared.quality;
    this.remoteRelativeMouse = cleared.remoteRelativeMouse;
    this.autoUnlockAttemptedToken = 0;
  }

  // ---- Devices, Relay, Trust, Paste & Diagnostics ----

  triggerScan(): void {
    RcNative.triggerScan();
  }

  async pasteCode(rawCode: string): Promise<void> {
    const trimmed: string = rawCode.trim();
    const strings = stringsFor(windowEnv.effectiveLang);
    if (trimmed.length === 0) {
      this.pasteFeedback = { ok: false, message: strings.pasteEmptyError };
      return;
    }
    this.pasteBusy = true;
    try {
      const resultJson: string = await RcNative.pasteCode(trimmed);
      let ok: boolean = false;
      let message: string = strings.pasteParseError;
      if (resultJson && resultJson.length > 0) {
        try {
          const parsed: Record<string, Object> = JSON.parse(resultJson) as Record<string, Object>;
          ok = parsed['ok'] === true;
          if (typeof parsed['message'] === 'string' && (parsed['message'] as string).length > 0) {
            message = strings.localizeNativeMessage(parsed['message'] as string);
          }
        } catch {
          message = strings.localizeNativeMessage(resultJson);
        }
      }
      this.pasteFeedback = { ok, message };
    } finally {
      this.pasteBusy = false;
    }
  }

  clearPasteFeedback(): void {
    this.pasteFeedback = null;
  }

  renameDevice(idHex: string, newName: string): void {
    RcNative.renameDevice(idHex, newName.trim());
  }

  rememberDevice(idHex: string): void {
    RcNative.rememberDevice(idHex);
  }

  forgetDevice(idHex: string): void {
    RcNative.forgetDevice(idHex);
    this.removeUnlockCredential(idHex, true);
  }

  agreeRemember(idHex: string): void {
    RcNative.agreeRemember(idHex);
  }

  refuseRemember(idHex: string): void {
    RcNative.refuseRemember(idHex);
  }

  cancelRemember(idHex: string): void {
    RcNative.cancelRemember(idHex);
  }

  retryDevice(idHex: string): void {
    RcNative.retryDevice(idHex);
  }

  setPrimaryRelay(url: string): void {
    RcNative.setPrimaryRelay(url);
  }

  removeOwnRelay(url: string): void {
    RcNative.removeOwnRelay(url);
  }

  private async restoreEasyTier(): Promise<boolean> {
    try {
      const code = await restoreRoomCode(appPrefsStore, sealRoomCode, openRoomCode,
        (value: string): boolean => parseEasyTierCode(value) !== null);
      this.savedRoomCode = code;
      const enabled = code.length > 0 && appPrefsStore.readRoomPrefs().enabled && this.initError === null;
      const applied = !enabled || this.applyNativeRoom(code);
      this.easyTier = new EasyTierState({ installed: true, enabled: enabled && applied, room: parseEasyTierCode(code) });
      if (!applied) {
        return this.easyTierFailure(false);
      }
      return true;
    } catch {
      return this.easyTierFailure(true);
    }
  }

  private applyNativeRoom(code: string): boolean {
    try {
      return RcNative.setEasyTier(code);
    } catch {
      return false;
    }
  }

  private easyTierFailure(storage: boolean): boolean {
    const en = stringsFor(windowEnv.effectiveLang).isEn;
    const message = storage
      ? (en ? 'EasyTier secure storage is unavailable.' : 'EasyTier 安全存储不可用')
      : (en ? 'EasyTier settings were saved but could not be applied.' : 'EasyTier 配置已保存，但未能生效');
    this.showToast(message);
    return false;
  }

  setEasyTier(code: string, enabled: boolean): Promise<boolean> {
    // A single FIFO covers restore, import, save and toggle, including their flushes.
    this.easyTierWork = this.easyTierWork.then(() => this.applyEasyTier(code.trim(), enabled));
    return this.easyTierWork;
  }

  private async applyEasyTier(code: string, enabled: boolean): Promise<boolean> {
    const effectiveCode = code || this.savedRoomCode;
    const room = parseEasyTierCode(effectiveCode);
    if ((code || enabled) && room === null) {
      return false;
    }
    try {
      let encrypted: string | undefined = undefined;
      if (code && code !== this.savedRoomCode) {
        encrypted = await sealRoomCode(code);
      }
      await appPrefsStore.writeRoomPrefs(encrypted, enabled, encrypted !== undefined);
    } catch {
      return this.easyTierFailure(true);
    }
    this.savedRoomCode = effectiveCode;
    const ok = this.applyNativeRoom(enabled ? effectiveCode : '');
    if (!ok) {
      this.easyTier = new EasyTierState({ installed: true, enabled: enabled ? false : this.easyTier.enabled, room });
      return this.easyTierFailure(false);
    }
    this.easyTier = new EasyTierState({ installed: true, enabled, room });
    return true;
  }

  saveEasyTierRoom(name: string, secret: string, peers: string[], enabled: boolean): Promise<boolean> {
    const room = new EasyTierRoom(name.trim(), secret, peers);
    return this.setEasyTier(encodeEasyTierRoom(room), enabled);
  }



  async runNetworkDiagnosis(netInfoJson?: string): Promise<void> {
    this.networkCheck = NETWORK_CHECK_RUNNING;
    try {
      const payload: string = (netInfoJson !== undefined && netInfoJson.length > 0 && netInfoJson !== '{}')
        ? netInfoJson
        : (this.networkWatcher !== null ? await this.networkWatcher.getDoctorNetInfoJson() : '{}');
      const raw: string = await RcNative.diagnoseNetwork(payload, 'harmonyos');
      const report: NetworkCheckReport | null = parseNetworkCheckReport(raw);
      if (report !== null) {
        this.networkCheck = { kind: 'done', report };
      } else {
        this.networkCheck = { kind: 'failed', message: raw || 'Network check failed' };
      }
    } catch (e) {
      this.networkCheck = { kind: 'failed', message: String(e) };
    }
  }

  clearNetworkCheck(): void {
    this.networkCheck = NETWORK_CHECK_IDLE;
  }

  // ---- Monitors, Windows & Virtual Displays ----

  selectMonitor(index: number): void {
    if (index < 0 || index >= this.monitors.length) {
      return;
    }
    this.currentMonitorIndex = index;
    RcNative.selectMonitor(index);
  }

  setMonitorDpi(monitorId: string, dpiPercent: number): void {
    const nextMap: Map<string, number> = new Map<string, number>(this.sessionMonitorDpi);
    nextMap.set(monitorId, dpiPercent);
    this.sessionMonitorDpi = nextMap;
    RcNative.setMonitorDpi(monitorId, dpiPercent);
  }

  setRememberMonitorDpi(enabled: boolean): void {
    if (this.activeDevice === null) {
      return;
    }
    RcNative.setRememberMonitorDpi(this.activeDevice.id, this.activeSessionToken, enabled);
  }

  focusWindow(hwnd: string): void {
    RcNative.focusWindow(hwnd);
  }

  focusWindowForPreview(hwnd: string): void {
    RcNative.focusWindowForPreview(this.activeSessionToken, hwnd);
  }

  finishLivePreviewFocus(): void {
    RcNative.finishLivePreviewFocus(this.activeSessionToken);
  }

  moveWindowToMonitor(hwnd: string, monitorIndex: number): void {
    RcNative.moveWindowToMonitor(hwnd, monitorIndex);
  }

  openCreateDisplay(forNoDisplay: boolean = false): void {
    this.vdisplayError = null;
    this.createDisplayForNoDisplay = forNoDisplay;
    this.createDisplayOpen = true;
  }

  closeCreateDisplay(): void {
    this.createDisplayOpen = false;
    this.createDisplayForNoDisplay = false;
  }

  dismissNoDisplay(): void {
    this.noDisplayDismissed = true;
    this.createDisplayOpen = false;
    this.createDisplayForNoDisplay = false;
  }

  createVirtualDisplay(
    followController: boolean,
    width: number,
    height: number,
    hz: number,
    markHasAuto: boolean,
    isAutoKind: boolean,
  ): void {
    if (this.activeDevice === null) {
      return;
    }
    this.vdisplayError = null;
    RcNative.createVirtualDisplay(
      this.activeDevice.id,
      followController,
      width,
      height,
      hz,
      markHasAuto,
      isAutoKind,
    );
  }

  closeVirtualDisplay(id: string): void {
    RcNative.closeVirtualDisplay(id);
  }

  installVirtualDisplayDriver(): void {
    RcNative.installVirtualDisplayDriver();
  }

  clearVdisplayError(): void {
    this.vdisplayError = null;
  }

  // ---- Quality, Audio, Privacy & Unlock ----

  updateQuality(next: QualityPrefs): void {
    this.quality = next;
    appPrefsStore.setShowStatsHud(next.showStatsHud);
    if (this.activeDevice !== null) {
      appPrefsStore.saveDeviceQualityPrefs(this.activeDevice.id, next);
    }
    this.applyQualityToNative();
  }

  setRelayOnly(relayOnly: boolean): void {
    const next: QualityPrefs = new QualityPrefs({
      resPreset: this.quality.resPreset,
      fpsPreset: this.quality.fpsPreset,
      mbpsPreset: this.quality.mbpsPreset,
      yuv444: this.quality.yuv444,
      relayOnly,
      showStatsHud: this.quality.showStatsHud,
    });
    this.quality = next;
    if (this.activeDevice !== null) {
      appPrefsStore.saveDeviceQualityPrefs(this.activeDevice.id, next);
    }
    RcNative.setRelayOnly(relayOnly);
  }

  setShowStatsHud(show: boolean): void {
    this.quality = new QualityPrefs({
      resPreset: this.quality.resPreset,
      fpsPreset: this.quality.fpsPreset,
      mbpsPreset: this.quality.mbpsPreset,
      yuv444: this.quality.yuv444,
      relayOnly: this.quality.relayOnly,
      showStatsHud: show,
    });
    appPrefsStore.setShowStatsHud(show);
  }

  private applyQualityToNative(): void {
    if (this.sessionPhase !== SessionPhase.Connected) {
      return;
    }
    const q: QualityPrefs = this.quality;
    const spec: PhoneDisplaySpec = this.phoneSpec;
    const shortSide: number = q.resPreset > 1 ? q.resPreset : 0;
    const fitW: number = q.resPreset === 1 ? 0 : spec.width;
    const fitH: number = q.resPreset === 1 ? 0 : spec.height;
    const autoFps: boolean = q.fpsPreset === 0;
    const fps: number = autoFps ? Math.min(spec.hz, 60) : q.fpsPreset;
    const kbps: number = q.mbpsPreset > 0 ? q.mbpsPreset * 1000 : 0;
    RcNative.setQuality(fitW, fitH, shortSide, fps, kbps, q.yuv444, autoFps);
  }

  setAudioEnabled(enabled: boolean): void {
    RcNative.setAudioEnabled(enabled);
  }

  toggleAudioEnabled(): void {
    RcNative.setAudioEnabled(true);
    RcNative.toggleAudioEnabled();
  }

  setAudioVolume(volume: number, commit: boolean): void {
    RcNative.setAudioVolume(Math.max(0, Math.min(100, Math.round(volume))), commit);
  }

  setHostAudioVolume(volume: number, commit: boolean): void {
    RcNative.setHostAudioVolume(Math.max(0, Math.min(100, Math.round(volume))), commit);
  }

  toggleHostAudioMute(): void {
    RcNative.toggleHostAudioMute();
  }

  setAudioOptions(lossless: boolean, channels: number): void {
    RcNative.setAudioOptions(lossless, channels);
  }

  setPrivacyScreen(on: boolean): void {
    this.pendingPrivacy = on;
    RcNative.setPrivacyScreen(on);
  }

  setAutoPrivacy(on: boolean): void {
    if (this.activeDevice === null) {
      return;
    }
    RcNative.setAutoPrivacy(this.activeDevice.id, this.activeSessionToken, on);
  }

  setPrivacyOverlay(overlay: boolean): void {
    if (this.activeDevice === null) {
      return;
    }
    RcNative.setPrivacyOverlay(this.activeDevice.id, this.activeSessionToken, overlay);
  }

  setLockOnDisconnect(on: boolean): void {
    if (this.activeDevice === null) {
      return;
    }
    RcNative.setLockOnDisconnect(this.activeDevice.id, this.activeSessionToken, on);
    RcNative.sendLockOnDisconnect(this.activeDevice.id, this.activeSessionToken, on);
  }

  unlockWithSecret(secret: string, isPin: boolean, autoUnlock: boolean = false): void {
    RcNative.sendUnlock(secret, isPin, autoUnlock);
  }

  async unlockWithVault(hostId: string, autoUnlock: boolean = false): Promise<boolean> {
    const sessionToken: number = this.activeSessionToken;
    const entry = await UnlockVault.decrypt(hostId);
    if (entry === null) {
      if (!autoUnlock && this.activeSessionToken === sessionToken && this.activeDevice?.id === hostId) {
        this.showToast(stringsFor(windowEnv.effectiveLang).unlockCredMissing);
      }
      return false;
    }
    if (this.activeSessionToken !== sessionToken || this.activeDevice?.id !== hostId) {
      return false;
    }
    RcNative.sendUnlock(entry.secret, entry.meta.isPin, autoUnlock);
    return true;
  }

  async saveUnlockCredential(hostId: string, secret: string, isPin: boolean, auto: boolean): Promise<boolean> {
    const strings = stringsFor(windowEnv.effectiveLang);
    const ok: boolean = await UnlockVault.save(hostId, secret, isPin, auto);
    if (ok) {
      this.unlockVaultMeta = UnlockVault.listMeta();
      this.showToast(strings.unlockCredSaved);
    } else {
      this.showToast(strings.unlockCredSaveFailed);
    }
    return ok;
  }

  setUnlockAuto(hostId: string, auto: boolean): void {
    if (UnlockVault.setAuto(hostId, auto)) {
      this.unlockVaultMeta = UnlockVault.listMeta();
    }
  }

  removeUnlockCredential(hostId: string, silent: boolean = false): void {
    const hadMeta: boolean = this.unlockVaultMeta.has(hostId);
    if (UnlockVault.remove(hostId)) {
      this.unlockVaultMeta = UnlockVault.listMeta();
      if (!silent && hadMeta) {
        this.showToast(stringsFor(windowEnv.effectiveLang).unlockCredCleared);
      }
    }
  }

  private maybeAutoUnlock(): void {
    if (this.activeDevice === null || this.autoUnlockAttemptedToken === this.activeSessionToken) {
      return;
    }
    const meta: UnlockVaultMeta | undefined = this.unlockVaultMeta.get(this.activeDevice.id);
    if (meta === undefined || !meta.auto) {
      return;
    }
    this.autoUnlockAttemptedToken = this.activeSessionToken;
    this.unlockWithVault(this.activeDevice.id, true).catch(() => {});
  }

  // ---- Input, Preferences, Gamepad & KBM ----

  sendMouseMove(x: number, y: number): void {
    hostCursorStore.hideHostCursor();
    RcNative.sendMouseMove(Math.round(x), Math.round(y));
  }

  sendMouseDelta(dx: number, dy: number): void {
    hostCursorStore.hideHostCursor();
    RcNative.sendMouseDelta(Math.round(dx), Math.round(dy));
  }

  sendMouseButton(button: number, down: boolean): void {
    RcNative.sendMouseButton(Math.trunc(button), down);
  }

  sendTouchFrame(words: number[]): void {
    RcNative.sendTouchFrame(words);
  }

  sendPen(phase: number, x: number, y: number, pressure: number, tiltX: number, tiltY: number, flags: number): void {
    RcNative.sendPen(
      Math.trunc(phase),
      Math.round(x),
      Math.round(y),
      Math.round(pressure),
      Math.round(tiltX),
      Math.round(tiltY),
      Math.trunc(flags),
    );
  }

  sendWheel(delta: number, horizontal: boolean): void {
    RcNative.sendWheel(Math.round(delta), horizontal);
  }

  sendKey(scan: number, down: boolean): void {
    RcNative.sendKey(Math.trunc(scan), down);
  }

  sendText(text: string): void {
    RcNative.sendText(text);
  }

  releaseAll(): void {
    RcNative.releaseAll();
  }

  imeTapUp(seq: number): void {
    RcNative.imeTapUp(this.activeSessionToken, seq);
  }

  imeProbe(seq: number, x: number, y: number): void {
    RcNative.imeProbe(this.activeSessionToken, seq, x, y);
  }

  setTouchMode(mode: TouchMode): void {
    this.touchMode = mode;
    appPrefsStore.setTouchMode(mode);
  }

  setNativeMultiTouch(enabled: boolean): void {
    this.nativeMultiTouch = enabled;
    appPrefsStore.setNativeMultiTouch(enabled);
  }

  setFullscreenOrientation(orientation: FullscreenOrientation): void {
    this.fullscreenOrientation = orientation;
    appPrefsStore.setFullscreenOrientation(orientation);
    if (this.layer === AppLayer.Fullscreen) {
      setPreferredOrientation(orientation);
    }
  }

  setThemeMode(mode: ThemeMode): void {
    this.themeMode = mode;
    appPrefsStore.setThemeMode(mode);
    applyThemeMode(mode);
    windowEnv.syncFromStorage();
  }

  setAppLanguage(language: AppLanguage): void {
    this.appLanguage = language;
    appPrefsStore.setAppLanguage(language);
    const systemLang: string | undefined = AppStorage.get<string>('rcSystemLang');
    const resolvedSystem: 'zh' | 'en' = (systemLang !== undefined && systemLang.length > 0)
      ? (systemLang.toLowerCase().startsWith('zh') ? 'zh' : 'en')
      : 'zh';
    const effective: 'zh' | 'en' = language === AppLanguage.En
      ? 'en'
      : (language === AppLanguage.Zh ? 'zh' : resolvedSystem);
    AppStorage.setOrCreate<string>('rcAppLang', language);
    AppStorage.setOrCreate<number>('rcLangVersion', windowEnv.langVersion + 1);
    windowEnv.syncFromStorage({ effectiveLang: effective, langVersion: windowEnv.langVersion + 1 });
    RcNative.setLanguage(effective);
  }

  setCustomName(name: string): void {
    const cleaned: string = name.replace(/[\t\r\n]/g, ' ').trim().slice(0, MAX_DEVICE_NAME_LEN);
    const custom: string = cleaned === this.modelName ? '' : cleaned;
    if (custom === this.customName) {
      return;
    }
    this.customName = custom;
    appPrefsStore.setCustomName(custom);
    RcNative.setDeviceName(custom.length > 0 ? custom : this.modelName);
  }

  updateFeedbackPrefs(prefs: FeedbackPrefs): void {
    this.feedbackPrefs = prefs;
    appPrefsStore.saveFeedbackPrefs(prefs);
  }

  setClipboardSyncEnabled(enabled: boolean): void {
    this.clipboardSyncEnabled = enabled;
    appPrefsStore.setClipboardSyncEnabled(enabled);
    this.clipboardSync?.enabled(enabled);
  }

  sendClipboardNow(): void {
    this.clipboardSync?.sendNow();
  }

  setVirtualGamepadOpen(open: boolean): void {
    this.virtualGamepadOpen = open;
    if (open) {
      this.virtualKbmOpen = false;
    }
    this.gamepadController?.setVirtualActive(open);
  }

  updateVirtualGamepadState(
    buttons: number,
    lt: number,
    rt: number,
    lx: number,
    ly: number,
    rx: number,
    ry: number,
  ): void {
    this.gamepadController?.updateVirtualState(buttons, lt, rt, lx, ly, rx, ry);
  }

  installGamepadDriver(): void {
    RcNative.installGamepadDriver();
  }

  dismissGamepadDriverBanner(): void {
    this.gamepadDriverBannerDismissed = true;
  }

  setVirtualKbmOpen(open: boolean): void {
    this.virtualKbmOpen = open;
    if (open) {
      this.virtualGamepadOpen = false;
      this.gamepadController?.setVirtualActive(false);
    }
  }

  acknowledgeVirtualKbmRiskNotice(): void {
    this.kbmStore?.acknowledgeRiskNotice();
    this.virtualKbmRiskNoticeAcknowledged = true;
    appPrefsStore.setVirtualKbmRiskNoticeAcknowledged(true);
  }

  selectKbmProfile(id: string): void {
    if (this.kbmStore === null) {
      return;
    }
    this.kbmStore.select(id);
    this.syncKbmStateFromStore();
  }

  createKbmProfile(name: string): KbmProfile | null {
    if (this.kbmStore === null) {
      return null;
    }
    const created: KbmProfile = this.kbmStore.create(name);
    this.syncKbmStateFromStore();
    return created;
  }

  duplicateKbmProfile(id: string, customSuffix: string): KbmProfile | null {
    if (this.kbmStore === null) {
      return null;
    }
    const dup: KbmProfile = this.kbmStore.duplicate(id, customSuffix);
    this.syncKbmStateFromStore();
    return dup;
  }

  renameKbmProfile(id: string, name: string): void {
    if (this.kbmStore === null) {
      return;
    }
    this.kbmStore.rename(id, name);
    this.syncKbmStateFromStore();
  }

  deleteKbmProfile(id: string): boolean {
    if (this.kbmStore === null) {
      return false;
    }
    const ok: boolean = this.kbmStore.delete(id, Date.now());
    if (ok) {
      this.syncKbmStateFromStore();
      this.kbmUndoVisible = true;
      this.clearKbmUndoTimer();
      this.kbmUndoTimer = setTimeout((): void => {
        this.kbmUndoTimer = -1;
        this.kbmUndoVisible = false;
      }, 3000);
    }
    return ok;
  }

  undoDeleteKbmProfile(): boolean {
    if (this.kbmStore === null) {
      return false;
    }
    const ok: boolean = this.kbmStore.undoDelete(Date.now());
    this.clearKbmUndoTimer();
    this.kbmUndoVisible = false;
    if (ok) {
      this.syncKbmStateFromStore();
    }
    return ok;
  }

  updateKbmLayout(id: string, portrait: boolean, controls: KbmControl[], customSuffix: string): KbmProfile | null {
    if (this.kbmStore === null) {
      return null;
    }
    const updated: KbmProfile = this.kbmStore.updateLayout(id, portrait, controls, customSuffix);
    this.syncKbmStateFromStore();
    return updated;
  }

  updateKbmSettings(
    id: string,
    cameraMode: KbmCameraMode,
    sensitivity: number,
    opacity: number,
    blankTapMode?: KbmBlankTapMode,
    gyroMode?: KbmGyroMode,
    gyroSensitivity?: number,
  ): KbmProfile | null {
    if (this.kbmStore === null) {
      return null;
    }
    const updated: KbmProfile = this.kbmStore.updateSettings(
      id,
      cameraMode,
      sensitivity,
      opacity,
      blankTapMode,
      gyroMode,
      gyroSensitivity,
    );
    this.syncKbmStateFromStore();
    return updated;
  }

  updateKbmBlankTapMode(mode: KbmBlankTapMode): void {
    if (this.kbmStore === null) {
      return;
    }
    this.kbmStore.updateBlankTapMode(mode);
    this.syncKbmStateFromStore();
  }

  updateKbmGyro(mode: KbmGyroMode, sensitivity: number): void {
    if (this.kbmStore === null) {
      return;
    }
    this.kbmStore.updateGyro(mode, sensitivity);
    this.syncKbmStateFromStore();
  }

  importKbmShareCode(raw: string): KbmImportResult {
    if (this.kbmStore === null) {
      return VirtualKbmCodec.decodeShareCode(raw);
    }
    const res: KbmImportResult = this.kbmStore.importShareCode(raw);
    if (res.ok) {
      this.syncKbmStateFromStore();
    }
    return res;
  }

  exportKbmShareCode(profile: KbmProfile): string {
    return VirtualKbmCodec.encodeShareCode(profile);
  }

  saveKbmPillPos(portrait: boolean, pos: KbmPillPos): void {
    if (this.kbmStore === null) {
      return;
    }
    this.kbmPillPositions = this.kbmStore.savePillPos(portrait, pos);
  }

  private syncKbmStateFromStore(): void {
    if (this.kbmStore === null) {
      return;
    }
    const active: KbmProfile = this.kbmStore.currentProfile;
    this.kbmProfiles = this.kbmStore.profiles;
    this.kbmActiveProfile = active;
    this.virtualKbmActiveProfileId = active.id;
    this.virtualKbmRiskNoticeAcknowledged = this.kbmStore.riskNoticeAcknowledged;
    this.kbmPillPositions = this.kbmStore.pillPositions();
    appPrefsStore.setVirtualKbmActiveProfileId(active.id);
  }

  private clearKbmUndoTimer(): void {
    if (this.kbmUndoTimer >= 0) {
      clearTimeout(this.kbmUndoTimer);
      this.kbmUndoTimer = -1;
    }
  }

  // ---- File & Text Transfer Actions ----

  async pickAndSendFiles(peerId: string): Promise<void> {
    const picked: PickedFile[] = await filePicker.pickFiles();
    if (picked.length === 0) {
      return;
    }
    const paths: string[] = [];
    for (let i = 0; i < picked.length; i++) {
      paths.push(picked[i].stagedPath);
    }
    this.sendFilesToPeer(peerId, paths);
  }

  sendFilesToPeer(peerId: string, paths: ReadonlyArray<string>): boolean {
    const strings = stringsFor(windowEnv.effectiveLang);
    if (paths.length === 0) {
      this.showToast(strings.fileNoItems);
      return false;
    }
    const ok: boolean = RcNative.sendFiles(JSON.stringify({
      peer: peerId,
      id: newTransferIdHex(),
      sources: paths,
    }));
    if (!ok) {
      this.showToast(strings.fileStartError);
    }
    return ok;
  }

  sendTextToPeer(peerId: string, text: string): boolean {
    const strings = stringsFor(windowEnv.effectiveLang);
    if (!validTransferText(text)) {
      this.showToast(strings.textInvalid);
      return false;
    }
    const ok: boolean = RcNative.sendFileText(JSON.stringify({
      peer: peerId,
      id: newTransferIdHex(),
      text,
    }));
    if (!ok) {
      this.showToast(strings.fileStartError);
    }
    return ok;
  }

  acceptFileOffer(peer: string, offer: FileOfferItem): void {
    const nextReceiving: Set<string> = new Set<string>(this.receivingPeers);
    nextReceiving.add(peer);
    this.receivingPeers = nextReceiving;

    const ctx: common.UIAbilityContext | undefined = getActiveAbilityContext();
    const destDir: string = ctx ? `${ctx.cacheDir}/file_transfer` : '';
    const payload: string = JSON.stringify({
      peer,
      id: newTransferIdHex(),
      batch: offer.batch,
      dest: destDir,
    });
    const ok: boolean = RcNative.pullFiles(payload);
    if (!ok) {
      const reverted: Set<string> = new Set<string>(this.receivingPeers);
      reverted.delete(peer);
      this.receivingPeers = reverted;
      this.showToast(stringsFor(windowEnv.effectiveLang).fileStartError);
    }
  }

  declineFileOffer(peer: string, offer: FileOfferItem): void {
    RcNative.declineFiles(JSON.stringify({ peer, batch: offer.batch }));
    this.removePendingOffer(peer, offer.batch);
  }

  copyReceivedText(item: ReceivedTextItem): boolean {
    try {
      const sysBoard: pasteboard.SystemPasteboard = pasteboard.getSystemPasteboard();
      const data: pasteboard.PasteData = pasteboard.createData(pasteboard.MIMETYPE_TEXT_PLAIN, item.text);
      sysBoard.setDataSync(data);
      this.dismissReceivedText(item);
      return true;
    } catch {
      this.showToast(stringsFor(windowEnv.effectiveLang).textActionFailed);
      return false;
    }
  }

  dismissReceivedText(item: ReceivedTextItem): void {
    this.receivedTexts = this.receivedTexts.filter((t: ReceivedTextItem): boolean => t.id !== item.id);
    if (this.incomingTextBanner !== null && this.incomingTextBanner.id === item.id) {
      this.incomingTextBanner = this.receivedTexts.length > 0 ? this.receivedTexts[0] : null;
    }
    if (this.previewTextItem !== null && this.previewTextItem.id === item.id) {
      this.previewTextItem = null;
    }
  }

  dismissLastReceivedFile(): void {
    this.lastReceivedFile = null;
  }

  setSharedItems(items: SharedTransferItems | null): void {
    this.sharedItems = items;
  }

  clearSharedItems(): void {
    this.sharedItems = null;
  }

  openTextPreview(item: ReceivedTextItem): void {
    this.previewTextItem = item;
  }

  closeTextPreview(): void {
    this.previewTextItem = null;
  }

  openSendTextDialog(device: DeviceItem): void {
    this.sendTextTarget = device;
  }

  closeSendTextDialog(): void {
    this.sendTextTarget = null;
  }

  private upsertPendingOffer(offer: FileOfferItem): void {
    const filtered: FileOfferItem[] = this.pendingOffers.filter(
      (existing: FileOfferItem): boolean => existing.peer !== offer.peer,
    );
    if (offer.count > 0 || offer.textCount > 0) {
      filtered.push(offer);
    }
    this.pendingOffers = filtered;
  }

  private removePendingOffer(peer: string, batch: string): void {
    this.pendingOffers = this.pendingOffers.filter(
      (existing: FileOfferItem): boolean => !(existing.peer === peer && existing.batch === batch),
    );
  }

  private handleFileTransfersUpdated(peer: string, jobs: ReadonlyArray<ParsedTransferJob>): void {
    let anyActive: boolean = false;
    const strings = stringsFor(windowEnv.effectiveLang);

    for (let i = 0; i < jobs.length; i++) {
      const job: ParsedTransferJob = jobs[i];
      if (job.state === 'running' || job.state === 'pending') {
        anyActive = true;
      } else if (job.state === 'done' || job.state === 'completed') {
        if (job.texts.length > 0) {
          const added: ReceivedTextItem[] = [];
          for (let t = 0; t < job.texts.length; t++) {
            const txt: string = job.texts[t];
            if (validTransferText(txt)) {
              this.textSeq += 1;
              added.push({
                id: `txt_${this.textSeq}`,
                peer,
                text: txt,
                isLink: isWebLink(txt),
              });
            }
          }
          if (added.length > 0) {
            this.receivedTexts = added.concat(this.receivedTexts);
            this.incomingTextBanner = added[0];
          }
        }
        if (job.paths.length > 0) {
          const lastPath: string = job.paths[job.paths.length - 1];
          this.lastReceivedFile = {
            name: transferFileName(lastPath),
            uri: lastPath,
          };
        }
      } else if (job.state === 'failed' || job.state === 'error') {
        this.showToast(strings.fileTransferError(job.error.length > 0 ? job.error : null));
      }
    }

    if (peer.length > 0) {
      const nextReceiving: Set<string> = new Set<string>(this.receivingPeers);
      if (anyActive) {
        nextReceiving.add(peer);
      } else {
        nextReceiving.delete(peer);
      }
      this.receivingPeers = nextReceiving;
    }
  }

  // ---- Toast helper ----

  showToast(message: string): void {
    this.toastMessage = message;
    this.clearToastTimer();
    this.toastTimer = setTimeout((): void => {
      this.toastTimer = -1;
      this.toastMessage = null;
    }, TOAST_AUTO_CLEAR_MS);
  }

  consumeToast(): void {
    this.clearToastTimer();
    this.toastMessage = null;
  }

  private clearToastTimer(): void {
    if (this.toastTimer >= 0) {
      clearTimeout(this.toastTimer);
      this.toastTimer = -1;
    }
  }
}

export const rcAppStore: RcAppStore = new RcAppStore();
