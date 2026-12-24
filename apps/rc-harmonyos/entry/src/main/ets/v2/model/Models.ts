import { KBM_DEFAULT_PROFILE_ID } from '../input/VirtualKbmModels';

function clampInt(value: number, min: number, max: number): number {
  if (value < min) {
    return min;
  }
  if (value > max) {
    return max;
  }
  return value;
}

export enum AppLayer {
  Devices = 'Devices',
  Hub = 'Hub',
  Fullscreen = 'Fullscreen',
}

export enum TouchMode {
  Trackpad = 'trackpad',
  Direct = 'direct',
}

export function touchModeFromPref(raw: string | null | undefined): TouchMode {
  return raw === 'direct' ? TouchMode.Direct : TouchMode.Trackpad;
}

export enum FullscreenOrientation {
  Auto = 'auto',
  Landscape = 'landscape',
  Portrait = 'portrait',
}

export function fullscreenOrientationFromPref(raw: string | null | undefined): FullscreenOrientation {
  switch (raw) {
    case 'landscape':
      return FullscreenOrientation.Landscape;
    case 'portrait':
      return FullscreenOrientation.Portrait;
    default:
      return FullscreenOrientation.Auto;
  }
}

export enum ThemeMode {
  System = 'system',
  Light = 'light',
  Dark = 'dark',
}

export function themeModeFromPref(raw: string | null | undefined): ThemeMode {
  switch (raw) {
    case 'light':
      return ThemeMode.Light;
    case 'dark':
      return ThemeMode.Dark;
    default:
      return ThemeMode.System;
  }
}

export enum AppLanguage {
  System = 'system',
  Zh = 'zh',
  En = 'en',
}

export function appLanguageFromPref(raw: string | null | undefined): AppLanguage {
  switch (raw) {
    case 'zh':
      return AppLanguage.Zh;
    case 'en':
      return AppLanguage.En;
    default:
      return AppLanguage.System;
  }
}

export enum HapticLevel {
  OFF = 'off',
  LIGHT = 'light',
  MEDIUM = 'medium',
  STRONG = 'strong',
}

export function hapticLevelNext(level: HapticLevel): HapticLevel {
  switch (level) {
    case HapticLevel.OFF:
      return HapticLevel.LIGHT;
    case HapticLevel.LIGHT:
      return HapticLevel.MEDIUM;
    case HapticLevel.MEDIUM:
      return HapticLevel.STRONG;
    case HapticLevel.STRONG:
      return HapticLevel.OFF;
  }
}

export function hapticLevelFromPref(raw: string | null | undefined): HapticLevel {
  switch (raw) {
    case 'off':
      return HapticLevel.OFF;
    case 'light':
      return HapticLevel.LIGHT;
    case 'strong':
      return HapticLevel.STRONG;
    default:
      return HapticLevel.MEDIUM;
  }
}

export interface FeedbackPrefsInit {
  trackpadRipple?: boolean;
  trackpadHoldRing?: boolean;
  trackpadHaptic?: HapticLevel;
  directRipple?: boolean;
  directHoldRing?: boolean;
  directHaptic?: HapticLevel;
  nativeTouchHaptic?: HapticLevel;
  keyboardWheelHaptic?: HapticLevel;
  uiHaptic?: HapticLevel;
  showScrollWheel?: boolean;
  showPanWheel?: boolean;
  threeFingerAutoIme?: boolean;
  tapTextAutoIme?: boolean;
}

export class FeedbackPrefs {
  static readonly PREFS_NAME: string = 'rc_feedback_prefs';
  static readonly KEY_TRACKPAD_RIPPLE: string = 'trackpad_ripple';
  static readonly KEY_TRACKPAD_HOLD_RING: string = 'trackpad_hold_ring';
  static readonly KEY_TRACKPAD_HAPTIC: string = 'trackpad_haptic';
  static readonly KEY_DIRECT_RIPPLE: string = 'direct_ripple';
  static readonly KEY_DIRECT_HOLD_RING: string = 'direct_hold_ring';
  static readonly KEY_DIRECT_HAPTIC: string = 'direct_haptic';
  static readonly KEY_NATIVE_TOUCH_HAPTIC: string = 'native_touch_haptic';
  static readonly KEY_KEYBOARD_WHEEL_HAPTIC: string = 'keyboard_wheel_haptic';
  static readonly KEY_UI_HAPTIC: string = 'ui_haptic';
  static readonly KEY_SHOW_SCROLL_WHEEL: string = 'show_scroll_wheel';
  static readonly KEY_SHOW_PAN_WHEEL: string = 'show_pan_wheel';
  static readonly KEY_THREE_FINGER_AUTO_IME: string = 'three_finger_auto_ime';
  static readonly KEY_TAP_TEXT_AUTO_IME: string = 'tap_text_auto_ime';

  readonly trackpadRipple: boolean;
  readonly trackpadHoldRing: boolean;
  readonly trackpadHaptic: HapticLevel;
  readonly directRipple: boolean;
  readonly directHoldRing: boolean;
  readonly directHaptic: HapticLevel;
  readonly nativeTouchHaptic: HapticLevel;
  readonly keyboardWheelHaptic: HapticLevel;
  readonly uiHaptic: HapticLevel;
  readonly showScrollWheel: boolean;
  readonly showPanWheel: boolean;
  readonly threeFingerAutoIme: boolean;
  readonly tapTextAutoIme: boolean;

  constructor(init?: FeedbackPrefsInit) {
    this.trackpadRipple = init !== undefined && init.trackpadRipple !== undefined ? init.trackpadRipple : true;
    this.trackpadHoldRing = init !== undefined && init.trackpadHoldRing !== undefined ? init.trackpadHoldRing : true;
    this.trackpadHaptic = init !== undefined && init.trackpadHaptic !== undefined ? init.trackpadHaptic : HapticLevel.MEDIUM;
    this.directRipple = init !== undefined && init.directRipple !== undefined ? init.directRipple : true;
    this.directHoldRing = init !== undefined && init.directHoldRing !== undefined ? init.directHoldRing : true;
    this.directHaptic = init !== undefined && init.directHaptic !== undefined ? init.directHaptic : HapticLevel.MEDIUM;
    this.nativeTouchHaptic = init !== undefined && init.nativeTouchHaptic !== undefined ? init.nativeTouchHaptic : HapticLevel.MEDIUM;
    this.keyboardWheelHaptic = init !== undefined && init.keyboardWheelHaptic !== undefined ? init.keyboardWheelHaptic : HapticLevel.MEDIUM;
    this.uiHaptic = init !== undefined && init.uiHaptic !== undefined ? init.uiHaptic : HapticLevel.MEDIUM;
    this.showScrollWheel = init !== undefined && init.showScrollWheel !== undefined ? init.showScrollWheel : true;
    this.showPanWheel = init !== undefined && init.showPanWheel !== undefined ? init.showPanWheel : true;
    this.threeFingerAutoIme = init !== undefined && init.threeFingerAutoIme !== undefined ? init.threeFingerAutoIme : true;
    this.tapTextAutoIme = init !== undefined && init.tapTextAutoIme !== undefined ? init.tapTextAutoIme : false;
  }

  copy(patch?: FeedbackPrefsInit): FeedbackPrefs {
    return new FeedbackPrefs({
      trackpadRipple: patch !== undefined && patch.trackpadRipple !== undefined ? patch.trackpadRipple : this.trackpadRipple,
      trackpadHoldRing: patch !== undefined && patch.trackpadHoldRing !== undefined ? patch.trackpadHoldRing : this.trackpadHoldRing,
      trackpadHaptic: patch !== undefined && patch.trackpadHaptic !== undefined ? patch.trackpadHaptic : this.trackpadHaptic,
      directRipple: patch !== undefined && patch.directRipple !== undefined ? patch.directRipple : this.directRipple,
      directHoldRing: patch !== undefined && patch.directHoldRing !== undefined ? patch.directHoldRing : this.directHoldRing,
      directHaptic: patch !== undefined && patch.directHaptic !== undefined ? patch.directHaptic : this.directHaptic,
      nativeTouchHaptic: patch !== undefined && patch.nativeTouchHaptic !== undefined ? patch.nativeTouchHaptic : this.nativeTouchHaptic,
      keyboardWheelHaptic: patch !== undefined && patch.keyboardWheelHaptic !== undefined ? patch.keyboardWheelHaptic : this.keyboardWheelHaptic,
      uiHaptic: patch !== undefined && patch.uiHaptic !== undefined ? patch.uiHaptic : this.uiHaptic,
      showScrollWheel: patch !== undefined && patch.showScrollWheel !== undefined ? patch.showScrollWheel : this.showScrollWheel,
      showPanWheel: patch !== undefined && patch.showPanWheel !== undefined ? patch.showPanWheel : this.showPanWheel,
      threeFingerAutoIme: patch !== undefined && patch.threeFingerAutoIme !== undefined ? patch.threeFingerAutoIme : this.threeFingerAutoIme,
      tapTextAutoIme: patch !== undefined && patch.tapTextAutoIme !== undefined ? patch.tapTextAutoIme : this.tapTextAutoIme,
    });
  }

  hasHoldCueWarning(): boolean {
    return (!this.trackpadHoldRing && this.trackpadHaptic === HapticLevel.OFF) ||
      (!this.directHoldRing && this.directHaptic === HapticLevel.OFF);
  }

  toPrefMap(): Map<string, string> {
    const map: Map<string, string> = new Map<string, string>();
    map.set(FeedbackPrefs.KEY_TRACKPAD_RIPPLE, String(this.trackpadRipple));
    map.set(FeedbackPrefs.KEY_TRACKPAD_HOLD_RING, String(this.trackpadHoldRing));
    map.set(FeedbackPrefs.KEY_TRACKPAD_HAPTIC, this.trackpadHaptic);
    map.set(FeedbackPrefs.KEY_DIRECT_RIPPLE, String(this.directRipple));
    map.set(FeedbackPrefs.KEY_DIRECT_HOLD_RING, String(this.directHoldRing));
    map.set(FeedbackPrefs.KEY_DIRECT_HAPTIC, this.directHaptic);
    map.set(FeedbackPrefs.KEY_NATIVE_TOUCH_HAPTIC, this.nativeTouchHaptic);
    map.set(FeedbackPrefs.KEY_KEYBOARD_WHEEL_HAPTIC, this.keyboardWheelHaptic);
    map.set(FeedbackPrefs.KEY_UI_HAPTIC, this.uiHaptic);
    map.set(FeedbackPrefs.KEY_SHOW_SCROLL_WHEEL, String(this.showScrollWheel));
    map.set(FeedbackPrefs.KEY_SHOW_PAN_WHEEL, String(this.showPanWheel));
    map.set(FeedbackPrefs.KEY_THREE_FINGER_AUTO_IME, String(this.threeFingerAutoIme));
    map.set(FeedbackPrefs.KEY_TAP_TEXT_AUTO_IME, String(this.tapTextAutoIme));
    return map;
  }

  static fromPrefReader(
    readBool: (key: string, defaultValue: boolean) => boolean,
    readString: (key: string) => string | null | undefined,
  ): FeedbackPrefs {
    return new FeedbackPrefs({
      trackpadRipple: readBool(FeedbackPrefs.KEY_TRACKPAD_RIPPLE, true),
      trackpadHoldRing: readBool(FeedbackPrefs.KEY_TRACKPAD_HOLD_RING, true),
      trackpadHaptic: hapticLevelFromPref(readString(FeedbackPrefs.KEY_TRACKPAD_HAPTIC)),
      directRipple: readBool(FeedbackPrefs.KEY_DIRECT_RIPPLE, true),
      directHoldRing: readBool(FeedbackPrefs.KEY_DIRECT_HOLD_RING, true),
      directHaptic: hapticLevelFromPref(readString(FeedbackPrefs.KEY_DIRECT_HAPTIC)),
      nativeTouchHaptic: hapticLevelFromPref(readString(FeedbackPrefs.KEY_NATIVE_TOUCH_HAPTIC)),
      keyboardWheelHaptic: hapticLevelFromPref(readString(FeedbackPrefs.KEY_KEYBOARD_WHEEL_HAPTIC)),
      uiHaptic: hapticLevelFromPref(readString(FeedbackPrefs.KEY_UI_HAPTIC)),
      showScrollWheel: readBool(FeedbackPrefs.KEY_SHOW_SCROLL_WHEEL, true),
      showPanWheel: readBool(FeedbackPrefs.KEY_SHOW_PAN_WHEEL, true),
      threeFingerAutoIme: readBool(FeedbackPrefs.KEY_THREE_FINGER_AUTO_IME, true),
      tapTextAutoIme: readBool(FeedbackPrefs.KEY_TAP_TEXT_AUTO_IME, false),
    });
  }

  static fromPrefMap(map: ReadonlyMap<string, string | null | undefined>): FeedbackPrefs {
    return FeedbackPrefs.fromPrefReader(
      (key: string, defaultValue: boolean): boolean => {
        const raw = map.get(key);
        if (raw === 'true') {
          return true;
        }
        if (raw === 'false') {
          return false;
        }
        return defaultValue;
      },
      (key: string): string | null | undefined => map.get(key),
    );
  }
}

/** Pure cursor geometry metadata; host pixel buffers live in .ets stores/caches. */
export interface CursorGlyph {
  readonly width: number;
  readonly height: number;
  readonly displayWidth: number;
  readonly displayHeight: number;
  readonly hotX: number;
  readonly hotY: number;
}

export enum SessionPhase {
  Idle = 'Idle',
  Connecting = 'Connecting',
  WaitingConsent = 'WaitingConsent',
  Connected = 'Connected',
  Paused = 'Paused',
  Disconnected = 'Disconnected',
  Error = 'Error',
}

/**
 * Back on the Hub leaves at once (cancelling a dial or the wait for the
 * computer's 允许) unless a live session would be cut off; that one asks for
 * a second Back.
 */
export function backLeavesAtOnce(phase: SessionPhase): boolean {
  return phase !== SessionPhase.Connected && phase !== SessionPhase.Paused;
}

export interface DeviceItemInit {
  id: string;
  shortId: string;
  name: string;
  form?: string;
  status: string;
  rttMs: number;
  path: string;
  onLan: boolean;
  remembered: boolean;
  hasSelfHostedRelay?: boolean;
  ask?: string;
  error: string;
}

@ObservedV2
export class DeviceItem {
  readonly id: string;
  readonly shortId: string;
  @Trace name: string;
  @Trace form: string;
  @Trace status: string;
  @Trace rttMs: number;
  @Trace path: string;
  @Trace onLan: boolean;
  @Trace remembered: boolean;
  @Trace hasSelfHostedRelay: boolean;
  @Trace ask: string;
  @Trace error: string;

  constructor(init: DeviceItemInit) {
    this.id = init.id;
    this.shortId = init.shortId;
    this.name = init.name;
    this.form = init.form !== undefined ? init.form : '';
    this.status = init.status;
    this.rttMs = init.rttMs;
    this.path = init.path;
    this.onLan = init.onLan;
    this.remembered = init.remembered;
    this.hasSelfHostedRelay = init.hasSelfHostedRelay !== undefined ? init.hasSelfHostedRelay : false;
    this.ask = init.ask !== undefined ? init.ask : 'none';
    this.error = init.error;
  }

  updateFrom(next: DeviceItem): void {
    this.name = next.name;
    this.form = next.form;
    this.status = next.status;
    this.rttMs = next.rttMs;
    this.path = next.path;
    this.onLan = next.onLan;
    this.remembered = next.remembered;
    this.hasSelfHostedRelay = next.hasSelfHostedRelay;
    this.ask = next.ask;
    this.error = next.error;
  }

  get isOnline(): boolean {
    return this.status === 'online';
  }

  get pathLabel(): string {
    switch (this.path) {
      case 'direct':
        return this.onLan ? '局域网直连' : '直连';
      case 'relay':
        return '自建中转';
      case 'public':
        return '正在尝试直连';
      default:
        return this.onLan ? '局域网' : '';
    }
  }
}

export const VDISP_KIND_NONE: number = 0;
export const VDISP_KIND_PERSISTENT: number = 1;
export const VDISP_KIND_TEMP: number = 2;
export const VDISP_KIND_AUTO: number = 3;

export const VDRIVER_NOT_INSTALLED: number = 0;
export const VDRIVER_INSTALLING: number = 1;
export const VDRIVER_INSTALLED: number = 2;
export const VDRIVER_FAILED: number = 3;

export const MAX_GAMEPAD_SLOTS: number = 4;
export const GDRIVER_UNKNOWN: number = -1;
export const GDRIVER_NOT_INSTALLED: number = 0;
export const GDRIVER_INSTALLING: number = 1;
export const GDRIVER_INSTALLED: number = 2;
export const GDRIVER_FAILED: number = 3;

export const GP_DPAD_UP: number = 0x0001;
export const GP_DPAD_DOWN: number = 0x0002;
export const GP_DPAD_LEFT: number = 0x0004;
export const GP_DPAD_RIGHT: number = 0x0008;
export const GP_START: number = 0x0010;
export const GP_BACK: number = 0x0020;
export const GP_LTHUMB: number = 0x0040;
export const GP_RTHUMB: number = 0x0080;
export const GP_LB: number = 0x0100;
export const GP_RB: number = 0x0200;
export const GP_GUIDE: number = 0x0400;
export const GP_A: number = 0x1000;
export const GP_B: number = 0x2000;
export const GP_X: number = 0x4000;
export const GP_Y: number = 0x8000;

export interface GamepadStateInit {
  slot?: number;
  activeMask?: number;
  buttons?: number;
  lt?: number;
  rt?: number;
  lx?: number;
  ly?: number;
  rx?: number;
  ry?: number;
}

export class GamepadState {
  readonly slot: number;
  readonly activeMask: number;
  readonly buttons: number;
  readonly lt: number;
  readonly rt: number;
  readonly lx: number;
  readonly ly: number;
  readonly rx: number;
  readonly ry: number;

  constructor(init?: GamepadStateInit) {
    this.slot = init !== undefined && init.slot !== undefined ? init.slot : 0;
    this.activeMask = init !== undefined && init.activeMask !== undefined ? init.activeMask : 0;
    this.buttons = init !== undefined && init.buttons !== undefined ? init.buttons : 0;
    this.lt = init !== undefined && init.lt !== undefined ? init.lt : 0;
    this.rt = init !== undefined && init.rt !== undefined ? init.rt : 0;
    this.lx = init !== undefined && init.lx !== undefined ? init.lx : 0;
    this.ly = init !== undefined && init.ly !== undefined ? init.ly : 0;
    this.rx = init !== undefined && init.rx !== undefined ? init.rx : 0;
    this.ry = init !== undefined && init.ry !== undefined ? init.ry : 0;
  }
}

export const HINT_NO_DISPLAY: number = 1;
export const HINT_RDP: number = 4;
export const HINT_MAC_PERMISSION: number = 5;
export const HINT_ELEVATED: number = 6;
export const MAX_VIRTUAL_DISPLAYS: number = 4;

export interface MonitorInfoInit {
  index: number;
  name: string;
  id?: string;
  x: number;
  y: number;
  width: number;
  height: number;
  primary: boolean;
  rotation: number;
  hz?: number;
  isVirtual?: boolean;
  kind?: number;
  slot?: number;
  dpiPercent?: number;
  dpiSteps?: number[];
}

export class MonitorInfo {
  readonly index: number;
  readonly name: string;
  readonly id: string;
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
  readonly primary: boolean;
  readonly rotation: number;
  readonly hz: number;
  readonly isVirtual: boolean;
  readonly kind: number;
  readonly slot: number;
  readonly dpiPercent: number;
  readonly dpiSteps: number[];

  constructor(init: MonitorInfoInit) {
    this.index = init.index;
    this.name = init.name;
    this.id = init.id !== undefined ? init.id : '';
    this.x = init.x;
    this.y = init.y;
    this.width = init.width;
    this.height = init.height;
    this.primary = init.primary;
    this.rotation = init.rotation;
    this.hz = init.hz !== undefined ? init.hz : 60;
    this.isVirtual = init.isVirtual !== undefined ? init.isVirtual : false;
    this.kind = init.kind !== undefined ? init.kind : VDISP_KIND_NONE;
    this.slot = init.slot !== undefined ? init.slot : 0;
    this.dpiPercent = init.dpiPercent !== undefined ? init.dpiPercent : 0;
    this.dpiSteps = init.dpiSteps !== undefined ? init.dpiSteps.slice() : [];
  }

  get scaleLabel(): string {
    return this.dpiPercent > 0 ? ` · ${this.dpiPercent}%` : '';
  }

  get kindLabel(): string {
    switch (this.kind) {
      case VDISP_KIND_PERSISTENT:
        return '常驻';
      case VDISP_KIND_TEMP:
        return '临时';
      case VDISP_KIND_AUTO:
        return '自动';
      default:
        return '';
    }
  }

  get shortRes(): string {
    const shortSide = Math.min(this.width, this.height);
    if (shortSide >= 2160) {
      return '4K';
    }
    if (shortSide > 0) {
      return `${shortSide}p`;
    }
    return '';
  }
}

export interface RunningWindowItemInit {
  hwnd: number;
  id: string;
  appKey: string;
  appName: string;
  title: string;
  monitor?: number;
  minimized?: boolean;
  rx?: number;
  ry?: number;
  rw?: number;
  rh?: number;
}

export class RunningWindowItem {
  readonly hwnd: number;
  readonly id: string;
  readonly appKey: string;
  readonly appName: string;
  readonly title: string;
  readonly monitor: number;
  readonly minimized: boolean;
  readonly rx: number;
  readonly ry: number;
  readonly rw: number;
  readonly rh: number;

  constructor(init: RunningWindowItemInit) {
    this.hwnd = init.hwnd;
    this.id = init.id;
    this.appKey = init.appKey;
    this.appName = init.appName;
    this.title = init.title;
    this.monitor = init.monitor !== undefined ? init.monitor : 0;
    this.minimized = init.minimized !== undefined ? init.minimized : false;
    this.rx = init.rx !== undefined ? init.rx : 0;
    this.ry = init.ry !== undefined ? init.ry : 0;
    this.rw = init.rw !== undefined ? init.rw : 0;
    this.rh = init.rh !== undefined ? init.rh : 0;
  }

  get hasBounds(): boolean {
    return this.rw > 0.02 && this.rh > 0.02;
  }
}

/**
 * Window cards keep their places while the hub is open: a tap brings the window
 * to the front on the PC, whose list then puts it first, and the card would move
 * away from under a slow second tap. New windows go first, closed ones drop out;
 * the PC's order comes back the next time the hub opens.
 */
export function keepCardOrder(shown: ReadonlyArray<number>, windows: ReadonlyArray<RunningWindowItem>): RunningWindowItem[] {
  const place: Map<number, number> = new Map<number, number>();
  for (let i = 0; i < shown.length; i++) {
    place.set(shown[i], i);
  }
  const known: RunningWindowItem[] = [];
  const fresh: RunningWindowItem[] = [];
  for (let i = 0; i < windows.length; i++) {
    const win = windows[i];
    if (place.has(win.hwnd)) {
      known.push(win);
    } else {
      fresh.push(win);
    }
  }
  known.sort((a: RunningWindowItem, b: RunningWindowItem): number => {
    const pa = place.get(a.hwnd);
    const pb = place.get(b.hwnd);
    return (pa !== undefined ? pa : 0) - (pb !== undefined ? pb : 0);
  });
  return fresh.concat(known);
}

export interface StreamMetaInit {
  width?: number;
  height?: number;
  encoder?: string;
  fps?: number;
  maxKbps?: number;
}

export class StreamMeta {
  readonly width: number;
  readonly height: number;
  readonly encoder: string;
  readonly fps: number;
  readonly maxKbps: number;

  constructor(init?: StreamMetaInit) {
    this.width = init !== undefined && init.width !== undefined ? init.width : 1920;
    this.height = init !== undefined && init.height !== undefined ? init.height : 1080;
    this.encoder = init !== undefined && init.encoder !== undefined ? init.encoder : '';
    this.fps = init !== undefined && init.fps !== undefined ? init.fps : 60;
    this.maxKbps = init !== undefined && init.maxKbps !== undefined ? init.maxKbps : 20_000;
  }
}

export interface LiveStatsInit {
  fps?: number;
  kbps?: number;
  rttMs?: number;
  pathKind?: string;
}

export class LiveStats {
  readonly fps: number;
  readonly kbps: number;
  readonly rttMs: number;
  readonly pathKind: string;

  constructor(init?: LiveStatsInit) {
    this.fps = init !== undefined && init.fps !== undefined ? init.fps : 0;
    this.kbps = init !== undefined && init.kbps !== undefined ? init.kbps : 0;
    this.rttMs = init !== undefined && init.rttMs !== undefined ? init.rttMs : 0;
    this.pathKind = init !== undefined && init.pathKind !== undefined ? init.pathKind : '';
  }
}

export interface HostCursorInit {
  visible?: boolean;
  normX?: number;
  normY?: number;
}

/** Where the computer's own cursor is (stream-normalized); kept out of RcUiState since it moves at up to 60 Hz. */
export class HostCursor {
  readonly visible: boolean;
  readonly normX: number;
  readonly normY: number;

  constructor(init?: HostCursorInit) {
    this.visible = init !== undefined && init.visible !== undefined ? init.visible : false;
    this.normX = init !== undefined && init.normX !== undefined ? init.normX : 0.5;
    this.normY = init !== undefined && init.normY !== undefined ? init.normY : 0.5;
  }

  static fromRaw(visible: boolean, x: number, y: number): HostCursor {
    return new HostCursor({
      visible,
      normX: clampInt(x, 0, 65535) / 65535,
      normY: clampInt(y, 0, 65535) / 65535,
    });
  }
}

export interface QualityPrefsInit {
  resPreset?: number;
  fpsPreset?: number;
  mbpsPreset?: number;
  yuv444?: boolean;
  relayOnly?: boolean;
  showStatsHud?: boolean;
}

export class QualityPrefs {
  /** 0 = 自动适配屏幕, 1 = 原生(显示器原分辨率), 1440 / 1080 / 720 = 限制短边 */
  readonly resPreset: number;
  /** 0 = 自动, 30 / 60 / 90 / 120 / 144 */
  readonly fpsPreset: number;
  /** 码率上限：0 = 自动, 2 / 5 / 10 / 20 / 40 / 80 Mbps */
  readonly mbpsPreset: number;
  /** false = 省流模式 (4:2:0), true = 文字清晰 (4:4:4) */
  readonly yuv444: boolean;
  /** false = 自动(优先直连), true = 只走自建中转 */
  readonly relayOnly: boolean;
  /** 全屏界面常驻显示实时帧率与延迟角标 */
  readonly showStatsHud: boolean;

  constructor(init?: QualityPrefsInit) {
    this.resPreset = init !== undefined && init.resPreset !== undefined ? init.resPreset : 0;
    this.fpsPreset = init !== undefined && init.fpsPreset !== undefined ? init.fpsPreset : 0;
    this.mbpsPreset = init !== undefined && init.mbpsPreset !== undefined ? init.mbpsPreset : 0;
    this.yuv444 = init !== undefined && init.yuv444 !== undefined ? init.yuv444 : false;
    this.relayOnly = init !== undefined && init.relayOnly !== undefined ? init.relayOnly : false;
    this.showStatsHud = init !== undefined && init.showStatsHud !== undefined ? init.showStatsHud : false;
  }
}

export interface AudioStateInit {
  enabled?: boolean;
  volume?: number;
  lastNonzeroVol?: number;
  channels?: number;
  lossless?: boolean;
  activeRateHz?: number;
  hostVolume?: number;
  hostLastNonzeroVol?: number;
}

export class AudioState {
  readonly enabled: boolean;
  readonly volume: number;
  readonly lastNonzeroVol: number;
  readonly channels: number;
  readonly lossless: boolean;
  readonly activeRateHz: number;
  readonly hostVolume: number;
  readonly hostLastNonzeroVol: number;

  constructor(init?: AudioStateInit) {
    this.enabled = init !== undefined && init.enabled !== undefined ? init.enabled : true;
    this.volume = init !== undefined && init.volume !== undefined ? init.volume : 100;
    this.lastNonzeroVol = init !== undefined && init.lastNonzeroVol !== undefined ? init.lastNonzeroVol : 100;
    this.channels = init !== undefined && init.channels !== undefined ? init.channels : 2;
    this.lossless = init !== undefined && init.lossless !== undefined ? init.lossless : false;
    this.activeRateHz = init !== undefined && init.activeRateHz !== undefined ? init.activeRateHz : 48_000;
    this.hostVolume = init !== undefined && init.hostVolume !== undefined ? init.hostVolume : 100;
    this.hostLastNonzeroVol = init !== undefined && init.hostLastNonzeroVol !== undefined ? init.hostLastNonzeroVol : 100;
  }

  get displayVolume(): number {
    return this.enabled ? clampInt(this.volume, 0, 100) : 0;
  }

  get displayHostVolume(): number {
    return clampInt(this.hostVolume, 0, 100);
  }

  get statusSummary(): string {
    const hostMuted = this.displayHostVolume === 0;
    if (!this.enabled || this.volume <= 0) {
      return hostMuted ? '未传回本机 · 对方已静音' : '未传回本机';
    }
    const parts: string[] = [];
    parts.push(this.lossless ? '无损 PCM' : 'Opus');
    parts.push(this.channels === 1 ? '单声道' : '立体声');
    if (this.activeRateHz > 0) {
      const rateText = this.activeRateHz % 1000 === 0
        ? `${this.activeRateHz / 1000} kHz`
        : `${(this.activeRateHz / 1000).toFixed(1)} kHz`;
      parts.push(rateText);
    }
    if (hostMuted) {
      parts.push('对方已静音');
    }
    return parts.join(' · ');
  }
}

export interface VdisplayPrefInit {
  lastDisplayId?: string;
  hasAuto?: boolean;
  autoMode?: boolean;
  customW?: number;
  customH?: number;
  customHz?: number;
  autoPrivacy?: boolean;
  privacyOverlay?: boolean;
  lockOnDisconnect?: boolean;
  rememberMonitorDpi?: boolean;
  monitorDpi?: ReadonlyMap<string, number>;
}

export class VdisplayPref {
  readonly lastDisplayId: string;
  readonly hasAuto: boolean;
  readonly autoMode: boolean;
  readonly customW: number;
  readonly customH: number;
  readonly customHz: number;
  readonly autoPrivacy: boolean;
  readonly privacyOverlay: boolean;
  readonly lockOnDisconnect: boolean;
  readonly rememberMonitorDpi: boolean;
  readonly monitorDpi: Map<string, number>;

  constructor(init?: VdisplayPrefInit) {
    this.lastDisplayId = init !== undefined && init.lastDisplayId !== undefined ? init.lastDisplayId : '';
    this.hasAuto = init !== undefined && init.hasAuto !== undefined ? init.hasAuto : false;
    this.autoMode = init !== undefined && init.autoMode !== undefined ? init.autoMode : true;
    this.customW = init !== undefined && init.customW !== undefined ? init.customW : 1920;
    this.customH = init !== undefined && init.customH !== undefined ? init.customH : 1080;
    this.customHz = init !== undefined && init.customHz !== undefined ? init.customHz : 60;
    this.autoPrivacy = init !== undefined && init.autoPrivacy !== undefined ? init.autoPrivacy : false;
    this.privacyOverlay = init !== undefined && init.privacyOverlay !== undefined ? init.privacyOverlay : true;
    this.lockOnDisconnect = init !== undefined && init.lockOnDisconnect !== undefined ? init.lockOnDisconnect : false;
    this.rememberMonitorDpi = init !== undefined && init.rememberMonitorDpi !== undefined ? init.rememberMonitorDpi : false;
    this.monitorDpi = init !== undefined && init.monitorDpi !== undefined
      ? new Map<string, number>(init.monitorDpi)
      : new Map<string, number>();
  }
}

export interface PhoneDisplaySpecInit {
  width?: number;
  height?: number;
  hz?: number;
}

export class PhoneDisplaySpec {
  readonly width: number;
  readonly height: number;
  readonly hz: number;

  constructor(init?: PhoneDisplaySpecInit) {
    this.width = init !== undefined && init.width !== undefined ? init.width : 1920;
    this.height = init !== undefined && init.height !== undefined ? init.height : 1080;
    this.hz = init !== undefined && init.hz !== undefined ? init.hz : 60;
  }
}

export function normalizePhoneDisplaySpec(screenW: number, screenH: number, screenHz: number): PhoneDisplaySpec {
  const longSide = Math.max(screenW, screenH);
  const shortSide = Math.min(screenW, screenH);
  let w: number;
  let h: number;
  if (longSide >= 640 && shortSide >= 480) {
    w = clampInt(longSide, 1280, 3840) & ~1;
    h = clampInt(shortSide, 720, 2160) & ~1;
  } else {
    w = 1920;
    h = 1080;
  }
  const hz = screenHz >= 60 ? clampInt(screenHz, 60, 240) : 60;
  return new PhoneDisplaySpec({ width: w, height: h, hz });
}

/** The host's rule (`vdisplay::validate_spec`): long side 1280–3840, short side 720–2160, either orientation. */
export function vdisplaySpecValid(width: number, height: number, hz: number): boolean {
  const longSide = Math.max(width, height);
  const shortSide = Math.min(width, height);
  return longSide >= 1280 && longSide <= 3840 &&
    shortSide >= 720 && shortSide <= 2160 &&
    hz >= 60 && hz <= 240;
}

export interface PasteFeedback {
  readonly ok: boolean;
  readonly message: string;
}

export enum NetworkCheckLevel {
  Ok = 'Ok',
  Info = 'Info',
  Warn = 'Warn',
  Error = 'Error',
}

export interface NetworkCheckItem {
  readonly id: string;
  readonly level: NetworkCheckLevel;
  readonly title: string;
  readonly value: string;
  readonly detail: string;
}

export interface NetworkCheckReport {
  readonly ok: boolean;
  readonly level: NetworkCheckLevel;
  readonly summary: string;
  readonly elapsedMs: number;
  readonly checks: NetworkCheckItem[];
  readonly plainText: string;
}

export interface NetworkCheckPhaseIdle {
  readonly kind: 'idle';
}

export interface NetworkCheckPhaseRunning {
  readonly kind: 'running';
}

export interface NetworkCheckPhaseDone {
  readonly kind: 'done';
  readonly report: NetworkCheckReport;
}

export interface NetworkCheckPhaseFailed {
  readonly kind: 'failed';
  readonly message: string;
}

export type NetworkCheckPhase =
  | NetworkCheckPhaseIdle
  | NetworkCheckPhaseRunning
  | NetworkCheckPhaseDone
  | NetworkCheckPhaseFailed;

export const NETWORK_CHECK_IDLE: NetworkCheckPhaseIdle = { kind: 'idle' };
export const NETWORK_CHECK_RUNNING: NetworkCheckPhaseRunning = { kind: 'running' };

/** One self-hosted relay; `primary` marks the one set as 首选. */
export interface OwnRelay {
  readonly url: string;
  readonly host: string;
  readonly primary: boolean;
}

export interface UnlockVaultMeta {
  readonly isPin: boolean;
  readonly auto: boolean;
}

export interface CursorVisualStateInit {
  cursorGlyphs?: ReadonlyMap<number, CursorGlyph>;
  currentCursorId?: number;
  cursorVisible?: boolean;
  cursorHiddenSeq?: number;
  cursorMetaKind?: number;
  arrowGlyph?: CursorGlyph | null;
}

export class CursorVisualState {
  readonly cursorGlyphs: Map<number, CursorGlyph>;
  readonly currentCursorId: number;
  readonly cursorVisible: boolean;
  readonly cursorHiddenSeq: number;
  /** 0 other/custom, 1 interactive/hand/resize, 2 text ibeam, 3 standard arrow */
  readonly cursorMetaKind: number;
  readonly arrowGlyph: CursorGlyph | null;

  constructor(init?: CursorVisualStateInit) {
    this.cursorGlyphs = init !== undefined && init.cursorGlyphs !== undefined
      ? new Map<number, CursorGlyph>(init.cursorGlyphs)
      : new Map<number, CursorGlyph>();
    this.currentCursorId = init !== undefined && init.currentCursorId !== undefined ? init.currentCursorId : 0;
    this.cursorVisible = init !== undefined && init.cursorVisible !== undefined ? init.cursorVisible : true;
    this.cursorHiddenSeq = init !== undefined && init.cursorHiddenSeq !== undefined ? init.cursorHiddenSeq : 0;
    this.cursorMetaKind = init !== undefined && init.cursorMetaKind !== undefined ? init.cursorMetaKind : 0;
    this.arrowGlyph = init !== undefined && init.arrowGlyph !== undefined ? init.arrowGlyph : null;
  }
}

export class EasyTierRoom {
  readonly name: string;
  readonly password: string;
  readonly peers: string[];

  constructor(name: string, password: string, peers: string[]) {
    this.name = name;
    this.password = password;
    this.peers = peers.slice();
  }

  toString(): string {
    return 'EasyTierRoom(redacted)';
  }
}

export enum EasyTierOp {
  Idle = 'Idle',
  Installing = 'Installing',
  Uninstalling = 'Uninstalling',
}

export interface EasyTierStateInit {
  installed?: boolean;
  enabled?: boolean;
  op?: EasyTierOp;
  room?: EasyTierRoom | null;
  error?: string | null;
}

export class EasyTierState {
  readonly installed: boolean;
  readonly enabled: boolean;
  readonly op: EasyTierOp;
  readonly room: EasyTierRoom | null;
  readonly error: string | null;

  constructor(init?: EasyTierStateInit) {
    this.installed = init !== undefined && init.installed !== undefined ? init.installed : false;
    this.enabled = init !== undefined && init.enabled !== undefined ? init.enabled : false;
    this.op = init !== undefined && init.op !== undefined ? init.op : EasyTierOp.Idle;
    this.room = init !== undefined && init.room !== undefined ? init.room : null;
    this.error = init !== undefined && init.error !== undefined ? init.error : null;
  }

  get busy(): boolean {
    return this.op !== EasyTierOp.Idle;
  }
}

export interface RcUiStateInit {
  easyTier?: EasyTierState;
  layer?: AppLayer;
  localDeviceId?: string;
  ownRelayCount?: number;
  ownRelays?: OwnRelay[];
  activeDevice?: DeviceItem | null;
  sessionPhase?: SessionPhase;
  sessionMessage?: string;
  streamMeta?: StreamMeta;
  quality?: QualityPrefs;
  audio?: AudioState;
  monitors?: MonitorInfo[];
  currentMonitorIndex?: number;
  windows?: RunningWindowItem[];
  activeWindow?: RunningWindowItem | null;
  vdriverStatus?: number;
  vdriverError?: string;
  vdisplayError?: string | null;
  gamepadDriverStatus?: number;
  gamepadDriverError?: string;
  gamepadDriverBannerDismissed?: boolean;
  virtualGamepadOpen?: boolean;
  virtualKbmOpen?: boolean;
  virtualKbmActiveProfileId?: string;
  virtualKbmRiskNoticeAcknowledged?: boolean;
  physicalGamepadCount?: number;
  privacyScreen?: boolean;
  privacyPhysical?: boolean;
  privacyAllowed?: boolean;
  privacyNotice?: string;
  pendingPrivacy?: boolean | null;
  remoteLocked?: boolean;
  remoteCanUnlock?: boolean;
  unlockVaultMeta?: ReadonlyMap<string, UnlockVaultMeta>;
  vdisplayPref?: VdisplayPref;
  sessionMonitorDpi?: ReadonlyMap<string, number>;
  phoneSpec?: PhoneDisplaySpec;
  createDisplayOpen?: boolean;
  createDisplayForNoDisplay?: boolean;
  noDisplayDismissed?: boolean;
  hintCode?: number;
  hintMessage?: string;
  pasteFeedback?: PasteFeedback | null;
  pasteBusy?: boolean;
  hasFirstFrame?: boolean;
  touchMode?: TouchMode;
  nativeMultiTouch?: boolean;
  hostSupportsMultiTouch?: boolean;
  hostMac?: boolean;
  fullscreenOrientation?: FullscreenOrientation;
  remoteRelativeMouse?: boolean;
  toastMessage?: string | null;
  initError?: string | null;
  customName?: string;
  modelName?: string;
  themeMode?: ThemeMode;
  appLanguage?: AppLanguage;
  feedbackPrefs?: FeedbackPrefs;
  networkCheck?: NetworkCheckPhase;
  proxyVpnActive?: boolean;
}

export class RcUiState {
  readonly easyTier: EasyTierState;
  readonly layer: AppLayer;
  readonly localDeviceId: string;
  readonly ownRelayCount: number;
  readonly ownRelays: OwnRelay[];
  readonly activeDevice: DeviceItem | null;
  readonly sessionPhase: SessionPhase;
  readonly sessionMessage: string;
  readonly streamMeta: StreamMeta;
  readonly quality: QualityPrefs;
  readonly audio: AudioState;
  readonly monitors: MonitorInfo[];
  readonly currentMonitorIndex: number;
  readonly windows: RunningWindowItem[];
  readonly activeWindow: RunningWindowItem | null;
  readonly vdriverStatus: number;
  readonly vdriverError: string;
  readonly vdisplayError: string | null;
  readonly gamepadDriverStatus: number;
  readonly gamepadDriverError: string;
  readonly gamepadDriverBannerDismissed: boolean;
  readonly virtualGamepadOpen: boolean;
  readonly virtualKbmOpen: boolean;
  readonly virtualKbmActiveProfileId: string;
  readonly virtualKbmRiskNoticeAcknowledged: boolean;
  readonly physicalGamepadCount: number;
  readonly privacyScreen: boolean;
  readonly privacyPhysical: boolean;
  readonly privacyAllowed: boolean;
  readonly privacyNotice: string;
  readonly pendingPrivacy: boolean | null;
  readonly remoteLocked: boolean;
  readonly remoteCanUnlock: boolean;
  readonly unlockVaultMeta: Map<string, UnlockVaultMeta>;
  readonly vdisplayPref: VdisplayPref;
  readonly sessionMonitorDpi: Map<string, number>;
  readonly phoneSpec: PhoneDisplaySpec;
  readonly createDisplayOpen: boolean;
  readonly createDisplayForNoDisplay: boolean;
  readonly noDisplayDismissed: boolean;
  readonly hintCode: number;
  readonly hintMessage: string;
  readonly pasteFeedback: PasteFeedback | null;
  readonly pasteBusy: boolean;
  readonly hasFirstFrame: boolean;
  readonly touchMode: TouchMode;
  readonly nativeMultiTouch: boolean;
  readonly hostSupportsMultiTouch: boolean;
  /** The host is a Mac (`Streaming::host_mac`): Mac keyboard, shortcuts and controls; no virtual displays. */
  readonly hostMac: boolean;
  readonly fullscreenOrientation: FullscreenOrientation;
  readonly remoteRelativeMouse: boolean;
  readonly toastMessage: string | null;
  readonly initError: string | null;
  /** Name computers see; empty customName means the phone model (modelName). */
  readonly customName: string;
  readonly modelName: string;
  readonly themeMode: ThemeMode;
  readonly appLanguage: AppLanguage;
  readonly feedbackPrefs: FeedbackPrefs;
  readonly networkCheck: NetworkCheckPhase;
  /** Active default-route VPN detected (excludes subnet-only virtual LANs like EasyTier/Tailscale). */
  readonly proxyVpnActive: boolean;

  constructor(init?: RcUiStateInit) {
    this.easyTier = init !== undefined && init.easyTier !== undefined ? init.easyTier : new EasyTierState();
    this.layer = init !== undefined && init.layer !== undefined ? init.layer : AppLayer.Devices;
    this.localDeviceId = init !== undefined && init.localDeviceId !== undefined ? init.localDeviceId : '';
    this.ownRelayCount = init !== undefined && init.ownRelayCount !== undefined ? init.ownRelayCount : 0;
    this.ownRelays = init !== undefined && init.ownRelays !== undefined ? init.ownRelays.slice() : [];
    this.activeDevice = init !== undefined && init.activeDevice !== undefined ? init.activeDevice : null;
    this.sessionPhase = init !== undefined && init.sessionPhase !== undefined ? init.sessionPhase : SessionPhase.Idle;
    this.sessionMessage = init !== undefined && init.sessionMessage !== undefined ? init.sessionMessage : '';
    this.streamMeta = init !== undefined && init.streamMeta !== undefined ? init.streamMeta : new StreamMeta();
    this.quality = init !== undefined && init.quality !== undefined ? init.quality : new QualityPrefs();
    this.audio = init !== undefined && init.audio !== undefined ? init.audio : new AudioState();
    this.monitors = init !== undefined && init.monitors !== undefined ? init.monitors.slice() : [];
    this.currentMonitorIndex = init !== undefined && init.currentMonitorIndex !== undefined ? init.currentMonitorIndex : 0;
    this.windows = init !== undefined && init.windows !== undefined ? init.windows.slice() : [];
    this.activeWindow = init !== undefined && init.activeWindow !== undefined ? init.activeWindow : null;
    this.vdriverStatus = init !== undefined && init.vdriverStatus !== undefined ? init.vdriverStatus : VDRIVER_NOT_INSTALLED;
    this.vdriverError = init !== undefined && init.vdriverError !== undefined ? init.vdriverError : '';
    this.vdisplayError = init !== undefined && init.vdisplayError !== undefined ? init.vdisplayError : null;
    this.gamepadDriverStatus = init !== undefined && init.gamepadDriverStatus !== undefined ? init.gamepadDriverStatus : GDRIVER_UNKNOWN;
    this.gamepadDriverError = init !== undefined && init.gamepadDriverError !== undefined ? init.gamepadDriverError : '';
    this.gamepadDriverBannerDismissed = init !== undefined && init.gamepadDriverBannerDismissed !== undefined ? init.gamepadDriverBannerDismissed : false;
    this.virtualGamepadOpen = init !== undefined && init.virtualGamepadOpen !== undefined ? init.virtualGamepadOpen : false;
    this.virtualKbmOpen = init !== undefined && init.virtualKbmOpen !== undefined ? init.virtualKbmOpen : false;
    this.virtualKbmActiveProfileId = init !== undefined && init.virtualKbmActiveProfileId !== undefined ? init.virtualKbmActiveProfileId : KBM_DEFAULT_PROFILE_ID;
    this.virtualKbmRiskNoticeAcknowledged = init !== undefined && init.virtualKbmRiskNoticeAcknowledged !== undefined ? init.virtualKbmRiskNoticeAcknowledged : false;
    this.physicalGamepadCount = init !== undefined && init.physicalGamepadCount !== undefined ? init.physicalGamepadCount : 0;
    this.privacyScreen = init !== undefined && init.privacyScreen !== undefined ? init.privacyScreen : false;
    this.privacyPhysical = init !== undefined && init.privacyPhysical !== undefined ? init.privacyPhysical : false;
    this.privacyAllowed = init !== undefined && init.privacyAllowed !== undefined ? init.privacyAllowed : false;
    this.privacyNotice = init !== undefined && init.privacyNotice !== undefined ? init.privacyNotice : '';
    this.pendingPrivacy = init !== undefined && init.pendingPrivacy !== undefined ? init.pendingPrivacy : null;
    this.remoteLocked = init !== undefined && init.remoteLocked !== undefined ? init.remoteLocked : false;
    this.remoteCanUnlock = init !== undefined && init.remoteCanUnlock !== undefined ? init.remoteCanUnlock : false;
    this.unlockVaultMeta = init !== undefined && init.unlockVaultMeta !== undefined
      ? new Map<string, UnlockVaultMeta>(init.unlockVaultMeta)
      : new Map<string, UnlockVaultMeta>();
    this.vdisplayPref = init !== undefined && init.vdisplayPref !== undefined ? init.vdisplayPref : new VdisplayPref();
    this.sessionMonitorDpi = init !== undefined && init.sessionMonitorDpi !== undefined
      ? new Map<string, number>(init.sessionMonitorDpi)
      : new Map<string, number>();
    this.phoneSpec = init !== undefined && init.phoneSpec !== undefined ? init.phoneSpec : new PhoneDisplaySpec();
    this.createDisplayOpen = init !== undefined && init.createDisplayOpen !== undefined ? init.createDisplayOpen : false;
    this.createDisplayForNoDisplay = init !== undefined && init.createDisplayForNoDisplay !== undefined ? init.createDisplayForNoDisplay : false;
    this.noDisplayDismissed = init !== undefined && init.noDisplayDismissed !== undefined ? init.noDisplayDismissed : false;
    this.hintCode = init !== undefined && init.hintCode !== undefined ? init.hintCode : 0;
    this.hintMessage = init !== undefined && init.hintMessage !== undefined ? init.hintMessage : '';
    this.pasteFeedback = init !== undefined && init.pasteFeedback !== undefined ? init.pasteFeedback : null;
    this.pasteBusy = init !== undefined && init.pasteBusy !== undefined ? init.pasteBusy : false;
    this.hasFirstFrame = init !== undefined && init.hasFirstFrame !== undefined ? init.hasFirstFrame : false;
    this.touchMode = init !== undefined && init.touchMode !== undefined ? init.touchMode : TouchMode.Trackpad;
    this.nativeMultiTouch = init !== undefined && init.nativeMultiTouch !== undefined ? init.nativeMultiTouch : false;
    this.hostSupportsMultiTouch = init !== undefined && init.hostSupportsMultiTouch !== undefined ? init.hostSupportsMultiTouch : false;
    this.hostMac = init !== undefined && init.hostMac !== undefined ? init.hostMac : false;
    this.fullscreenOrientation = init !== undefined && init.fullscreenOrientation !== undefined ? init.fullscreenOrientation : FullscreenOrientation.Auto;
    this.remoteRelativeMouse = init !== undefined && init.remoteRelativeMouse !== undefined ? init.remoteRelativeMouse : false;
    this.toastMessage = init !== undefined && init.toastMessage !== undefined ? init.toastMessage : null;
    this.initError = init !== undefined && init.initError !== undefined ? init.initError : null;
    this.customName = init !== undefined && init.customName !== undefined ? init.customName : '';
    this.modelName = init !== undefined && init.modelName !== undefined ? init.modelName : '';
    this.themeMode = init !== undefined && init.themeMode !== undefined ? init.themeMode : ThemeMode.System;
    this.appLanguage = init !== undefined && init.appLanguage !== undefined ? init.appLanguage : AppLanguage.System;
    this.feedbackPrefs = init !== undefined && init.feedbackPrefs !== undefined ? init.feedbackPrefs : new FeedbackPrefs();
    this.networkCheck = init !== undefined && init.networkCheck !== undefined ? init.networkCheck : NETWORK_CHECK_IDLE;
    this.proxyVpnActive = init !== undefined && init.proxyVpnActive !== undefined ? init.proxyVpnActive : false;
  }

  get dpiMonitor(): MonitorInfo | null {
    if (this.sessionPhase !== SessionPhase.Connected) {
      return null;
    }
    if (this.currentMonitorIndex < 0 || this.currentMonitorIndex >= this.monitors.length) {
      return null;
    }
    const mon = this.monitors[this.currentMonitorIndex];
    return mon.id.length > 0 && mon.dpiSteps.length > 0 ? mon : null;
  }

  copy(patch?: RcUiStateInit): RcUiState {
    return new RcUiState({
      easyTier: patch !== undefined && patch.easyTier !== undefined ? patch.easyTier : this.easyTier,
      layer: patch !== undefined && patch.layer !== undefined ? patch.layer : this.layer,
      localDeviceId: patch !== undefined && patch.localDeviceId !== undefined ? patch.localDeviceId : this.localDeviceId,
      ownRelayCount: patch !== undefined && patch.ownRelayCount !== undefined ? patch.ownRelayCount : this.ownRelayCount,
      ownRelays: patch !== undefined && patch.ownRelays !== undefined ? patch.ownRelays : this.ownRelays,
      activeDevice: patch !== undefined && patch.activeDevice !== undefined ? patch.activeDevice : this.activeDevice,
      sessionPhase: patch !== undefined && patch.sessionPhase !== undefined ? patch.sessionPhase : this.sessionPhase,
      sessionMessage: patch !== undefined && patch.sessionMessage !== undefined ? patch.sessionMessage : this.sessionMessage,
      streamMeta: patch !== undefined && patch.streamMeta !== undefined ? patch.streamMeta : this.streamMeta,
      quality: patch !== undefined && patch.quality !== undefined ? patch.quality : this.quality,
      audio: patch !== undefined && patch.audio !== undefined ? patch.audio : this.audio,
      monitors: patch !== undefined && patch.monitors !== undefined ? patch.monitors : this.monitors,
      currentMonitorIndex: patch !== undefined && patch.currentMonitorIndex !== undefined ? patch.currentMonitorIndex : this.currentMonitorIndex,
      windows: patch !== undefined && patch.windows !== undefined ? patch.windows : this.windows,
      activeWindow: patch !== undefined && patch.activeWindow !== undefined ? patch.activeWindow : this.activeWindow,
      vdriverStatus: patch !== undefined && patch.vdriverStatus !== undefined ? patch.vdriverStatus : this.vdriverStatus,
      vdriverError: patch !== undefined && patch.vdriverError !== undefined ? patch.vdriverError : this.vdriverError,
      vdisplayError: patch !== undefined && patch.vdisplayError !== undefined ? patch.vdisplayError : this.vdisplayError,
      gamepadDriverStatus: patch !== undefined && patch.gamepadDriverStatus !== undefined ? patch.gamepadDriverStatus : this.gamepadDriverStatus,
      gamepadDriverError: patch !== undefined && patch.gamepadDriverError !== undefined ? patch.gamepadDriverError : this.gamepadDriverError,
      gamepadDriverBannerDismissed: patch !== undefined && patch.gamepadDriverBannerDismissed !== undefined ? patch.gamepadDriverBannerDismissed : this.gamepadDriverBannerDismissed,
      virtualGamepadOpen: patch !== undefined && patch.virtualGamepadOpen !== undefined ? patch.virtualGamepadOpen : this.virtualGamepadOpen,
      virtualKbmOpen: patch !== undefined && patch.virtualKbmOpen !== undefined ? patch.virtualKbmOpen : this.virtualKbmOpen,
      virtualKbmActiveProfileId: patch !== undefined && patch.virtualKbmActiveProfileId !== undefined ? patch.virtualKbmActiveProfileId : this.virtualKbmActiveProfileId,
      virtualKbmRiskNoticeAcknowledged: patch !== undefined && patch.virtualKbmRiskNoticeAcknowledged !== undefined ? patch.virtualKbmRiskNoticeAcknowledged : this.virtualKbmRiskNoticeAcknowledged,
      physicalGamepadCount: patch !== undefined && patch.physicalGamepadCount !== undefined ? patch.physicalGamepadCount : this.physicalGamepadCount,
      privacyScreen: patch !== undefined && patch.privacyScreen !== undefined ? patch.privacyScreen : this.privacyScreen,
      privacyPhysical: patch !== undefined && patch.privacyPhysical !== undefined ? patch.privacyPhysical : this.privacyPhysical,
      privacyAllowed: patch !== undefined && patch.privacyAllowed !== undefined ? patch.privacyAllowed : this.privacyAllowed,
      privacyNotice: patch !== undefined && patch.privacyNotice !== undefined ? patch.privacyNotice : this.privacyNotice,
      pendingPrivacy: patch !== undefined && patch.pendingPrivacy !== undefined ? patch.pendingPrivacy : this.pendingPrivacy,
      remoteLocked: patch !== undefined && patch.remoteLocked !== undefined ? patch.remoteLocked : this.remoteLocked,
      remoteCanUnlock: patch !== undefined && patch.remoteCanUnlock !== undefined ? patch.remoteCanUnlock : this.remoteCanUnlock,
      unlockVaultMeta: patch !== undefined && patch.unlockVaultMeta !== undefined ? patch.unlockVaultMeta : this.unlockVaultMeta,
      vdisplayPref: patch !== undefined && patch.vdisplayPref !== undefined ? patch.vdisplayPref : this.vdisplayPref,
      sessionMonitorDpi: patch !== undefined && patch.sessionMonitorDpi !== undefined ? patch.sessionMonitorDpi : this.sessionMonitorDpi,
      phoneSpec: patch !== undefined && patch.phoneSpec !== undefined ? patch.phoneSpec : this.phoneSpec,
      createDisplayOpen: patch !== undefined && patch.createDisplayOpen !== undefined ? patch.createDisplayOpen : this.createDisplayOpen,
      createDisplayForNoDisplay: patch !== undefined && patch.createDisplayForNoDisplay !== undefined ? patch.createDisplayForNoDisplay : this.createDisplayForNoDisplay,
      noDisplayDismissed: patch !== undefined && patch.noDisplayDismissed !== undefined ? patch.noDisplayDismissed : this.noDisplayDismissed,
      hintCode: patch !== undefined && patch.hintCode !== undefined ? patch.hintCode : this.hintCode,
      hintMessage: patch !== undefined && patch.hintMessage !== undefined ? patch.hintMessage : this.hintMessage,
      pasteFeedback: patch !== undefined && patch.pasteFeedback !== undefined ? patch.pasteFeedback : this.pasteFeedback,
      pasteBusy: patch !== undefined && patch.pasteBusy !== undefined ? patch.pasteBusy : this.pasteBusy,
      hasFirstFrame: patch !== undefined && patch.hasFirstFrame !== undefined ? patch.hasFirstFrame : this.hasFirstFrame,
      touchMode: patch !== undefined && patch.touchMode !== undefined ? patch.touchMode : this.touchMode,
      nativeMultiTouch: patch !== undefined && patch.nativeMultiTouch !== undefined ? patch.nativeMultiTouch : this.nativeMultiTouch,
      hostSupportsMultiTouch: patch !== undefined && patch.hostSupportsMultiTouch !== undefined ? patch.hostSupportsMultiTouch : this.hostSupportsMultiTouch,
      hostMac: patch !== undefined && patch.hostMac !== undefined ? patch.hostMac : this.hostMac,
      fullscreenOrientation: patch !== undefined && patch.fullscreenOrientation !== undefined ? patch.fullscreenOrientation : this.fullscreenOrientation,
      remoteRelativeMouse: patch !== undefined && patch.remoteRelativeMouse !== undefined ? patch.remoteRelativeMouse : this.remoteRelativeMouse,
      toastMessage: patch !== undefined && patch.toastMessage !== undefined ? patch.toastMessage : this.toastMessage,
      initError: patch !== undefined && patch.initError !== undefined ? patch.initError : this.initError,
      customName: patch !== undefined && patch.customName !== undefined ? patch.customName : this.customName,
      modelName: patch !== undefined && patch.modelName !== undefined ? patch.modelName : this.modelName,
      themeMode: patch !== undefined && patch.themeMode !== undefined ? patch.themeMode : this.themeMode,
      appLanguage: patch !== undefined && patch.appLanguage !== undefined ? patch.appLanguage : this.appLanguage,
      feedbackPrefs: patch !== undefined && patch.feedbackPrefs !== undefined ? patch.feedbackPrefs : this.feedbackPrefs,
      networkCheck: patch !== undefined && patch.networkCheck !== undefined ? patch.networkCheck : this.networkCheck,
      proxyVpnActive: patch !== undefined && patch.proxyVpnActive !== undefined ? patch.proxyVpnActive : this.proxyVpnActive,
    });
  }

  /** Back on the computer list with nothing left of the last session (connect and disconnect start here). */
  withoutSession(): RcUiState {
    return this.copy({
      layer: AppLayer.Devices,
      activeDevice: null,
      sessionPhase: SessionPhase.Idle,
      sessionMessage: '',
      monitors: [],
      currentMonitorIndex: 0,
      windows: [],
      activeWindow: null,
      vdriverStatus: VDRIVER_NOT_INSTALLED,
      vdriverError: '',
      vdisplayError: null,
      gamepadDriverStatus: GDRIVER_UNKNOWN,
      gamepadDriverError: '',
      gamepadDriverBannerDismissed: false,
      virtualGamepadOpen: false,
      virtualKbmOpen: false,
      physicalGamepadCount: 0,
      privacyScreen: false,
      privacyPhysical: false,
      privacyAllowed: false,
      privacyNotice: '',
      pendingPrivacy: null,
      remoteLocked: false,
      remoteCanUnlock: false,
      vdisplayPref: new VdisplayPref(),
      sessionMonitorDpi: new Map<string, number>(),
      createDisplayOpen: false,
      createDisplayForNoDisplay: false,
      noDisplayDismissed: false,
      hintCode: 0,
      hintMessage: '',
      hasFirstFrame: false,
      hostSupportsMultiTouch: false,
      hostMac: false,
      // Keep user's global preferences (touchMode, fullscreenOrientation, showStatsHud),
      // while clearing per-host quality overrides until the next device connects.
      quality: new QualityPrefs({ showStatsHud: this.quality.showStatsHud }),
      remoteRelativeMouse: false,
    });
  }
}
