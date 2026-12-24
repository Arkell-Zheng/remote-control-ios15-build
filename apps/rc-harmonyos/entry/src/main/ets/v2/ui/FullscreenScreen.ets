import { common } from '@kit.AbilityKit';
import { display, FrameCallback, KeyboardAvoidMode, window } from '@kit.ArkUI';
import { deviceInfo, pasteboard } from '@kit.BasicServicesKit';
import { preferences } from '@kit.ArkData';
import { vibrator } from '@kit.SensorServiceKit';
import {
  AppLayer,
  FeedbackPrefs,
  GDRIVER_FAILED,
  GDRIVER_INSTALLING,
  HapticLevel,
  HINT_MAC_PERMISSION,
  HINT_NO_DISPLAY,
  HostCursor,
  MonitorInfo,
  QualityPrefs,
  SessionPhase,
  TouchMode,
} from '../model/Models';
import { GameMouseCapture } from '../input/GameMouseCapture';
import { GameMouseCursor, gameMouseCursor } from '../input/MouseMath';
import {
  VirtualGamepadLayoutConfig,
  VirtualGamepadLayoutStore,
  VirtualGamepadPrefsStorage,
} from '../input/VirtualGamepadLayout';
import { DefaultKbmGestureEngine, KbmHapticCue } from '../input/VirtualKbmEngine';
import { VirtualKbmGyroController } from '../input/VirtualKbmGyroController';
import { GyroRotation } from '../input/VirtualKbmGyroMath';
import { VirtualKbmHapticsPlayer } from '../input/VirtualKbmHaptics';
import {
  KbmBlankTapMode,
  KbmCameraMode,
  KbmControl,
  KbmControlHaptic,
  KbmGyroMode,
  KbmImportResult,
  KbmInputSink,
  KbmPillPos,
  KbmProfile,
  KbmTimerScheduler,
  KbmViewport,
} from '../input/VirtualKbmModels';
import { VirtualKbmTemplates } from '../input/VirtualKbmStore';
import { hostCursorStore, HostCursorStore } from '../state/HostCursorStore';
import { rcAppStore, RcAppStore } from '../state/RcAppStore';
import { windowEnv, WindowEnvStore } from '../state/WindowEnvStore';
import { RcStrings, stringsFor } from './AppStrings';
import {
  clampPanOffset,
  computeVideoRect,
  computeWindowAutoFocus,
  IntSize,
  mapStreamToScreen,
  Offset,
} from './CoordinateMapping';
import { AutoIme, AutoImeOwner } from './AutoIme';
import { CursorOverlay } from './CursorOverlay';
import { FloatingGlass, LiquidRowPillButton, PillButtonStyle } from './DesignSystem';
import { ControlCenterPage, FullscreenControlCenter } from './FullscreenControlCenter';
import {
  DEFAULT_GESTURES_FOCUS_ID,
  FullscreenGestures,
  FullscreenGesturesController,
  GestureBlockedRect,
} from './FullscreenGestures';
import {
  FullscreenStatusOverlay,
  FullscreenTapRippleOverlay,
  StatsHudBadge,
  TapRippleEvent,
  VirtualPanJoystick,
  VirtualScrollWheel,
} from './FullscreenOverlays';
import { CapsuleLayoutStore, FullscreenToolbar } from './FullscreenToolbar';
import { createGlassBackdrop, GlassBackdrop } from './GlassBackdrop';
import { imeViewportShift, ViewportPoint, ViewportRect } from './ImeViewportShift';
import { RemoteKeyBar } from './KeyBar';
import { morphKeySet, MorphKeySet, MorphKeyValueStore } from './MacHostKeys';
import { MorphKeyboardBar, MorphRect } from './MorphKeyBar';
import { MotionParams } from './Motion';
import {
  FullscreenGestureTutorialOverlay,
  MorphKeyboardTutorialOverlay,
  OnboardingModule,
  OnboardingStore,
  VirtualGamepadTutorialOverlay,
} from './OnboardingGuide';
import { dispatchDesktopKey, RemoteDirectImeSink } from './RemoteKeyboard';
import {
  clampMorphWidthPct,
  DEFAULT_MORPH_WIDTH_PCT,
  hasTypingKeyboard,
  InputDeviceCaps,
  InputDevices,
  KbTab,
  KeyBarModState,
  ModifierStateMachine,
  MORPH_DRAFT_SENTINEL,
  MORPH_PREFS_NAME,
  MorphImeMode,
  MorphShortcutDef,
  Scan,
  WINDOWS_MORPH_KEY_WIDTH_PCT,
} from './RemoteKeyboardLogic';
import { DarkRcPalette, RcRadii } from './Theme';
import { imeDismissDelayMs, ThreeFingerKeyboardAction } from './ThreeFingerKeyboardLogic';
import { ActiveMotorOwner, VirtualGamepadHaptics } from './TouchHaptics';
import { VideoSurface } from './VideoSurface';
import { GamepadDriverBanner, VirtualGamepadOverlay } from './VirtualGamepadOverlay';
import { VirtualKbmEditor } from './VirtualKbmEditor';
import { VirtualKbmOverlay } from './VirtualKbmOverlay';

const API_LEVEL_KEYBOARD_AVOID_NONE: number = 14;
const IME_LIFT_DURATION_MS: number = 200;
const IME_VIEWPORT_MARGIN_VP: number = 28;
const TAP_RIPPLE_LIFETIME_MS: number = 420;
const MORPH_DRAFT_INPUT_ID: string = 'rc_v2_morph_draft_input';

class PreferencesMorphStore implements MorphKeyValueStore {
  private readonly prefs: preferences.Preferences | null;

  constructor(context: common.Context | undefined) {
    let loaded: preferences.Preferences | null = null;
    if (context !== undefined) {
      try {
        loaded = preferences.getPreferencesSync(context, { name: MORPH_PREFS_NAME });
      } catch {
        loaded = null;
      }
    }
    this.prefs = loaded;
  }

  getString(key: string): string | null {
    if (this.prefs === null) {
      return null;
    }
    try {
      const value = this.prefs.getSync(key, '');
      return typeof value === 'string' && value.length > 0 ? value : null;
    } catch {
      return null;
    }
  }

  putString(key: string, value: string): void {
    if (this.prefs === null) {
      return;
    }
    try {
      this.prefs.putSync(key, value);
      this.prefs.flush();
    } catch {
      // Best-effort persistence.
    }
  }

  getNumber(key: string, fallback: number): number {
    if (this.prefs === null) {
      return fallback;
    }
    try {
      const value = this.prefs.getSync(key, fallback);
      return typeof value === 'number' && Number.isFinite(value) ? value : fallback;
    } catch {
      return fallback;
    }
  }

  putNumber(key: string, value: number): void {
    if (this.prefs === null) {
      return;
    }
    try {
      this.prefs.putSync(key, value);
      this.prefs.flush();
    } catch {
      // Best-effort persistence.
    }
  }
}

class PreferencesGamepadStorage implements VirtualGamepadPrefsStorage {
  private readonly prefs: preferences.Preferences | null;

  constructor(context: common.Context | undefined) {
    let loaded: preferences.Preferences | null = null;
    if (context !== undefined) {
      try {
        loaded = preferences.getPreferencesSync(context, { name: VirtualGamepadLayoutStore.PREFS_NAME });
      } catch {
        loaded = null;
      }
    }
    this.prefs = loaded;
  }

  getString(key: string, defaultValue: string | null): string | null {
    if (this.prefs === null) {
      return defaultValue;
    }
    try {
      const value = this.prefs.getSync(key, defaultValue ?? '');
      return typeof value === 'string' && value.length > 0 ? value : defaultValue;
    } catch {
      return defaultValue;
    }
  }

  getFloat(key: string, defaultValue: number): number {
    if (this.prefs === null) {
      return defaultValue;
    }
    try {
      const value = this.prefs.getSync(key, defaultValue);
      return typeof value === 'number' && Number.isFinite(value) ? value : defaultValue;
    } catch {
      return defaultValue;
    }
  }

  putString(key: string, value: string): void {
    if (this.prefs === null) {
      return;
    }
    try {
      this.prefs.putSync(key, value);
      this.prefs.flush();
    } catch {
      // Best-effort persistence.
    }
  }

  putFloat(key: string, value: number): void {
    if (this.prefs === null) {
      return;
    }
    try {
      this.prefs.putSync(key, value);
      this.prefs.flush();
    } catch {
      // Best-effort persistence.
    }
  }
}

class TimerBackedKbmScheduler implements KbmTimerScheduler {
  private readonly timers: Map<string, number> = new Map<string, number>();
  private readonly intervals: Map<string, number> = new Map<string, number>();

  scheduleOnce(key: string, delayMs: number, action: () => void): void {
    this.cancel(key);
    const id = setTimeout((): void => {
      this.timers.delete(key);
      action();
    }, Math.max(0, Math.round(delayMs)));
    this.timers.set(key, id);
  }

  scheduleRepeat(key: string, initialDelayMs: number, periodMs: number, action: () => void): void {
    this.cancel(key);
    const firstId = setTimeout((): void => {
      this.timers.delete(key);
      action();
      const repeatId = setInterval((): void => {
        action();
      }, Math.max(16, Math.round(periodMs)));
      this.intervals.set(key, repeatId);
    }, Math.max(0, Math.round(initialDelayMs)));
    this.timers.set(key, firstId);
  }

  cancel(key: string): void {
    const tid = this.timers.get(key);
    if (tid !== undefined) {
      clearTimeout(tid);
      this.timers.delete(key);
    }
    const iid = this.intervals.get(key);
    if (iid !== undefined) {
      clearInterval(iid);
      this.intervals.delete(key);
    }
  }

  cancelAll(): void {
    this.timers.forEach((id: number): void => clearTimeout(id));
    this.intervals.forEach((id: number): void => clearInterval(id));
    this.timers.clear();
    this.intervals.clear();
  }
}

class DesktopFocusFrame extends FrameCallback {
  private readonly request: () => void;

  constructor(request: () => void) {
    super();
    this.request = request;
  }

  onFrame(_time: number): void {
    this.request();
  }
}

/**
 * Fullscreen remote desktop session screen (ArkUI State Management V2).
 *
 * Strictly enforces the 3-layer sibling architecture:
 * - Layer 1 (Video): outer `Stack` for animated `imeLiftY` -> inner `Stack` for instant
 *   `zoomScale` / `panX` / `panY` -> `VideoSurface` (all `HitTestMode.None`).
 * - Layer 2 (Input/Gestures): `FullscreenGestures` sibling handling touch, pen, multi-touch,
 *   external mouse, wheel, 3-finger keyboard toggle, and inertia. Hardware keys bubble to the root.
 * - Layer 3 (Overlays & HUD): `CursorOverlay`, `FullscreenTapRippleOverlay`, `StatsHudBadge`,
 *   `VirtualPanJoystick`, `VirtualScrollWheel`, `VirtualGamepadOverlay`,
 *   `VirtualKbmOverlay` / `VirtualKbmEditor`, `RemoteDirectImeSink` + `RemoteKeyBar` +
 *   `MorphKeyboardBar`, `FullscreenToolbar` (standalone rotate button), `FullscreenStatusOverlay`,
 *   `FullscreenControlCenter`, KBM risk notice dialog, and onboarding tutorials.
 *
 * Owns `KeyboardAvoidMode.NONE` on API 14+ (restored to `RESIZE` on disappear) and disables
 * manual `imeLiftY` whenever `NONE` is unavailable (API < 14).
 */
@ComponentV2
export struct FullscreenScreen {
  @Param hostWindow: window.Window | undefined = undefined;
  @Param inputDevices: InputDevices = new Map<number, InputDeviceCaps>();
  @Param appModalVisible: boolean = false;
  @Param backdrop: GlassBackdrop | undefined = undefined;

  @Event onExitToHub: () => void = () => {};
  @Event onDisconnect: () => void = () => {};
  @Event onToggleOrientation: () => void = () => {};
  @Event onRegisterBackHandler: (handler: (() => boolean) | null) => void = () => {};

  @Local private store: RcAppStore = rcAppStore;
  @Local private cursorStore: HostCursorStore = hostCursorStore;
  @Local private env: WindowEnvStore = windowEnv;
  private readonly fallbackBackdrop: GlassBackdrop = createGlassBackdrop(true, 18, 1.0);

  // Viewport & IME lift state
  @Local private containerWidth: number = 0;
  @Local private containerHeight: number = 0;
  @Local private zoomScale: number = 1;
  @Local private panX: number = 0;
  @Local private panY: number = 0;
  @Local private imeLiftY: number = 0;
  @Local private imeHeightVp: number = 0;
  @Local private keyboardAvoidNoneActive: boolean = false;

  // Cursor & touch feedback state
  @Local private cursorNormX: number = 0.5;
  @Local private cursorNormY: number = 0.5;
  @Local private lastTapNormX: number = 0.5;
  @Local private lastTapNormY: number = 0.5;
  @Local private externalMouseActive: boolean = false;
  @Local private ripples: TapRippleEvent[] = [];
  @Local private longPressPos: Offset | null = null;
  @Local private longPressDurationMs: number = 300;
  @Local private longPressSeq: number = 0;
  @Local private directHoldArmedPos: Offset | null = null;
  @Local private directDragPos: Offset | null = null;
  @Local private trackpadMoved: boolean = false;

  // Toolbar, Control Center, Keyboard & IME state
  @Local private menuExpanded: boolean = false;
  @Local private lockBannerDismissed: boolean = false;
  @Local private controlCenterInitialPage: ControlCenterPage = ControlCenterPage.Root;
  @Local private capsuleDimTrigger: number = 0;
  @Local private edgeAutoHide: boolean = true;
  @Local private wheelOffsetX: number = 0;
  @Local private wheelOffsetY: number = 0;
  @Local private wheelDragging: boolean = false;
  @Local private capsuleRect: GestureBlockedRect | null = null;
  @Local private inputBarOpen: boolean = false;
  @Local private pcKeyboardOpen: boolean = false;
  @Local private morphImeMode: MorphImeMode = MorphImeMode.None;
  @Local private directImeShowToken: number = 0;
  @Local private draftText: string = MORPH_DRAFT_SENTINEL;
  @Local private draftFocused: boolean = false;
  @Local private morphOrder: string[] = [];
  @Local private morphCustomKeys: MorphShortcutDef[] = [];
  @Local private morphWidthPct: number = DEFAULT_MORPH_WIDTH_PCT;
  @Local private modStates: Map<number, KeyBarModState> = new Map<number, KeyBarModState>();
  @Local private activeKbTab: KbTab | undefined = undefined;

  // Virtual Gamepad & Virtual KBM state
  @Local private gamepadLayout: VirtualGamepadLayoutConfig = VirtualGamepadLayoutConfig.defaultLandscape();
  @Local private gamepadEditing: boolean = false;
  @Local private kbmEditorOpen: boolean = false;
  @Local private kbmRiskDialogOpen: boolean = false;
  @Local private unlockDialogOpen: boolean = false;
  @Local private unlockPassword: string = '';
  @Local private kbmGyroActive: boolean = false;
  @Local private kbmCursorUnlocked: boolean = false;

  // Onboarding tutorials
  @Local private showTouchTutorial: boolean = false;
  @Local private showMorphTutorial: boolean = false;
  @Local private showGamepadTutorial: boolean = false;

  // Non-reactive controllers & timers
  private readonly gesturesController: FullscreenGesturesController = new FullscreenGesturesController();
  private mounted: boolean = false;
  private focusPending: boolean = false;
  private readonly autoIme: AutoIme = new AutoIme();
  private readonly hapticsPlayer: VirtualKbmHapticsPlayer = new VirtualKbmHapticsPlayer();
  private readonly kbmScheduler: TimerBackedKbmScheduler = new TimerBackedKbmScheduler();
  private readonly claimedGamepadTouchIds: Set<number> = new Set<number>();
  private readonly claimedKbmTouchIds: Set<number> = new Set<number>();
  private kbmEngine: DefaultKbmGestureEngine | null = null;
  private kbmGyro: VirtualKbmGyroController | null = null;
  private gameMouse: GameMouseCapture | null = null;
  private readonly modMachineStates: Map<number, KeyBarModState> = new Map<number, KeyBarModState>();
  private modMachine: ModifierStateMachine | null = null;
  private kbmEditorOpenedPortrait: boolean = false;
  private morphPrefsStore: PreferencesMorphStore | null = null;
  private gamepadPrefsStorage: PreferencesGamepadStorage | null = null;
  private userAdjustedViewport: boolean = false;
  private autoFocusedHwnd: number = 0;
  private morphBarRect: MorphRect | null = null;
  private ripplePruneTimer: number = -1;
  private wheelDragStartWinX: number = 0;
  private wheelDragStartWinY: number = 0;
  private wheelDragStartOffX: number = 0;
  private wheelDragStartOffY: number = 0;
  private nextRippleId: number = 1;
  private nextImeSeq: number = 1;
  private imeSwitchSuppressUntilMs: number = 0;
  private lastMorphHostMac: boolean = false;
  private lastGamepadCompact: boolean | null = null;
  private vgButtons: number = 0;
  private vgLt: number = 0;
  private vgRt: number = 0;
  private vgLx: number = 0;
  private vgLy: number = 0;
  private vgRx: number = 0;
  private vgRy: number = 0;
  private lastJoyMouseSyncMs: number = 0;

  @Computed
  get activeBackdrop(): GlassBackdrop {
    return this.backdrop !== undefined ? this.backdrop : this.fallbackBackdrop;
  }

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  @Computed
  get isPortrait(): boolean {
    const w = this.containerWidth > 0 ? this.containerWidth : this.env.windowWidthVp;
    const h = this.containerHeight > 0 ? this.containerHeight : this.env.windowHeightVp;
    return h >= w;
  }

  @Computed
  get isWideLayout(): boolean {
    const w = this.containerWidth > 0 ? this.containerWidth : this.env.windowWidthVp;
    return w >= 600;
  }

  @Computed
  get isPhoneLandscape(): boolean {
    const h = this.containerHeight > 0 ? this.containerHeight : this.env.windowHeightVp;
    return !this.isPortrait && h < 500;
  }

  @Computed
  get isConnected(): boolean {
    return this.store.sessionPhase === SessionPhase.Connected;
  }

  @Computed
  get noDisplayActive(): boolean {
    return this.store.hintCode === HINT_NO_DISPLAY;
  }

  @Computed
  get activeMonitor(): MonitorInfo | null {
    const mons = this.store.monitors;
    if (mons.length === 0) {
      return null;
    }
    const idx = this.store.currentMonitorIndex;
    for (let i = 0; i < mons.length; i++) {
      if (mons[i].index === idx) {
        return mons[i];
      }
    }
    return mons[0];
  }

  @Computed
  get effectiveImeLiftY(): number {
    return this.keyboardAvoidNoneActive ? this.imeLiftY : 0;
  }

  @Computed
  get hasUnsentDraft(): boolean {
    return this.draftText.replace(MORPH_DRAFT_SENTINEL, '').length > 0;
  }

  @Computed
  get hasHardwareKeyboard(): boolean {
    return hasTypingKeyboard(this.inputDevices);
  }

  @Computed
  get desktopOwnsKeys(): boolean {
    return this.store.layer === AppLayer.Fullscreen && this.env.pageVisible && this.isConnected &&
      !this.isSheetCoveringDesktop && !this.isImeActive;
  }

  @Computed
  get isSheetCoveringDesktop(): boolean {
    return this.appModalVisible || this.menuExpanded ||
      this.kbmEditorOpen ||
      this.kbmRiskDialogOpen ||
      this.unlockDialogOpen ||
      this.gamepadEditing ||
      this.showTouchTutorial ||
      this.showMorphTutorial ||
      this.showGamepadTutorial;
  }

  @Computed
  get isImeActive(): boolean {
    return this.morphImeMode !== MorphImeMode.None || this.imeHeightVp > 0 || this.draftFocused;
  }

  @Computed
  get hasActiveModifiers(): boolean {
    let active = false;
    this.modStates.forEach((st: KeyBarModState): void => {
      if (st !== KeyBarModState.Off) {
        active = true;
      }
    });
    return active;
  }

  @Computed
  get isSurfaceOccluded(): boolean {
    return !this.env.pageVisible;
  }

  @Computed
  get cursorModeValue(): GameMouseCursor {
    const armed = this.gameMouse !== null ? this.gameMouse.armed : false;
    const fallback = this.gameMouse !== null ? this.gameMouse.absoluteFallback : false;
    const touchTrackpad = this.store.touchMode === TouchMode.Trackpad && !this.externalMouseActive;
    return gameMouseCursor(
      armed,
      this.store.remoteRelativeMouse,
      fallback,
      this.cursorStore.shapeVisible,
      touchTrackpad,
      this.trackpadMoved,
    );
  }

  @Computed
  get hostCursorSnapshot(): HostCursor {
    return new HostCursor({
      normX: this.cursorStore.normX,
      normY: this.cursorStore.normY,
      visible: this.cursorStore.posVisible && this.cursorStore.shapeVisible,
    });
  }

  @Computed
  get activeKbmProfile(): KbmProfile {
    return this.store.kbmActiveProfile !== null
      ? this.store.kbmActiveProfile
      : VirtualKbmTemplates.defaultProfile();
  }

  @Computed
  get activeKbmPillPos(): KbmPillPos | null {
    return this.isPortrait
      ? this.store.kbmPillPositions.portrait
      : this.store.kbmPillPositions.landscape;
  }

  @Computed
  get showPanJoystick(): boolean {
    return this.store.feedbackPrefs.showPanWheel &&
      this.store.touchMode === TouchMode.Trackpad &&
      this.zoomScale > 1.02 &&
      this.isConnected &&
      !this.store.virtualGamepadOpen &&
      !this.store.virtualKbmOpen &&
      !this.isSheetCoveringDesktop;
  }

  @Computed
  get showScrollWheel(): boolean {
    return this.store.feedbackPrefs.showScrollWheel &&
      !(this.store.touchMode === TouchMode.Direct && this.store.nativeMultiTouch && this.store.hostSupportsMultiTouch) &&
      this.isConnected &&
      !this.store.virtualGamepadOpen &&
      !this.store.virtualKbmOpen &&
      !this.isSheetCoveringDesktop;
  }

  @Computed
  get joyOuterSizeVp(): number {
    return this.isPortrait ? 98 : 100;
  }

  @Computed
  get wheelOuterSizeVp(): number {
    return this.isPortrait ? 100 : 102;
  }

  @Computed
  get wheelSidePadVp(): number {
    return this.isPortrait ? 18 : 22;
  }

  @Computed
  get wheelBottomPadVp(): number {
    return this.isPortrait ? 32 : 26;
  }

  private clampWheelOffset(rawX: number, rawY: number): void {
    const cw = this.containerWidth > 0 ? this.containerWidth : this.env.windowWidthVp;
    const ch = this.containerHeight > 0 ? this.containerHeight : this.env.windowHeightVp;
    const size = this.wheelOuterSizeVp;
    const sidePad = this.wheelSidePadVp + this.env.safeRight;
    const bottomPad = this.wheelBottomPadVp + this.env.safeBottom;
    const edgePad = 8;
    const minX = -Math.max(0, cw - size - sidePad - edgePad);
    const maxX = Math.max(0, sidePad - edgePad);
    const minY = -Math.max(0, ch - size - bottomPad - edgePad);
    const maxY = Math.max(0, bottomPad - edgePad);
    this.wheelOffsetX = Math.max(minX, Math.min(maxX, rawX));
    this.wheelOffsetY = Math.max(minY, Math.min(maxY, rawY));
  }

  @Computed
  get morphMaxWidthVp(): number | undefined {
    const cw = this.containerWidth > 0 ? this.containerWidth : this.env.windowWidthVp;
    if (!this.isWideLayout || cw <= 0) {
      return undefined;
    }
    const pct = clampMorphWidthPct(this.morphWidthPct);
    return Math.max(320, Math.round(cw * (pct / 100)));
  }

  @Monitor('store.hostMac')
  onHostMacChanged(): void {
    if (this.lastMorphHostMac !== this.store.hostMac) {
      this.lastMorphHostMac = this.store.hostMac;
      this.loadMorphPrefs();
    }
  }

  @Monitor('store.remoteRelativeMouse')
  onRemoteRelativeMouseChanged(): void {
    if (this.kbmEngine !== null) {
      this.kbmEngine.onRemoteRelativeMouse(this.store.remoteRelativeMouse);
      this.kbmCursorUnlocked = this.kbmEngine.getSnapshot().effectiveCursorUnlocked;
    }
  }

  @Monitor('cursorStore.shapeVisible', 'cursorStore.cursorHiddenSeq', 'store.touchMode', 'externalMouseActive')
  onTrackpadCursorContextChanged(): void {
    this.trackpadMoved = false;
  }

  @Monitor('store.virtualKbmOpen', 'store.kbmActiveProfile', 'kbmEditorOpen')
  onKbmConfigChanged(): void {
    this.syncKbmRuntime();
  }

  @Monitor('store.virtualGamepadOpen')
  onVirtualGamepadOpenChanged(): void {
    this.syncVirtualRumbleListeners();
  }

  @Monitor('store.activeWindow')
  onActiveWindowChanged(): void {
    this.maybeAutoFocusActiveWindow();
  }

  @Computed
  get lockBannerDeviceId(): string | null {
    return this.store.activeDevice?.id ?? null;
  }

  @Monitor('lockBannerDeviceId')
  onLockBannerDeviceChanged(): void {
    this.lockBannerDismissed = false;
  }

  @Monitor('store.remoteLocked')
  onRemoteLockedChanged(): void {
    if (!this.store.remoteLocked) {
      this.lockBannerDismissed = false;
      this.unlockPassword = '';
      this.unlockDialogOpen = false;
    }
  }

  @Monitor('hasHardwareKeyboard')
  onTypingKeyboardChanged(): void {
    if (this.hasHardwareKeyboard) {
      this.resetAutoIme();
    }
  }

  @Monitor('desktopOwnsKeys')
  onDesktopOwnerChanged(): void {
    if (this.desktopOwnsKeys) {
      this.scheduleDesktopFocus();
    }
  }

  private scheduleDesktopFocus(): void {
    if (!this.mounted || !this.desktopOwnsKeys || this.focusPending) {
      return;
    }
    this.focusPending = true;
    this.getUIContext().postFrameCallback(new DesktopFocusFrame((): void => {
      this.focusPending = false;
      if (this.mounted && this.desktopOwnsKeys) {
        this.gesturesController.requestDesktopFocus();
      }
    }));
  }

  @Monitor('store.sessionPhase')
  onSessionPhaseChanged(): void {
    if (this.store.sessionPhase !== SessionPhase.Connected) {
      this.unlockPassword = '';
      this.unlockDialogOpen = false;
      this.releaseAllInputs();
    }
  }

  aboutToAppear(): void {
    this.mounted = true;
    this.applyKeyboardAvoidModeNone();
    this.initControllers();
    this.lastMorphHostMac = this.store.hostMac;
    this.loadMorphPrefs();
    this.loadGamepadLayout(this.isPortrait);
    this.registerImeTargetListener();
    this.onRegisterBackHandler((): boolean => this.handleBackPress());
    this.syncKbmRuntime();
    this.syncVirtualRumbleListeners();

    const hostCtx = this.getHostContext();
    this.edgeAutoHide = CapsuleLayoutStore.loadEdgeAutoHide(hostCtx);
    if (OnboardingStore.shouldShow(hostCtx, OnboardingModule.FullscreenTouch)) {
      this.showTouchTutorial = true;
    }
  }

  aboutToDisappear(): void {
    this.mounted = false;
    this.onRegisterBackHandler(null);
    this.store.setImeTargetListener(null);
    this.store.setVirtualRumbleListeners(null, null);
    this.stopVirtualGamepadRumble();
    this.clearTimers();
    this.releaseAllInputs();
    if (this.kbmGyro !== null) {
      this.kbmGyro.stop();
      this.kbmGyro = null;
    }
    this.kbmScheduler.cancelAll();
    if (this.kbmEngine !== null) {
      this.kbmEngine.releaseAll(false);
      this.kbmEngine = null;
    }
    this.restoreKeyboardAvoidModeResize();
  }

  private getHostContext(): common.Context | undefined {
    try {
      return this.getUIContext().getHostContext();
    } catch {
      return undefined;
    }
  }

  private applyKeyboardAvoidModeNone(): void {
    if (deviceInfo.sdkApiVersion < API_LEVEL_KEYBOARD_AVOID_NONE) {
      this.keyboardAvoidNoneActive = false;
      this.imeLiftY = 0;
      return;
    }
    try {
      this.getUIContext().setKeyboardAvoidMode(KeyboardAvoidMode.NONE);
      this.keyboardAvoidNoneActive = true;
    } catch {
      this.keyboardAvoidNoneActive = false;
      this.imeLiftY = 0;
    }
  }

  private restoreKeyboardAvoidModeResize(): void {
    if (!this.keyboardAvoidNoneActive) {
      return;
    }
    try {
      this.getUIContext().setKeyboardAvoidMode(KeyboardAvoidMode.RESIZE);
    } catch {
      // Ignore teardown errors when UIContext is already detached.
    }
    this.keyboardAvoidNoneActive = false;
  }

  private initControllers(): void {
    const hostCtx = this.getHostContext();
    this.morphPrefsStore = new PreferencesMorphStore(hostCtx);
    this.gamepadPrefsStorage = new PreferencesGamepadStorage(hostCtx);

    this.modMachine = new ModifierStateMachine({
      states: this.modMachineStates,
      onSendKey: (scan: number, down: boolean): void => {
        this.store.sendKey(scan, down);
        this.refreshModStatesSnapshot();
      },
      onTapKey: (scan: number): void => {
        this.store.sendKey(scan, true);
        this.store.sendKey(scan, false);
        this.refreshModStatesSnapshot();
      },
      onSendText: (text: string): void => {
        this.store.sendText(text);
      },
      macHost: (): boolean => this.store.hostMac,
    });

    this.gameMouse = new GameMouseCapture({
      getLayer: (): AppLayer => this.store.layer,
      getSessionPhase: (): SessionPhase => this.store.sessionPhase,
      isRemoteRelativeMouse: (): boolean => this.store.remoteRelativeMouse,
      sendMouseDelta: (dx: number, dy: number): void => this.store.sendMouseDelta(dx, dy),
      sendMouseButton: (button: number, down: boolean): void => this.store.sendMouseButton(button, down),
      sendWheel: (delta: number, horizontal: boolean): void => this.store.sendWheel(delta, horizontal),
      hideHostCursor: (): void => {
        this.cursorStore.posVisible = false;
      },
    });

    const kbmSink: KbmInputSink = {
      sendKey: (scan: number, down: boolean): void => this.store.sendKey(scan, down),
      sendMouseButton: (button: number, down: boolean): void => this.store.sendMouseButton(button, down),
      sendMouseDelta: (dx: number, dy: number): void => this.store.sendMouseDelta(dx, dy),
      sendWheel: (delta: number, horizontal: boolean): void => this.store.sendWheel(delta, horizontal),
      releaseAll: (): void => this.store.releaseAll(),
    };
    this.kbmEngine = new DefaultKbmGestureEngine(
      kbmSink,
      this.kbmScheduler,
      undefined,
      (cue: KbmHapticCue, level: KbmControlHaptic): void => {
        this.hapticsPlayer.play(level, cue);
      },
      (cue: KbmHapticCue): void => {
        this.hapticsPlayer.play(this.store.feedbackPrefs.trackpadHaptic, cue);
      },
    );
    this.kbmGyro = new VirtualKbmGyroController(
      (dx: number, dy: number): void => {
        this.store.sendMouseDelta(dx, dy);
      },
      (): boolean => {
        if (this.activeKbmProfile.gyroMode !== KbmGyroMode.AIM_OR_FIRE) {
          return true;
        }
        return this.kbmEngine !== null && this.kbmEngine.getSnapshot().isAimingOrFiring;
      },
    );
  }

  private canProbeAutoIme(): boolean {
    return this.store.feedbackPrefs.tapTextAutoIme &&
      !this.store.hostMac &&
      this.store.layer === AppLayer.Fullscreen &&
      this.store.sessionPhase === SessionPhase.Connected &&
      this.store.hasFirstFrame &&
      !this.hasHardwareKeyboard &&
      !this.externalMouseActive &&
      !this.store.remoteRelativeMouse &&
      !(this.gameMouse !== null && this.gameMouse.armed) &&
      !this.store.virtualGamepadOpen &&
      !this.store.virtualKbmOpen &&
      !this.isSheetCoveringDesktop &&
      this.env.pageVisible &&
      !(this.modMachine !== null && this.modMachine.hasActiveModifier()) &&
      !this.pcKeyboardOpen &&
      (this.morphImeMode === MorphImeMode.None || this.autoIme.owner !== null);
  }

  private closeAutoIme(previous: AutoImeOwner | null): void {
    if (previous === null) {
      return;
    }
    if (previous.openedBar) {
      this.closeInputBar();
    } else if (this.morphImeMode === MorphImeMode.Direct) {
      this.morphImeMode = MorphImeMode.None;
      this.recomputeImeLift();
    }
  }

  private resetAutoIme(clearDismissed: boolean = true): void {
    const previous = this.autoIme.owner;
    this.autoIme.reset(clearDismissed);
    this.closeAutoIme(previous);
  }

  @Computed
  get autoImeContextKey(): string {
    return `${this.store.feedbackPrefs.tapTextAutoIme ? 1 : 0}_${this.store.currentMonitorIndex}_${this.store.touchMode}_${this.store.sessionPhase}_${this.store.virtualGamepadOpen ? 1 : 0}_${this.store.virtualKbmOpen ? 1 : 0}_${this.store.remoteRelativeMouse ? 1 : 0}`;
  }

  @Monitor('autoImeContextKey')
  onAutoImeContextChanged(): void {
    this.resetAutoIme(true);
  }

  private registerImeTargetListener(): void {
    this.store.setImeTargetListener((seq: number, field: number): void => {
      if (seq === 0) {
        this.resetAutoIme(true);
        return;
      }
      if (!this.canProbeAutoIme()) {
        return;
      }
      const previous = this.autoIme.owner;
      const acceptedInput = this.autoIme.receive(seq, field, Date.now(), this.inputBarOpen);
      const owner = this.autoIme.owner;
      if (owner !== null && previous === null) {
        this.inputBarOpen = true;
        this.pcKeyboardOpen = false;
        this.draftFocused = false;
        this.morphImeMode = MorphImeMode.Direct;
        this.directImeShowToken++;
        this.recomputeImeLift();
      } else if (acceptedInput && owner !== null) {
        if (this.imeHeightVp <= 0) {
          this.directImeShowToken++;
        }
      } else if (owner === null && previous !== null) {
        this.closeAutoIme(previous);
      }
    });
  }

  private clearTimers(): void {
    if (this.ripplePruneTimer !== -1) {
      clearTimeout(this.ripplePruneTimer);
      this.ripplePruneTimer = -1;
    }
  }

  private releaseAllInputs(): void {
    this.gesturesController.cancelActiveGestures();
    this.gesturesController.releaseExternalMouseButtons();
    if (this.modMachine !== null) {
      this.modMachine.releaseAll();
      this.refreshModStatesSnapshot();
    }
    if (this.kbmEngine !== null) {
      this.kbmEngine.releaseAll(false);
    }
    this.claimedKbmTouchIds.clear();
    this.resetVirtualGamepadState();
    this.store.releaseAll();
  }

  private refreshModStatesSnapshot(): void {
    const next = new Map<number, KeyBarModState>();
    this.modMachineStates.forEach((value: KeyBarModState, key: number): void => {
      next.set(key, value);
    });
    this.modStates = next;
  }

  private loadMorphPrefs(): void {
    if (this.morphPrefsStore === null) {
      return;
    }
    const keySet: MorphKeySet = morphKeySet(this.store.hostMac);
    const custom = keySet.loadCustomKeys(this.morphPrefsStore);
    const order = keySet.loadOrder(this.morphPrefsStore, custom);
    const widthPct = clampMorphWidthPct(
      this.morphPrefsStore.getNumber(WINDOWS_MORPH_KEY_WIDTH_PCT, DEFAULT_MORPH_WIDTH_PCT),
    );
    this.morphCustomKeys = custom;
    this.morphOrder = order;
    this.morphWidthPct = widthPct;
  }

  private loadGamepadLayout(compact: boolean): void {
    if (this.gamepadPrefsStorage === null) {
      this.gamepadLayout = VirtualGamepadLayoutConfig.defaultFor(compact);
      this.lastGamepadCompact = compact;
      return;
    }
    if (this.lastGamepadCompact === compact) {
      return;
    }
    this.lastGamepadCompact = compact;
    this.gamepadLayout = VirtualGamepadLayoutStore.load(this.gamepadPrefsStorage, compact);
  }

  private saveGamepadLayout(next: VirtualGamepadLayoutConfig): void {
    this.gamepadLayout = next;
    if (this.gamepadPrefsStorage !== null) {
      VirtualGamepadLayoutStore.save(this.gamepadPrefsStorage, this.isPortrait, next);
    }
  }

  private syncKbmRuntime(): void {
    const engine = this.kbmEngine;
    const gyro = this.kbmGyro;
    if (engine === null) {
      return;
    }
    const open = this.store.virtualKbmOpen && !this.kbmEditorOpen && this.isConnected;
    const profile: KbmProfile = this.activeKbmProfile;
    const cw = this.containerWidth > 0 ? this.containerWidth : this.env.windowWidthVp;
    const ch = this.containerHeight > 0 ? this.containerHeight : this.env.windowHeightVp;
    const vp: KbmViewport = {
      widthPx: Math.max(1, cw),
      heightPx: Math.max(1, ch),
      density: 1,
      isPortrait: this.isPortrait,
    };
    engine.updateConfig(profile, vp, false);
    engine.onRemoteRelativeMouse(this.store.remoteRelativeMouse);
    this.kbmCursorUnlocked = engine.getSnapshot().effectiveCursorUnlocked;
    if (!open) {
      engine.releaseAll(false);
    }
    if (!open || profile.cameraMode !== KbmCameraMode.PASSTHROUGH) {
      this.claimedKbmTouchIds.clear();
    }

    if (gyro !== null) {
      const gyroEnabled = open &&
        gyro.hasGyroscope &&
        profile.gyroMode !== KbmGyroMode.OFF;
      const rotation = this.currentDisplayGyroRotation();
      gyro.updateConfig(gyroEnabled, profile.gyroSensitivity, rotation);
      if (gyroEnabled) {
        gyro.start();
      } else {
        gyro.stop();
      }
      this.kbmGyroActive = gyroEnabled;
    }
  }

  private currentDisplayGyroRotation(): number {
    try {
      const rot: number = display.getDefaultDisplaySync().rotation;
      switch (rot) {
        case 1:
          return GyroRotation.R90;
        case 2:
          return GyroRotation.R180;
        case 3:
          return GyroRotation.R270;
        default:
          return GyroRotation.R0;
      }
    } catch {
      return this.isPortrait ? GyroRotation.R0 : GyroRotation.R90;
    }
  }

  private syncVirtualRumbleListeners(): void {
    if (this.store.virtualGamepadOpen) {
      VirtualGamepadHaptics.setRumbleStrength(this.gamepadLayout.rumbleStrength);
      this.store.setVirtualRumbleListeners(
        (largeMotor: number, smallMotor: number): void => {
          this.handleVirtualGamepadRumble(largeMotor, smallMotor);
        },
        (): void => {
          this.stopVirtualGamepadRumble();
        },
      );
    } else {
      this.store.setVirtualRumbleListeners(null, null);
      this.stopVirtualGamepadRumble();
    }
  }

  private handleVirtualGamepadRumble(largeMotor: number, smallMotor: number): void {
    const strength: number = this.gamepadLayout.rumbleStrength;
    const raw: number = Math.max(largeMotor, smallMotor);
    if (raw <= 0 || strength <= 0) {
      this.stopVirtualGamepadRumble();
      return;
    }
    const normalized: number = Math.min(1, raw / 255) * strength;
    const durationMs: number = Math.round(60 + normalized * 240);
    try {
      const nowMs: number = VirtualGamepadHaptics.clockMs();
      const effect: vibrator.VibrateTime = { type: 'time', duration: durationMs };
      const attr: vibrator.VibrateAttribute = { usage: 'touch' };
      vibrator.startVibration(effect, attr).catch((): void => {});
      VirtualGamepadHaptics.noteMotorStartLocked(ActiveMotorOwner.RUMBLE, nowMs, durationMs);
    } catch {
      // Ignore when vibrator is unavailable.
    }
  }

  private stopVirtualGamepadRumble(): void {
    try {
      if (VirtualGamepadHaptics.shouldCancelForRumbleStopLocked(VirtualGamepadHaptics.clockMs())) {
        vibrator.stopVibrationSync();
      }
    } catch {
      // Ignore stop errors.
    }
    VirtualGamepadHaptics.clearRumbleStateLocked();
  }

  private toKbmControlHaptic(level: HapticLevel): KbmControlHaptic {
    switch (level) {
      case HapticLevel.LIGHT:
        return KbmControlHaptic.LIGHT;
      case HapticLevel.MEDIUM:
        return KbmControlHaptic.MEDIUM;
      case HapticLevel.STRONG:
        return KbmControlHaptic.STRONG;
      default:
        return KbmControlHaptic.OFF;
    }
  }

  private playHaptic(level: HapticLevel, preview: boolean = false, cue?: KbmHapticCue): void {
    if (level === HapticLevel.OFF) {
      return;
    }
    if (preview) {
      this.hapticsPlayer.playPreview(level, cue);
    } else {
      this.hapticsPlayer.play(level, cue);
    }
  }

  private playUiHaptic(): void {
    this.playHaptic(this.store.feedbackPrefs.uiHaptic);
  }

  private playKeyWheelHaptic(): void {
    this.playHaptic(this.store.feedbackPrefs.keyboardWheelHaptic);
  }

  private updateViewport(nextZoom: number, nextPanX: number, nextPanY: number): void {
    const clampedZoom = Math.max(1, Math.min(6, nextZoom));
    const clamped = clampPanOffset(
      nextPanX,
      nextPanY,
      clampedZoom,
      this.containerWidth,
      this.containerHeight,
      this.store.streamMeta.width,
      this.store.streamMeta.height,
    );
    this.zoomScale = clampedZoom;
    this.panX = clamped[0];
    this.panY = clamped[1];
    this.recomputeImeLift();
  }

  private resetViewport(): void {
    this.userAdjustedViewport = false;
    this.getUIContext().animateTo(
      { duration: 160, curve: Curve.EaseOut },
      (): void => {
        this.zoomScale = 1;
        this.panX = 0;
        this.panY = 0;
      },
    );
    this.recomputeImeLift();
  }

  private maybeAutoFocusActiveWindow(): void {
    if (this.userAdjustedViewport || this.containerWidth <= 0 || this.containerHeight <= 0) {
      return;
    }
    const win = this.store.activeWindow;
    if (win === null || win.hwnd === 0 || win.hwnd === this.autoFocusedHwnd) {
      return;
    }
    const focus = computeWindowAutoFocus(
      win.rx,
      win.ry,
      win.rw,
      win.rh,
      this.containerWidth,
      this.containerHeight,
      this.store.streamMeta.width,
      this.store.streamMeta.height,
    );
    if (focus === null) {
      return;
    }
    this.autoFocusedHwnd = win.hwnd;
    this.zoomScale = focus.zoomScale;
    this.panX = focus.panX;
    this.panY = focus.panY;
    this.recomputeImeLift();
  }

  private recomputeImeLift(): void {
    if (!this.keyboardAvoidNoneActive) {
      if (this.imeLiftY !== 0) {
        this.imeLiftY = 0;
      }
      return;
    }
    let nextLift = 0;
    if (this.imeHeightVp > 0 && this.containerWidth > 0 && this.containerHeight > 0) {
      const anchorNormX = this.autoIme.owner !== null
        ? this.autoIme.owner.anchor.x
        : this.lastTapNormX;
      const anchorNormY = this.autoIme.owner !== null
        ? this.autoIme.owner.anchor.y
        : this.lastTapNormY;
      const screenPt = mapStreamToScreen(
        anchorNormX,
        anchorNormY,
        this.containerWidth,
        this.containerHeight,
        this.store.streamMeta.width,
        this.store.streamMeta.height,
        this.zoomScale,
        this.panX,
        this.panY,
      );
      if (screenPt !== null) {
        const focusPt: ViewportPoint = { x: screenPt.x, y: screenPt.y };
        const bar: ViewportRect | null = this.morphBarRect !== null
          ? {
            left: this.morphBarRect.left,
            top: this.morphBarRect.top,
            right: this.morphBarRect.right,
            bottom: this.morphBarRect.bottom,
          }
          : null;
        nextLift = imeViewportShift(
          focusPt,
          this.containerHeight,
          bar,
          this.imeHeightVp,
          IME_VIEWPORT_MARGIN_VP,
        );
      }
    }
    if (Math.abs(nextLift - this.imeLiftY) < 0.5) {
      return;
    }
    this.getUIContext().animateTo(
      { duration: IME_LIFT_DURATION_MS, curve: Curve.EaseOut },
      (): void => {
        this.imeLiftY = nextLift;
      },
    );
  }

  private handleDesktopKey(event: KeyEvent): boolean {
    if (!this.desktopOwnsKeys) {
      return false;
    }
    return dispatchDesktopKey(event, this.inputDevices,
      (scan: number, down: boolean): void => this.store.sendKey(scan, down),
      (id: number, button: number, down: boolean): boolean => {
        const gamepad = this.store.getGamepadController();
        return gamepad !== null && gamepad.onRoutedKey(id, button, down);
      });
  }

  private openInputBar(mode: MorphImeMode): void {
    this.autoIme.manual();
    this.inputBarOpen = true;
    this.pcKeyboardOpen = false;
    this.draftFocused = false;
    this.morphImeMode = mode;
    if (mode === MorphImeMode.Direct) {
      this.directImeShowToken++;
    } else if (mode === MorphImeMode.None && !this.isImeActive) {
      const hostCtx = this.getHostContext();
      if (OnboardingStore.shouldShow(hostCtx, OnboardingModule.MorphKeyboard)) {
        this.showMorphTutorial = true;
      }
    }
    this.recomputeImeLift();
  }

  private closeInputBar(): void {
    this.inputBarOpen = false;
    this.pcKeyboardOpen = false;
    this.morphImeMode = MorphImeMode.None;
    this.draftFocused = false;
    this.imeHeightVp = 0;
    this.autoIme.manual();
    if (this.modMachine !== null) {
      this.modMachine.releaseAll();
      this.refreshModStatesSnapshot();
    }
    this.recomputeImeLift();
    this.scheduleDesktopFocus();
  }

  private toggleKeyboardFromToolbar(): void {
    if (this.inputBarOpen) {
      this.closeInputBar();
    } else {
      this.openInputBar(MorphImeMode.None);
    }
  }

  private handleThreeFingerKeyboard(action: ThreeFingerKeyboardAction): void {
    if (action === ThreeFingerKeyboardAction.CloseBar) {
      this.closeInputBar();
    } else if (action === ThreeFingerKeyboardAction.OpenBarAndDirectIme) {
      this.openInputBar(MorphImeMode.Direct);
    } else {
      this.openInputBar(MorphImeMode.None);
    }
  }

  private sendDraftToRemote(text: string, withEnter: boolean, clearDraft: boolean = true): void {
    const clean = text.replace(MORPH_DRAFT_SENTINEL, '');
    if (clean.length > 0) {
      if (this.modMachine !== null && this.modMachine.hasActiveModifier()) {
        this.modMachine.fireModifierChordText(clean);
        this.refreshModStatesSnapshot();
      } else {
        this.store.sendText(clean);
      }
    }
    if (withEnter) {
      this.fireKeyWithModifiers(Scan.ENTER);
    }
    if (clearDraft) {
      this.draftText = MORPH_DRAFT_SENTINEL;
    }
  }

  private fireKeyWithModifiers(scan: number): void {
    if (this.modMachine !== null) {
      this.modMachine.fireKey(scan);
      this.refreshModStatesSnapshot();
    } else {
      this.store.sendKey(scan, true);
      this.store.sendKey(scan, false);
    }
  }

  private handleMorphShortcutHit(def: MorphShortcutDef): void {
    if (def.modifierScan !== null && this.modMachine !== null) {
      const g = this.modMachine.onModifierDown(def.modifierScan);
      this.modMachine.onModifierUp(def.modifierScan, false, g);
      this.refreshModStatesSnapshot();
      return;
    }
    if (def.mods.length > 0 && this.modMachine !== null) {
      this.modMachine.fireChord(def.mods, def.scan);
      this.refreshModStatesSnapshot();
      return;
    }
    if (def.scan > 0) {
      this.fireKeyWithModifiers(def.scan);
    }
  }

  private triggerRipple(pos: Offset, isRight: boolean): void {
    const now = Date.now();
    const next: TapRippleEvent = {
      id: this.nextRippleId++,
      pos,
      isRight,
      createdMs: now,
    };
    const pruned = this.ripples.filter((r: TapRippleEvent): boolean => now - r.createdMs < TAP_RIPPLE_LIFETIME_MS);
    pruned.push(next);
    this.ripples = pruned;
    if (this.ripplePruneTimer !== -1) {
      clearTimeout(this.ripplePruneTimer);
    }
    this.ripplePruneTimer = setTimeout((): void => {
      this.ripplePruneTimer = -1;
      const cutoff = Date.now();
      this.ripples = this.ripples.filter((r: TapRippleEvent): boolean => cutoff - r.createdMs < TAP_RIPPLE_LIFETIME_MS);
    }, TAP_RIPPLE_LIFETIME_MS + 40);
  }

  private setGamepadTouchClaim(id: number, claimed: boolean): void {
    if (claimed) {
      this.claimedGamepadTouchIds.add(id);
    } else {
      this.claimedGamepadTouchIds.delete(id);
    }
  }

  private resetVirtualGamepadState(): void {
    this.claimedGamepadTouchIds.clear();
    this.vgButtons = 0;
    this.vgLt = 0;
    this.vgRt = 0;
    this.vgLx = 0;
    this.vgLy = 0;
    this.vgRx = 0;
    this.vgRy = 0;
    this.store.updateVirtualGamepadState(0, 0, 0, 0, 0, 0, 0);
  }

  private pushVirtualGamepadState(): void {
    this.store.updateVirtualGamepadState(
      this.vgButtons,
      this.vgLt,
      this.vgRt,
      this.vgLx,
      this.vgLy,
      this.vgRx,
      this.vgRy,
    );
  }

  private requestToggleVirtualGamepad(open: boolean): void {
    if (open && this.store.virtualKbmOpen) {
      this.store.setVirtualKbmOpen(false);
    }
    this.store.setVirtualGamepadOpen(open);
    if (!open) {
      this.gamepadEditing = false;
      this.resetVirtualGamepadState();
    } else {
      const hostCtx = this.getHostContext();
      if (OnboardingStore.shouldShow(hostCtx, OnboardingModule.VirtualGamepad)) {
        this.showGamepadTutorial = true;
      }
    }
  }

  private requestToggleVirtualKbm(open: boolean): void {
    if (open && !this.store.virtualKbmRiskNoticeAcknowledged) {
      this.kbmRiskDialogOpen = true;
      return;
    }
    if (open && this.store.virtualGamepadOpen) {
      this.store.setVirtualGamepadOpen(false);
      this.gamepadEditing = false;
      this.resetVirtualGamepadState();
    }
    this.store.setVirtualKbmOpen(open);
    if (!open) {
      this.kbmEditorOpen = false;
    }
    this.syncKbmRuntime();
  }

  private sendCtrlAltDel(): void {
    this.store.sendKey(Scan.CTRL, true);
    this.store.sendKey(Scan.ALT, true);
    this.store.sendKey(Scan.DELETE, true);
    this.store.sendKey(Scan.DELETE, false);
    this.store.sendKey(Scan.ALT, false);
    this.store.sendKey(Scan.CTRL, false);
  }

  private sendForceQuitMac(): void {
    this.store.sendKey(Scan.WIN, true);
    this.store.sendKey(Scan.ALT, true);
    this.store.sendKey(Scan.ESC, true);
    this.store.sendKey(Scan.ESC, false);
    this.store.sendKey(Scan.ALT, false);
    this.store.sendKey(Scan.WIN, false);
  }

  private closeVirtualDisplayBySlot(slot: number): void {
    const target = this.store.monitors.find((m: MonitorInfo): boolean => m.isVirtual && m.slot === slot);
    if (target !== undefined) {
      this.store.closeVirtualDisplay(target.id);
    }
  }

  private exportKbmShareCodeToClipboard(profile: KbmProfile): void {
    const code = this.store.exportKbmShareCode(profile);
    if (code.length === 0) {
      return;
    }
    try {
      const data = pasteboard.createData(pasteboard.MIMETYPE_TEXT_PLAIN, code);
      pasteboard.getSystemPasteboard().setDataSync(data);
      this.store.showToast(this.strings.kbmStrings.shareCopied);
    } catch {
      this.store.showToast(this.strings.fsClipboardUnavailable);
    }
  }

  private resetKbmBuiltinProfile(id: string): void {
    const builtin = VirtualKbmTemplates.builtinProfiles().find((p: KbmProfile): boolean => p.id === id);
    if (builtin === undefined) {
      return;
    }
    this.store.updateKbmSettings(
      id,
      builtin.cameraMode,
      builtin.sensitivity,
      builtin.opacity,
      builtin.blankTapMode,
      builtin.gyroMode,
      builtin.gyroSensitivity,
    );
  }

  private addMorphCustomKey(def: MorphShortcutDef): void {
    if (this.morphPrefsStore === null) {
      return;
    }
    const keySet = morphKeySet(this.store.hostMac);
    const nextCustom = this.morphCustomKeys.filter((k: MorphShortcutDef): boolean => k.id !== def.id);
    nextCustom.push(def);
    const nextOrder = this.morphOrder.includes(def.id) ? this.morphOrder.slice() : [...this.morphOrder, def.id];
    this.morphCustomKeys = nextCustom;
    this.morphOrder = nextOrder;
    keySet.saveCustomKeys(this.morphPrefsStore, nextCustom);
    keySet.saveOrder(this.morphPrefsStore, nextOrder);
  }

  private deleteMorphCustomKey(id: string): void {
    if (this.morphPrefsStore === null) {
      return;
    }
    const keySet = morphKeySet(this.store.hostMac);
    const nextCustom = this.morphCustomKeys.filter((k: MorphShortcutDef): boolean => k.id !== id);
    const nextOrder = this.morphOrder.filter((item: string): boolean => item !== id);
    this.morphCustomKeys = nextCustom;
    this.morphOrder = nextOrder;
    keySet.saveCustomKeys(this.morphPrefsStore, nextCustom);
    keySet.saveOrder(this.morphPrefsStore, nextOrder);
  }

  private updateMorphOrder(nextOrder: string[]): void {
    this.morphOrder = nextOrder.slice();
    if (this.morphPrefsStore !== null) {
      morphKeySet(this.store.hostMac).saveOrder(this.morphPrefsStore, this.morphOrder);
    }
  }

  private updateMorphWidthPct(pct: number): void {
    const clamped = clampMorphWidthPct(pct);
    this.morphWidthPct = clamped;
    if (this.morphPrefsStore !== null) {
      this.morphPrefsStore.putNumber(WINDOWS_MORPH_KEY_WIDTH_PCT, clamped);
    }
  }

  private resetMorphDefault(): void {
    const keySet = morphKeySet(this.store.hostMac);
    this.morphCustomKeys = [];
    this.morphOrder = keySet.defaultIds.slice();
    this.morphWidthPct = DEFAULT_MORPH_WIDTH_PCT;
    if (this.morphPrefsStore !== null) {
      keySet.saveCustomKeys(this.morphPrefsStore, []);
      keySet.saveOrder(this.morphPrefsStore, this.morphOrder);
      this.morphPrefsStore.putNumber(WINDOWS_MORPH_KEY_WIDTH_PCT, DEFAULT_MORPH_WIDTH_PCT);
    }
  }

  private handleBackPress(): boolean {
    if (this.showTouchTutorial) {
      this.showTouchTutorial = false;
      OnboardingStore.markSeen(this.getHostContext(), OnboardingModule.FullscreenTouch);
      return true;
    }
    if (this.showMorphTutorial) {
      this.showMorphTutorial = false;
      OnboardingStore.markSeen(this.getHostContext(), OnboardingModule.MorphKeyboard);
      return true;
    }
    if (this.showGamepadTutorial) {
      this.showGamepadTutorial = false;
      OnboardingStore.markSeen(this.getHostContext(), OnboardingModule.VirtualGamepad);
      return true;
    }
    if (this.kbmRiskDialogOpen) {
      this.kbmRiskDialogOpen = false;
      return true;
    }
    if (this.unlockDialogOpen) {
      this.unlockPassword = '';
      this.unlockDialogOpen = false;
      return true;
    }
    if (this.kbmEditorOpen) {
      this.kbmEditorOpen = false;
      this.syncKbmRuntime();
      return true;
    }
    if (this.gamepadEditing) {
      this.gamepadEditing = false;
      return true;
    }
    if (this.menuExpanded) {
      this.menuExpanded = false;
      return true;
    }
    if (this.pcKeyboardOpen) {
      this.pcKeyboardOpen = false;
      return true;
    }
    if (this.morphImeMode !== MorphImeMode.None) {
      this.morphImeMode = MorphImeMode.None;
      this.draftFocused = false;
      this.imeHeightVp = 0;
      this.recomputeImeLift();
      return true;
    }
    if (this.inputBarOpen) {
      this.closeInputBar();
      return true;
    }
    if (this.store.virtualKbmOpen) {
      this.requestToggleVirtualKbm(false);
      return true;
    }
    if (this.store.virtualGamepadOpen) {
      this.requestToggleVirtualGamepad(false);
      return true;
    }
    this.onExitToHub();
    return true;
  }

  @Builder
  private buildUnlockDialog() {
    Stack({ alignContent: Alignment.Center }) {
      Column()
        .width('100%')
        .height('100%')
        .backgroundColor('#99000000')
        .onClick(() => {
          this.unlockPassword = '';
          this.unlockDialogOpen = false;
        })

      Column() {
        FloatingGlass({
          backdrop: this.activeBackdrop,
          cornerRadius: RcRadii.sheet,
          darkOverlay: true,
          elevation: 18,
        }) {
          Column({ space: 14 }) {
            Text(this.strings.isEn ? 'Unlock Remote Computer' : '解锁远端电脑')
              .fontSize(17)
              .fontWeight(FontWeight.Medium)
              .fontColor(DarkRcPalette.label)
              .width('100%')

            Text(this.strings.isEn
              ? 'Enter the login password. If it is only a passwordless screensaver, close this dialog and tap the screen.'
              : '请输入系统解锁密码。若对方仅处于无密码屏保，可关闭后直接点击画面唤醒。')
              .fontSize(13)
              .lineHeight(19)
              .fontColor(DarkRcPalette.label2)
              .width('100%')

            TextInput({
              placeholder: this.strings.isEn ? 'Password' : '输入解锁密码',
              text: this.unlockPassword,
            })
              .type(InputType.Password)
              .fontColor(DarkRcPalette.label)
              .placeholderColor(DarkRcPalette.label3)
              .backgroundColor('#22FFFFFF')
              .borderRadius(RcRadii.card)
              .width('100%')
              .onChange((val: string): void => {
                this.unlockPassword = val;
              })
              .onSubmit((): void => {
                const secret: string = this.unlockPassword;
                if (secret.length > 0) {
                  this.unlockPassword = '';
                  this.unlockDialogOpen = false;
                  this.store.unlockWithSecret(secret, false, false);
                }
              })

            Row({ space: 10 }) {
              LiquidRowPillButton({
                text: this.strings.isEn ? 'Cancel' : '取消',
                pillStyle: PillButtonStyle.Secondary,
                darkOverlay: true,
                onAction: () => {
                  this.unlockPassword = '';
                  this.unlockDialogOpen = false;
                },
                onHaptic: () => this.playUiHaptic(),
              })
                .layoutWeight(1)

              LiquidRowPillButton({
                text: this.strings.isEn ? 'Unlock' : '解锁',
                pillStyle: PillButtonStyle.Primary,
                darkOverlay: true,
                onAction: () => {
                  const secret: string = this.unlockPassword;
                  if (secret.length > 0) {
                    this.unlockPassword = '';
                    this.unlockDialogOpen = false;
                    this.store.unlockWithSecret(secret, false, false);
                  }
                },
                onHaptic: () => this.playUiHaptic(),
              })
                .layoutWeight(1)
            }
            .width('100%')
          }
          .padding(20)
          .width('100%')
        }
      }
      .width('86%')
      .constraintSize({ maxWidth: 420 })
    }
    .width('100%')
    .height('100%')
  }

  @Builder
  private buildKbmRiskNoticeDialog() {
    Stack({ alignContent: Alignment.Center }) {
      Column()
        .width('100%')
        .height('100%')
        .backgroundColor('#99000000')
        .onClick(() => {
          this.kbmRiskDialogOpen = false;
        })

      Column() {
        FloatingGlass({
          backdrop: this.activeBackdrop,
          cornerRadius: RcRadii.sheet,
          darkOverlay: true,
          elevation: 18,
        }) {
          Column({ space: 14 }) {
            Text(this.strings.kbmStrings.riskNoticeTitle)
              .fontSize(17)
              .fontWeight(FontWeight.Medium)
              .fontColor(DarkRcPalette.label)
              .width('100%')

            Text(this.strings.kbmStrings.riskNoticeBody)
              .fontSize(13.5)
              .lineHeight(20)
              .fontColor(DarkRcPalette.label2)
              .width('100%')

            Row({ space: 10 }) {
              LiquidRowPillButton({
                text: this.strings.kbmStrings.riskNoticeCancel,
                pillStyle: PillButtonStyle.Secondary,
                darkOverlay: true,
                onAction: () => {
                  this.kbmRiskDialogOpen = false;
                },
                onHaptic: () => this.playUiHaptic(),
              })
                .layoutWeight(1)

              LiquidRowPillButton({
                text: this.strings.kbmStrings.riskNoticeConfirm,
                pillStyle: PillButtonStyle.Primary,
                darkOverlay: true,
                onAction: () => {
                  this.kbmRiskDialogOpen = false;
                  this.store.acknowledgeVirtualKbmRiskNotice();
                  this.requestToggleVirtualKbm(true);
                },
                onHaptic: () => this.playUiHaptic(),
              })
                .layoutWeight(1)
            }
            .width('100%')
          }
          .padding(20)
          .width('100%')
        }
      }
      .width('86%')
      .constraintSize({ maxWidth: 420 })
    }
    .width('100%')
    .height('100%')
  }

  build() {
    Stack({ alignContent: Alignment.TopStart }) {
      // ================================================================
      // LAYER 1 — VIDEO (outer imeLiftY Stack -> inner zoom/pan Stack -> VideoSurface)
      // ================================================================
      Stack({ alignContent: Alignment.Center }) {
        Stack({ alignContent: Alignment.Center }) {
          VideoSurface({
            streamWidth: this.store.streamMeta.width,
            streamHeight: this.store.streamMeta.height,
            layer: AppLayer.Fullscreen,
            surfaceKey: 'rc_v2_fullscreen_video_surface',
            onAttachSurface: (layer: AppLayer, surfaceId: string): boolean => {
              return this.store.attachSurface(layer, surfaceId);
            },
            onDetachSurface: (layer: AppLayer, surfaceId: string): void => {
              this.store.detachSurface(layer, surfaceId);
            },
            zoomScale: 1,
            panX: 0,
            panY: 0,
            cornerRadius: 0,
            outsideColor: '#FF000000',
            occluded: this.isSurfaceOccluded,
          })
        }
        .width('100%')
        .height('100%')
        .scale({ x: this.zoomScale, y: this.zoomScale })
        .translate({ x: this.panX, y: this.panY })
        .hitTestBehavior(HitTestMode.None)
      }
      .width('100%')
      .height('100%')
      .translate({ y: this.effectiveImeLiftY })
      .hitTestBehavior(HitTestMode.None)

      // ================================================================
      // LAYER 2 — INPUT & GESTURES
      // ================================================================
      FullscreenGestures({
        gesturesEnabled: (!this.store.virtualKbmOpen ||
            this.activeKbmProfile.cameraMode === KbmCameraMode.PASSTHROUGH ||
            this.kbmCursorUnlocked) &&
          !this.kbmEditorOpen &&
          !this.gamepadEditing &&
          !(this.store.virtualGamepadOpen && this.gamepadLayout.effectiveLockTouch),
        connected: this.isConnected,
        desktopOwnsKeys: this.desktopOwnsKeys,
        touchMode: this.store.touchMode,
        hostSupportsNativeTouch: this.store.hostSupportsMultiTouch,
        nativeMultiTouchEnabled: this.store.nativeMultiTouch,
        allowDirectMultiTouch: true,
        menuExpanded: this.menuExpanded,
        virtualKbmOpen: this.store.virtualKbmOpen,
        imeActive: this.isImeActive,
        sheetCoveringDesktop: this.isSheetCoveringDesktop,
        inputBarOpen: this.inputBarOpen,
        hasActiveModifiers: this.hasActiveModifiers,
        externalMouseActive: this.externalMouseActive,
        streamMeta: this.store.streamMeta,
        hostCursor: this.hostCursorSnapshot,
        feedbackPrefs: this.store.feedbackPrefs,
        zoomScale: this.zoomScale,
        panX: this.panX,
        panY: this.panY,
        imeLiftY: this.effectiveImeLiftY,
        cursorNormX: this.cursorNormX,
        cursorNormY: this.cursorNormY,
        cursorMetaKind: this.cursorStore.cursorMetaKind,
        cursorVisible: this.cursorStore.posVisible && this.cursorStore.shapeVisible,
        focusId: DEFAULT_GESTURES_FOCUS_ID,
        gameMouse: this.gameMouse,
        autoIme: this.autoIme,
        controller: this.gesturesController,
        blockedRect: (!this.inputBarOpen && !this.kbmEditorOpen && !this.gamepadEditing) ? this.capsuleRect : null,
        isTouchClaimed: (id: number): boolean =>
          this.claimedGamepadTouchIds.has(id) || this.claimedKbmTouchIds.has(id),
        queryImeGesture: (): number | null => {
          return this.canProbeAutoIme() ? this.autoIme.interaction : null;
        },
        onViewportChange: (zoom: number, px: number, py: number): void => {
          this.updateViewport(zoom, px, py);
        },
        onCursorNormChange: (nx: number, ny: number): void => {
          this.cursorNormX = nx;
          this.cursorNormY = ny;
        },
        onLastTapNormChange: (nx: number, ny: number): void => {
          this.lastTapNormX = nx;
          this.lastTapNormY = ny;
          this.recomputeImeLift();
        },
        onMouseMove: (nx: number, ny: number): void => {
          const ix: number = Math.round(Math.max(0, Math.min(1, nx)) * 65535);
          const iy: number = Math.round(Math.max(0, Math.min(1, ny)) * 65535);
          this.store.sendMouseMove(ix, iy);
        },
        onMouseButton: (button: number, down: boolean): void => {
          if (down && this.modMachine !== null) {
            this.modMachine.promoteHeldModifiersForChord();
            this.refreshModStatesSnapshot();
          }
          this.store.sendMouseButton(button, down);
          if (!down && this.modMachine !== null) {
            this.modMachine.releaseArmed();
            this.refreshModStatesSnapshot();
          }
        },
        onPen: (
          kind: number,
          nx: number,
          ny: number,
          pressure: number,
          tiltX: number,
          tiltY: number,
          flags: number,
        ): void => {
          const ix: number = Math.round(Math.max(0, Math.min(1, nx)) * 65535);
          const iy: number = Math.round(Math.max(0, Math.min(1, ny)) * 65535);
          const ip: number = Math.round(Math.max(0, Math.min(1, pressure)) * 1024);
          this.store.sendPen(
            Math.trunc(kind),
            ix,
            iy,
            ip,
            Math.round(Math.max(-90, Math.min(90, tiltX))),
            Math.round(Math.max(-90, Math.min(90, tiltY))),
            Math.trunc(flags),
          );
        },
        onWheel: (delta: number, horizontal: boolean): void => {
          if (this.modMachine !== null) {
            this.modMachine.promoteHeldModifiersForChord();
            this.refreshModStatesSnapshot();
          }
          this.store.sendWheel(delta, horizontal);
        },
        onSendTouchFrame: (words: Int32Array): void => {
          this.store.sendTouchFrame(Array.from(words));
        },
        onConfirmedTapUp: (gesture: number | null, anchor: Offset): void => {
          const confirmed: boolean =
            this.canProbeAutoIme() &&
            this.autoIme.confirm(gesture, { x: anchor.x, y: anchor.y }, Date.now(), (): number => {
              const seq = this.nextImeSeq++;
              this.store.imeTapUp(seq);
              return seq;
            });
          if (!confirmed) {
            this.store.sendMouseButton(0, false);
            if (this.modMachine !== null) {
              this.modMachine.releaseArmed();
              this.refreshModStatesSnapshot();
            }
          }
        },
        onReleaseModifiers: (): void => {
          if (this.modMachine !== null) {
            this.modMachine.releaseArmed();
            this.refreshModStatesSnapshot();
          }
        },
        onThreeFingerKeyboard: (action: ThreeFingerKeyboardAction): void => {
          this.handleThreeFingerKeyboard(action);
        },
        onMenuExpandedChange: (expanded: boolean): void => {
          this.menuExpanded = expanded;
        },
        onExternalMouseActiveChange: (active: boolean): void => {
          this.externalMouseActive = active;
        },
        onTrackpadRevealedCursor: (): void => {
          this.trackpadMoved = true;
        },
        onCapsuleDimmed: (): void => {
          this.capsuleDimTrigger++;
        },
        onUserAdjustedViewport: (): void => {
          this.userAdjustedViewport = true;
        },
        onHaptic: (heavy: boolean, isDirect: boolean): void => {
          this.playHaptic(
            isDirect ? this.store.feedbackPrefs.directHaptic : this.store.feedbackPrefs.trackpadHaptic,
            false,
            heavy ? KbmHapticCue.TRIGGER_HEAVY : KbmHapticCue.KEY_CLICK,
          );
        },
        onNativeTouchHoldHaptic: (): void => {
          this.playHaptic(this.store.feedbackPrefs.nativeTouchHaptic, false, KbmHapticCue.TRIGGER_HEAVY);
        },
        onStartLongPressRing: (pos: Offset, durationMs: number): void => {
          this.longPressPos = pos;
          this.longPressDurationMs = durationMs;
          this.longPressSeq++;
        },
        onCancelLongPressRing: (): void => {
          this.longPressPos = null;
        },
        onDirectHoldArmedPos: (pos: Offset | null): void => {
          this.directHoldArmedPos = pos;
        },
        onDirectDragPos: (pos: Offset | null): void => {
          this.directDragPos = pos;
        },
        onTriggerRipple: (pos: Offset, isRight: boolean): void => {
          this.triggerRipple(pos, isRight);
        },
        onReleaseAllKeys: (): void => {
          if (this.modMachine !== null) {
            this.modMachine.releaseAll();
            this.refreshModStatesSnapshot();
          }
          this.store.releaseAll();
        },
        onContainerSizeChange: (size: IntSize): void => {
          this.containerWidth = size.width;
          this.containerHeight = size.height;
          this.clampWheelOffset(this.wheelOffsetX, this.wheelOffsetY);
          this.loadGamepadLayout(size.height >= size.width);
          this.updateViewport(this.zoomScale, this.panX, this.panY);
          this.maybeAutoFocusActiveWindow();
          this.syncKbmRuntime();
        },
      })

      // ================================================================
      // LAYER 3 — OVERLAYS & HUD
      // ================================================================
      CursorOverlay({
        containerWidth: this.containerWidth,
        containerHeight: this.containerHeight,
        streamWidth: this.store.streamMeta.width,
        streamHeight: this.store.streamMeta.height,
        activeMonitor: this.activeMonitor,
        zoomScale: this.zoomScale,
        panX: this.panX,
        panY: this.panY + this.effectiveImeLiftY,
        touchMode: this.store.touchMode,
        localCursorX: this.cursorNormX,
        localCursorY: this.cursorNormY,
        externalMouseActive: this.externalMouseActive,
        cursorMode: this.cursorModeValue,
      })

      FullscreenTapRippleOverlay({
        ripples: this.ripples,
        touchMode: this.store.touchMode,
        longPressPos: this.longPressPos,
        longPressDurationMs: this.longPressDurationMs,
        longPressSeq: this.longPressSeq,
        directHoldArmedPos: this.directHoldArmedPos,
        directDragPos: this.directDragPos,
      })

      StatsHudBadge({
        visible: this.store.quality.showStatsHud && this.isConnected,
        pathOverride: this.store.activeDevice !== null ? this.store.activeDevice.path : '',
        vpnDegraded: this.store.proxyVpnActive,
        backdrop: this.activeBackdrop,
      })

      if (this.showPanJoystick) {
        Stack({ alignContent: Alignment.BottomStart }) {
          VirtualPanJoystick({
            visible: true,
            outerSizeVp: this.joyOuterSizeVp,
            backdrop: this.activeBackdrop,
            onPanVelocity: (nx: number, ny: number, dtSec: number): void => {
              const cw = Math.max(1, this.containerWidth > 0 ? this.containerWidth : this.env.windowWidthVp);
              const ch = Math.max(1, this.containerHeight > 0 ? this.containerHeight : this.env.windowHeightVp);
              const maxSpeed = Math.max(cw, ch) * 0.92;
              const dx = -nx * maxSpeed * dtSec;
              const dy = -ny * maxSpeed * dtSec;
              if (dx !== 0 || dy !== 0) {
                this.userAdjustedViewport = true;
                const prevPanX = this.panX;
                const prevPanY = this.panY;
                this.updateViewport(this.zoomScale, prevPanX + dx, prevPanY + dy);
                if (this.store.touchMode === TouchMode.Trackpad) {
                  const actualDx = this.panX - prevPanX;
                  const actualDy = this.panY - prevPanY;
                  const rect = computeVideoRect(
                    cw,
                    ch,
                    this.store.streamMeta.width,
                    this.store.streamMeta.height,
                  );
                  const vidW = rect !== null ? rect[0] : cw;
                  const vidH = rect !== null ? rect[1] : ch;
                  const effW = Math.max(1, vidW * this.zoomScale);
                  const effH = Math.max(1, vidH * this.zoomScale);
                  this.cursorNormX = Math.max(0, Math.min(1, this.cursorNormX - actualDx / effW));
                  this.cursorNormY = Math.max(0, Math.min(1, this.cursorNormY - actualDy / effH));
                  const nowMs = Date.now();
                  if (nowMs - this.lastJoyMouseSyncMs >= 16) {
                    this.store.sendMouseMove(
                      Math.round(this.cursorNormX * 65535),
                      Math.round(this.cursorNormY * 65535),
                    );
                    this.lastJoyMouseSyncMs = nowMs;
                  }
                }
              }
            },
            onRelease: (): void => {
              if (this.store.touchMode === TouchMode.Trackpad) {
                this.store.sendMouseMove(
                  Math.round(this.cursorNormX * 65535),
                  Math.round(this.cursorNormY * 65535),
                );
              }
            },
            onHaptic: (): void => this.playKeyWheelHaptic(),
          })
        }
        .width('100%')
        .height('100%')
        .padding({
          left: this.wheelSidePadVp + this.env.safeLeft,
          bottom: this.wheelBottomPadVp + this.env.safeBottom,
        })
        .hitTestBehavior(HitTestMode.None)
      }

      if (this.showScrollWheel) {
        Stack({ alignContent: Alignment.BottomEnd }) {
          VirtualScrollWheel({
            visible: true,
            outerSizeVp: this.wheelOuterSizeVp,
            dragging: this.wheelDragging,
            backdrop: this.activeBackdrop,
            onScrollStart: (): void => {
              if (this.store.touchMode === TouchMode.Direct) {
                const ix: number = Math.round(Math.max(0, Math.min(1, this.lastTapNormX)) * 65535);
                const iy: number = Math.round(Math.max(0, Math.min(1, this.lastTapNormY)) * 65535);
                this.store.sendMouseMove(ix, iy);
              }
            },
            onWheel: (delta: number, horizontal: boolean): void => {
              this.store.sendWheel(delta, horizontal);
            },
            onHaptic: (): void => this.playHaptic(
              this.store.feedbackPrefs.keyboardWheelHaptic,
              false,
              KbmHapticCue.WHEEL_TICK,
            ),
            onCenterDragStart: (windowX: number, windowY: number): void => {
              this.wheelDragging = true;
              this.wheelDragStartWinX = windowX;
              this.wheelDragStartWinY = windowY;
              this.wheelDragStartOffX = this.wheelOffsetX;
              this.wheelDragStartOffY = this.wheelOffsetY;
            },
            onCenterDrag: (windowX: number, windowY: number): void => {
              this.clampWheelOffset(
                this.wheelDragStartOffX + (windowX - this.wheelDragStartWinX),
                this.wheelDragStartOffY + (windowY - this.wheelDragStartWinY),
              );
            },
            onCenterDragEnd: (): void => {
              this.wheelDragging = false;
            },
          })
            .offset({ x: this.wheelOffsetX, y: this.wheelOffsetY })
        }
        .width('100%')
        .height('100%')
        .padding({
          right: this.wheelSidePadVp + this.env.safeRight,
          bottom: this.wheelBottomPadVp + this.env.safeBottom,
        })
        .hitTestBehavior(HitTestMode.None)
      }

      if (this.store.virtualGamepadOpen) {
        VirtualGamepadOverlay({
          layout: this.gamepadLayout,
          editing: this.gamepadEditing,
          backdrop: this.activeBackdrop,
          onButton: (mask: number, pressed: boolean): void => {
            if (pressed) {
              this.vgButtons = this.vgButtons | mask;
            } else {
              this.vgButtons = this.vgButtons & (~mask);
            }
            this.pushVirtualGamepadState();
          },
          onLeftTrigger: (value: number): void => {
            this.vgLt = value;
            this.pushVirtualGamepadState();
          },
          onRightTrigger: (value: number): void => {
            this.vgRt = value;
            this.pushVirtualGamepadState();
          },
          onLeftStick: (x: number, y: number): void => {
            this.vgLx = x;
            this.vgLy = y;
            this.pushVirtualGamepadState();
          },
          onRightStick: (x: number, y: number): void => {
            this.vgRx = x;
            this.vgRy = y;
            this.pushVirtualGamepadState();
          },
          onLayoutChange: (next: VirtualGamepadLayoutConfig): void => {
            this.saveGamepadLayout(next);
          },
          onExitEdit: (): void => {
            this.gamepadEditing = false;
          },
          onHaptic: (level: HapticLevel): void => {
            this.playHaptic(level);
          },
          onClaimTouch: (id: number, claimed: boolean): void => this.setGamepadTouchClaim(id, claimed),
        })
      }

      if (this.store.virtualKbmOpen && !this.kbmEditorOpen) {
        VirtualKbmOverlay({
          profile: this.activeKbmProfile,
          isPortrait: this.isPortrait,
          pillPos: this.activeKbmPillPos,
          gyroActive: this.kbmGyroActive,
          engine: this.kbmEngine,
          haptics: this.hapticsPlayer,
          backdrop: this.activeBackdrop,
          onPillPosChange: (pos: KbmPillPos): void => {
            this.store.saveKbmPillPos(this.isPortrait, pos);
          },
          onToggleManualCursorUnlock: (): void => {
            if (this.kbmEngine !== null) {
              this.kbmCursorUnlocked = this.kbmEngine.getSnapshot().effectiveCursorUnlocked;
            }
          },
          onCursorUnlockedChange: (unlocked: boolean): void => {
            this.kbmCursorUnlocked = unlocked;
          },
          onOpenEditor: (): void => {
            this.kbmEditorOpenedPortrait = this.isPortrait;
            this.kbmEditorOpen = true;
            this.syncKbmRuntime();
          },
          onHaptic: (level: KbmControlHaptic, cue?: KbmHapticCue): void => {
            this.hapticsPlayer.play(level, cue);
          },
          onClaimTouch: (id: number, claimed: boolean): void => {
            if (claimed) {
              this.claimedKbmTouchIds.add(id);
            } else {
              this.claimedKbmTouchIds.delete(id);
            }
          },
        })
      }

      if (this.kbmEditorOpen) {
        VirtualKbmEditor({
          profile: this.activeKbmProfile,
          isPortrait: this.isPortrait,
          pillPos: this.activeKbmPillPos,
          backdrop: this.activeBackdrop,
          haptics: this.hapticsPlayer,
          onSave: (landscape: KbmControl[], portrait: KbmControl[], pillPos: KbmPillPos | null): void => {
            const activeId = this.activeKbmProfile.id;
            const suffix = this.strings.kbmStrings.isEn ? ' (Custom)' : '（自定义）';
            const first = this.store.updateKbmLayout(activeId, false, landscape, suffix);
            const targetId = first !== null ? first.id : activeId;
            this.store.updateKbmLayout(targetId, true, portrait, suffix);
            if (pillPos !== null) {
              this.store.saveKbmPillPos(this.kbmEditorOpenedPortrait, pillPos);
            }
            this.kbmEditorOpen = false;
            this.syncKbmRuntime();
          },
          onCancel: (): void => {
            this.kbmEditorOpen = false;
            this.syncKbmRuntime();
          },
          onHaptic: (level: KbmControlHaptic, cue?: KbmHapticCue): void => {
            this.hapticsPlayer.play(level, cue);
          },
        })
      }

      // Hidden zero-draft Direct IME sink
      RemoteDirectImeSink({
        active: this.morphImeMode === MorphImeMode.Direct && !this.pcKeyboardOpen,
        suspendDirectIme: this.draftFocused || this.isSheetCoveringDesktop,
        hasHardwareKeyboard: this.hasHardwareKeyboard,
        modifierActive: this.hasActiveModifiers,
        showToken: this.directImeShowToken,
        hostWindow: this.hostWindow,
        onCommitText: (text: string, withEnter: boolean): void => {
          this.sendDraftToRemote(text, withEnter, false);
        },
        onKey: (scan: number): void => {
          this.fireKeyWithModifiers(scan);
        },
        onModifierChordText: (text: string): void => {
          if (this.modMachine !== null) {
            this.modMachine.fireModifierChordText(text);
            this.refreshModStatesSnapshot();
          } else {
            this.store.sendText(text);
          }
        },
        onFocused: (): void => {
          this.recomputeImeLift();
        },
        onBlurred: (): void => {
          this.recomputeImeLift();
        },
        onImeHeightChange: (heightVp: number): void => {
          this.imeHeightVp = heightVp;
          this.recomputeImeLift();
        },
        onImeHiddenByUser: (): void => {
          if (this.pcKeyboardOpen || imeDismissDelayMs(Date.now(), this.imeSwitchSuppressUntilMs) > 0) {
            return;
          }
          if (this.inputBarOpen && this.morphImeMode !== MorphImeMode.None) {
            this.closeInputBar();
            return;
          }
          this.autoIme.manual();
          if (this.morphImeMode === MorphImeMode.Direct) {
            this.morphImeMode = MorphImeMode.None;
          }
          this.imeHeightVp = 0;
          this.recomputeImeLift();
        },
        onBackPressedPreIme: (): void => {
          this.handleBackPress();
        },
      })

      // Docked PC / Mac full key bar
      if (this.pcKeyboardOpen && !this.kbmEditorOpen && !this.gamepadEditing) {
        Column() {
          Blank()
            .hitTestBehavior(HitTestMode.None)
          RemoteKeyBar({
            compact: this.isPortrait,
            phoneKeyboardOn: this.morphImeMode === MorphImeMode.Direct,
            pcKeyboardOpen: this.pcKeyboardOpen,
            hasHardwareKeyboard: this.hasHardwareKeyboard,
            modStates: this.modStates,
            activeTab: this.activeKbTab,
            suspendDirectIme: this.isSheetCoveringDesktop,
            macHost: this.store.hostMac,
            hostWindow: this.hostWindow,
            onModifierDown: (scan: number): number => {
              return this.modMachine !== null ? this.modMachine.onModifierDown(scan) : 0;
            },
            onModifierUp: (scan: number, canceled: boolean, gesture: number): void => {
              if (this.modMachine !== null) {
                this.modMachine.onModifierUp(scan, canceled, gesture);
                this.refreshModStatesSnapshot();
              }
            },
            onCollapse: (): void => {
              this.pcKeyboardOpen = false;
            },
            onToggleModifier: (scan: number): void => {
              if (this.modMachine !== null) {
                const g = this.modMachine.onModifierDown(scan);
                this.modMachine.onModifierUp(scan, false, g);
                this.refreshModStatesSnapshot();
              }
            },
            onKey: (scan: number): void => {
              this.fireKeyWithModifiers(scan);
            },
            onSendDraft: (text: string, withEnter: boolean): void => {
              this.sendDraftToRemote(text, withEnter);
            },
            onModifierChordText: (text: string): void => {
              if (this.modMachine !== null) {
                this.modMachine.fireModifierChordText(text);
                this.refreshModStatesSnapshot();
              }
            },
            onDraftFocused: (): void => {
              this.draftFocused = true;
            },
            onDraftBlurred: (): void => {
              this.draftFocused = false;
            },
            onTogglePhoneKeyboard: (): void => {
              this.pcKeyboardOpen = false;
              this.openInputBar(MorphImeMode.Direct);
            },
            onTogglePcKeyboard: (): void => {
              this.pcKeyboardOpen = false;
            },
            onImeHeightChange: (heightVp: number): void => {
              this.imeHeightVp = heightVp;
              this.recomputeImeLift();
            },
            onImeHiddenByUser: (): void => {
              this.imeHeightVp = 0;
              this.recomputeImeLift();
            },
            onBackPressedPreIme: (): void => {
              this.handleBackPress();
            },
            onHaptic: (): void => this.playKeyWheelHaptic(),
          })
        }
        .width('100%')
        .height('100%')
        .hitTestBehavior(HitTestMode.None)
      }

      // Floating Morph Keyboard Bar
      if (this.inputBarOpen && !this.kbmEditorOpen && !this.gamepadEditing) {
        Column() {
          MorphKeyboardBar({
            isWide: this.isWideLayout,
            isPhoneLandscape: this.isPhoneLandscape,
            draftText: this.draftText,
            imeMode: this.morphImeMode,
            pcKeyboardOpen: this.pcKeyboardOpen,
            shortcutOrder: this.morphOrder,
            customKeys: this.morphCustomKeys,
            modStates: this.modStates,
            draftInputId: MORPH_DRAFT_INPUT_ID,
            maxWidthVp: this.morphMaxWidthVp,
            macHost: this.store.hostMac,
            onModifierDown: (scan: number): number => {
              return this.modMachine !== null ? this.modMachine.onModifierDown(scan) : 0;
            },
            onModifierUp: (scan: number, canceled: boolean, gesture: number): void => {
              if (this.modMachine !== null) {
                this.modMachine.onModifierUp(scan, canceled, gesture);
                this.refreshModStatesSnapshot();
              }
            },
            onDraftTextChange: (nextText: string): void => {
              this.draftText = nextText;
            },
            onBackToCapsule: (): void => {
              this.closeInputBar();
            },
            onBackToShortcuts: (): void => {
              this.morphImeMode = MorphImeMode.None;
              this.draftFocused = false;
              this.recomputeImeLift();
            },
            onFocusDraftInput: (): void => {
              this.autoIme.manual();
              if (this.morphImeMode !== MorphImeMode.Draft) {
                this.imeSwitchSuppressUntilMs = Date.now() + 450;
              }
              this.pcKeyboardOpen = false;
              this.morphImeMode = MorphImeMode.Draft;
              this.draftFocused = true;
              try {
                this.getUIContext().getFocusController().requestFocus(MORPH_DRAFT_INPUT_ID);
              } catch {
                // Ignore if input is not yet mounted.
              }
            },
            onDraftFocusChanged: (focused: boolean): void => {
              this.draftFocused = focused;
              if (focused) {
                this.autoIme.manual();
                if (this.morphImeMode !== MorphImeMode.Draft) {
                  this.imeSwitchSuppressUntilMs = Date.now() + 450;
                }
                this.pcKeyboardOpen = false;
                this.morphImeMode = MorphImeMode.Draft;
              }
              this.recomputeImeLift();
            },
            onToggleDirectIme: (): void => {
              this.autoIme.manual();
              if (this.morphImeMode === MorphImeMode.Direct) {
                this.morphImeMode = MorphImeMode.None;
              } else {
                if (this.morphImeMode === MorphImeMode.Draft) {
                  this.imeSwitchSuppressUntilMs = Date.now() + 450;
                }
                this.pcKeyboardOpen = false;
                this.draftFocused = false;
                this.morphImeMode = MorphImeMode.Direct;
                this.directImeShowToken++;
              }
              this.recomputeImeLift();
            },
            onSendDraft: (text: string, withEnter: boolean): void => {
              this.sendDraftToRemote(text, withEnter);
            },
            onClearDraft: (): void => {
              this.draftText = MORPH_DRAFT_SENTINEL;
            },
            onEmptyBackspace: (): void => {
              this.fireKeyWithModifiers(Scan.BACKSPACE);
            },
            onHitShortcut: (def: MorphShortcutDef): void => {
              this.handleMorphShortcutHit(def);
            },
            onTogglePcKeyboard: (): void => {
              const nextOpen = !this.pcKeyboardOpen;
              if (nextOpen && this.morphImeMode === MorphImeMode.Direct) {
                this.imeSwitchSuppressUntilMs = Date.now() + 450;
              }
              this.pcKeyboardOpen = nextOpen;
            },
            onGrabBoundsChanged: (rect: MorphRect): void => {
              this.morphBarRect = rect;
              this.recomputeImeLift();
            },
            onDraftBoxBoundsChanged: (_rect: MorphRect): void => {},
            onKeysStripBoundsChanged: (_rect: MorphRect): void => {},
            onHaptic: (): void => this.playKeyWheelHaptic(),
          })
        }
        .width('100%')
        .padding({ top: this.env.safeTop + 8, left: 8, right: 8 })
        .alignItems(HorizontalAlign.Center)
        .hitTestBehavior(HitTestMode.None)
      }

      // Top-level floating capsule toolbar (standalone Rotate button wired to onToggleOrientation)
      if (!this.inputBarOpen && !this.kbmEditorOpen && !this.gamepadEditing) {
        FullscreenToolbar({
          touchMode: this.store.touchMode,
          zoomScale: this.zoomScale,
          inputBarOpen: this.inputBarOpen,
          hasUnsentDraft: this.hasUnsentDraft,
          virtualGamepadOpen: this.store.virtualGamepadOpen,
          virtualKbmOpen: this.store.virtualKbmOpen,
          menuExpanded: this.menuExpanded,
          gamepadPageActive: this.menuExpanded && this.controlCenterInitialPage === ControlCenterPage.Gamepad,
          kbmPageActive: this.menuExpanded && this.controlCenterInitialPage === ControlCenterPage.KeyboardMouse,
          edgeAutoHide: this.edgeAutoHide,
          dimTrigger: this.capsuleDimTrigger,
          backdrop: this.activeBackdrop,
          onBack: (): void => {
            this.onExitToHub();
          },
          onToggleTouchMode: (): void => {
            const next = this.store.touchMode === TouchMode.Trackpad
              ? TouchMode.Direct
              : TouchMode.Trackpad;
            this.store.setTouchMode(next);
            const isEn = this.strings.isEn;
            if (next === TouchMode.Trackpad) {
              this.store.showToast(isEn
                ? 'Trackpad: 1-finger cursor, 2-finger zoom/scroll, or bottom-right wheel'
                : '触控板：单指移光标，双指缩放/滚动，也可按右下轮盘滚动');
            } else if (this.store.nativeMultiTouch && this.store.hostSupportsMultiTouch) {
              this.store.showToast(isEn
                ? 'Native touch: fingers control Windows directly'
                : '原生触控：多指直接操作 Windows');
            } else {
              this.store.showToast(isEn
                ? 'Touch: tap directly, 2-finger zoom/scroll, or bottom-right wheel'
                : '直触：点哪按哪，双指缩放/滚动，也可按右下轮盘滚动');
            }
          },
          onResetZoom: (): void => {
            this.resetViewport();
          },
          onToggleKeyboard: (): void => {
            this.toggleKeyboardFromToolbar();
          },
          onToggleGamepad: (): void => {
            const active = this.menuExpanded && this.controlCenterInitialPage === ControlCenterPage.Gamepad;
            if (active) {
              this.menuExpanded = false;
            } else {
              this.gamepadEditing = false;
              this.kbmEditorOpen = false;
              this.controlCenterInitialPage = ControlCenterPage.Gamepad;
              this.menuExpanded = true;
            }
          },
          onToggleKbm: (): void => {
            const active = this.menuExpanded && this.controlCenterInitialPage === ControlCenterPage.KeyboardMouse;
            if (active) {
              this.menuExpanded = false;
            } else {
              this.gamepadEditing = false;
              this.kbmEditorOpen = false;
              this.controlCenterInitialPage = ControlCenterPage.KeyboardMouse;
              this.menuExpanded = true;
            }
          },
          onRotateScreen: (): void => {
            this.onToggleOrientation();
          },
          onToggleMenu: (): void => {
            this.controlCenterInitialPage = ControlCenterPage.Root;
            this.menuExpanded = !this.menuExpanded;
          },
          onCapsuleRectChange: (x: number, y: number, w: number, h: number): void => {
            this.capsuleRect = (w > 0 && h > 0) ? new GestureBlockedRect(x, y, w, h) : null;
          },
          onHaptic: (): void => this.playUiHaptic(),
        })
      }

      if (!this.menuExpanded && !this.gamepadEditing && !this.store.hostMac && !this.store.gamepadDriverBannerDismissed &&
        (this.store.virtualGamepadOpen || this.store.physicalGamepadCount > 0 ||
          this.store.gamepadDriverStatus === GDRIVER_INSTALLING || this.store.gamepadDriverStatus === GDRIVER_FAILED)) {
        Row() {
          GamepadDriverBanner({
            status: this.store.gamepadDriverStatus,
            errorMsg: this.store.gamepadDriverError,
            backdrop: this.activeBackdrop,
            onInstall: (): void => this.store.installGamepadDriver(),
            onDismiss: (): void => this.store.dismissGamepadDriverBanner(),
            onHaptic: (): void => this.playHaptic(HapticLevel.LIGHT),
            onClaimTouch: (id: number, claimed: boolean): void => this.setGamepadTouchClaim(id, claimed),
          })
        }
        .width('100%')
        .justifyContent(FlexAlign.Center)
        .margin({ top: this.env.safeTop + 60 })
        .hitTestBehavior(HitTestMode.None)
      }

      // Status / lock / reconnect overlay
      FullscreenStatusOverlay({
        phase: this.store.sessionPhase,
        errorMessage: this.store.sessionMessage,
        macPermissionMessage: this.store.hintCode === HINT_MAC_PERMISSION ? this.store.hintMessage : '',
        noDisplay: this.noDisplayActive,
        vdriverStatus: this.store.vdriverStatus,
        vdriverError: this.store.vdriverError,
        hostMac: this.store.hostMac,
        hostLocked: this.store.remoteLocked && !this.lockBannerDismissed,
        canUnlock: this.store.remoteCanUnlock,
        canVaultUnlock: this.store.remoteCanUnlock &&
          this.store.activeDevice !== null &&
          this.store.unlockVaultMeta.has(this.store.activeDevice.id),
        hideBottomBanners: this.pcKeyboardOpen || this.isImeActive || this.isSheetCoveringDesktop,
        backdrop: this.activeBackdrop,
        onReconnect: (): void => {
          if (this.store.activeDevice !== null) {
            this.store.connectDevice(this.store.activeDevice);
          }
        },
        onReturnHub: (): void => {
          this.onExitToHub();
        },
        onInstallVirtualDriver: (): void => {
          this.store.installVirtualDisplayDriver();
        },
        onCreateVirtualDisplay: (): void => {
          this.store.openCreateDisplay(true);
        },
        onDismissLockBanner: (): void => { this.lockBannerDismissed = true; },
        onUnlockWithVault: (): void => {
          if (this.store.activeDevice !== null) {
            this.store.unlockWithVault(this.store.activeDevice.id).catch((): void => {});
          }
        },
        onOpenUnlockDialog: (): void => {
          this.menuExpanded = false;
          this.unlockPassword = '';
          this.unlockDialogOpen = true;
        },
        onHaptic: (): void => this.playUiHaptic(),
      })

      // Fullscreen Control Center drawer
      FullscreenControlCenter({
        visible: this.menuExpanded,
        initialPage: this.controlCenterInitialPage,
        backdrop: this.activeBackdrop,
        deviceName: this.store.activeDevice !== null ? this.store.activeDevice.name : '',
        vpnDegraded: this.store.proxyVpnActive,
        hostMac: this.store.hostMac,
        touchMode: this.store.touchMode,
        nativeMultiTouch: this.store.nativeMultiTouch,
        hostSupportsMultiTouch: this.store.hostSupportsMultiTouch,
        hasOwnRelay: this.store.ownRelayCount > 0,
        edgeAutoHide: this.edgeAutoHide,
        canCaptureMouse: this.gameMouse !== null && this.gameMouse.supported,
        monitors: this.store.monitors,
        currentMonitorIndex: this.store.currentMonitorIndex,
        vdriverStatus: this.store.vdriverStatus,
        vdisplayPref: this.store.vdisplayPref,
        sessionMonitorDpi: this.store.sessionMonitorDpi,
        quality: this.store.quality,
        audio: this.store.audio,
        privacyScreen: this.store.privacyScreen,
        privacyAllowed: this.store.privacyAllowed,
        pendingPrivacy: this.store.pendingPrivacy,
        privacyNotice: this.store.privacyNotice,
        remoteLocked: this.store.remoteLocked,
        remoteCanUnlock: this.store.remoteCanUnlock,
        canVaultUnlock: this.store.remoteCanUnlock &&
          this.store.activeDevice !== null &&
          this.store.unlockVaultMeta.has(this.store.activeDevice.id),
        feedbackPrefs: this.store.feedbackPrefs,
        virtualGamepadOpen: this.store.virtualGamepadOpen,
        gamepadDriverStatus: this.store.gamepadDriverStatus,
        gamepadLayout: this.gamepadLayout,
        virtualKbmOpen: this.store.virtualKbmOpen,
        kbmProfiles: this.store.kbmProfiles,
        kbmActiveProfile: this.activeKbmProfile,
        kbmActiveProfileId: this.store.virtualKbmActiveProfileId,
        gyroSupported: this.kbmGyro !== null ? this.kbmGyro.hasGyroscope : false,
        morphOrder: this.morphOrder,
        morphCustomKeys: this.morphCustomKeys,
        morphWidthPct: this.morphWidthPct,
        onDismiss: (): void => {
          this.menuExpanded = false;
        },
        onDisconnect: (): void => {
          this.menuExpanded = false;
          this.onDisconnect();
        },
        onSelectMonitor: (index: number): void => {
          this.store.selectMonitor(index);
        },
        onSetMonitorDpi: (monitorId: string, dpiPercent: number): void => {
          this.store.setMonitorDpi(monitorId, dpiPercent);
        },
        onSetRememberMonitorDpi: (remember: boolean): void => {
          this.store.setRememberMonitorDpi(remember);
        },
        onOpenCreateDisplay: (): void => {
          this.menuExpanded = false;
          this.store.openCreateDisplay(false);
        },
        onCloseVirtualDisplay: (slot: number): void => {
          this.closeVirtualDisplayBySlot(slot);
        },
        onInstallVirtualDriver: (): void => {
          this.store.installVirtualDisplayDriver();
        },
        onUpdateQuality: (next: QualityPrefs): void => {
          this.store.updateQuality(next);
        },
        onSetRelayOnly: (relayOnly: boolean): void => {
          this.store.setRelayOnly(relayOnly);
        },
        onSetShowStatsHud: (show: boolean): void => {
          this.store.setShowStatsHud(show);
        },
        onToggleAudioEnabled: (): void => {
          this.store.toggleAudioEnabled();
        },
        onSetAudioVolume: (vol: number): void => {
          this.store.setAudioVolume(vol, true);
        },
        onToggleHostAudioMute: (): void => {
          this.store.toggleHostAudioMute();
        },
        onSetHostAudioVolume: (vol: number): void => {
          this.store.setHostAudioVolume(vol, true);
        },
        onSetAudioOptions: (channels: number, lossless: boolean): void => {
          this.store.setAudioOptions(lossless, channels);
        },
        onSetPrivacyScreen: (enabled: boolean): void => {
          this.store.setPrivacyScreen(enabled);
        },
        onSetAutoPrivacy: (enabled: boolean): void => {
          this.store.setAutoPrivacy(enabled);
        },
        onSetPrivacyOverlay: (overlay: boolean): void => {
          this.store.setPrivacyOverlay(overlay);
        },
        onSetLockOnDisconnect: (enabled: boolean): void => {
          this.store.setLockOnDisconnect(enabled);
        },
        onUnlockWithVault: (): void => {
          if (this.store.activeDevice !== null) {
            this.store.unlockWithVault(this.store.activeDevice.id).catch((): void => {});
          }
        },
        onOpenUnlockDialog: (): void => {
          this.menuExpanded = false;
          this.unlockPassword = '';
          this.unlockDialogOpen = true;
        },
        onSendCtrlAltDel: (): void => {
          this.sendCtrlAltDel();
        },
        onSendForceQuitMac: (): void => {
          this.sendForceQuitMac();
        },
        onSetNativeMultiTouch: (enabled: boolean): void => {
          this.store.setNativeMultiTouch(enabled);
        },
        onSetEdgeAutoHide: (enabled: boolean): void => {
          this.edgeAutoHide = enabled;
          CapsuleLayoutStore.saveEdgeAutoHide(this.getHostContext(), enabled);
        },
        onCaptureMouse: (): void => {
          this.menuExpanded = false;
          if (this.gameMouse !== null) {
            this.gameMouse.start((): void => {
              this.store.showToast(this.strings.isEn
                ? 'Game mouse capture is unavailable on this device'
                : '当前设备暂不支持游戏鼠标独占捕获');
            });
          }
        },
        onUpdateFeedbackPrefs: (next: FeedbackPrefs): void => {
          this.store.updateFeedbackPrefs(next);
        },
        onPreviewHaptic: (level: HapticLevel): void => {
          this.playHaptic(level, true);
        },
        onSetVirtualGamepadOpen: (open: boolean): void => {
          this.requestToggleVirtualGamepad(open);
        },
        onOpenGamepadEditor: (): void => {
          this.menuExpanded = false;
          if (!this.store.virtualGamepadOpen) {
            this.requestToggleVirtualGamepad(true);
          }
          this.resetVirtualGamepadState();
          this.gamepadEditing = true;
        },
        onUpdateGamepadLayout: (next: VirtualGamepadLayoutConfig): void => {
          this.saveGamepadLayout(next);
        },
        onInstallGamepadDriver: (): void => {
          this.store.installGamepadDriver();
        },
        onSetVirtualKbmOpen: (open: boolean): void => {
          if (open && !this.store.virtualKbmRiskNoticeAcknowledged) {
            this.menuExpanded = false;
          }
          this.requestToggleVirtualKbm(open);
        },
        onOpenKbmEditor: (): void => {
          this.menuExpanded = false;
          this.kbmEditorOpenedPortrait = this.isPortrait;
          this.kbmEditorOpen = true;
          this.syncKbmRuntime();
        },
        onKbmCameraModeChange: (mode: KbmCameraMode): void => {
          const p = this.activeKbmProfile;
          this.store.updateKbmSettings(p.id, mode, p.sensitivity, p.opacity);
        },
        onKbmBlankTapModeChange: (mode: KbmBlankTapMode): void => {
          this.store.updateKbmBlankTapMode(mode);
        },
        onKbmSensitivityChange: (value: number): void => {
          const p = this.activeKbmProfile;
          this.store.updateKbmSettings(p.id, p.cameraMode, value, p.opacity);
        },
        onKbmOpacityChange: (value: number): void => {
          const p = this.activeKbmProfile;
          this.store.updateKbmSettings(p.id, p.cameraMode, p.sensitivity, value);
        },
        onKbmGyroModeChange: (mode: KbmGyroMode): void => {
          this.store.updateKbmGyro(mode, this.activeKbmProfile.gyroSensitivity);
        },
        onKbmGyroSensitivityChange: (value: number): void => {
          this.store.updateKbmGyro(this.activeKbmProfile.gyroMode, value);
        },
        onSelectKbmProfile: (id: string): void => {
          this.store.selectKbmProfile(id);
        },
        onDuplicateKbmProfile: (id: string): void => {
          const suffix = this.strings.kbmStrings.isEn ? ' (Copy)' : '（副本）';
          this.store.duplicateKbmProfile(id, suffix);
        },
        onRenameKbmProfile: (id: string, name: string): void => {
          this.store.renameKbmProfile(id, name);
        },
        onDeleteKbmProfile: (id: string): void => {
          this.store.deleteKbmProfile(id);
        },
        onResetKbmBuiltin: (id: string): void => {
          this.resetKbmBuiltinProfile(id);
        },
        onExportKbmShareCode: (profile: KbmProfile): void => {
          this.exportKbmShareCodeToClipboard(profile);
        },
        onImportKbmShareCode: (code: string): KbmImportResult => {
          return this.store.importKbmShareCode(code);
        },
        onMorphAddCustomKey: (def: MorphShortcutDef): void => {
          this.addMorphCustomKey(def);
        },
        onMorphDeleteCustomKey: (id: string): void => {
          this.deleteMorphCustomKey(id);
        },
        onMorphWidthPctChange: (pct: number): void => {
          this.updateMorphWidthPct(pct);
        },
        onMorphOrderChange: (nextOrder: string[]): void => {
          this.updateMorphOrder(nextOrder);
        },
        onMorphResetDefault: (): void => {
          this.resetMorphDefault();
        },
        onReplayTutorials: (): void => {
          OnboardingStore.resetAll(this.getHostContext());
          this.menuExpanded = false;
          this.showTouchTutorial = true;
        },
        onShowToast: (message: string): void => {
          this.store.showToast(message);
        },
        onHaptic: (): void => this.playUiHaptic(),
      })

      // Virtual KBM first-time anti-cheat risk notice dialog
      if (this.kbmRiskDialogOpen) {
        this.buildKbmRiskNoticeDialog()
      }

      if (this.unlockDialogOpen && this.store.remoteLocked) {
        this.buildUnlockDialog()
      }

      // Onboarding tutorial overlays
      FullscreenGestureTutorialOverlay({
        visible: this.showTouchTutorial,
        initialMode: this.store.touchMode,
        onSelectMode: (mode: TouchMode): void => {
          this.store.setTouchMode(mode);
        },
        onDismiss: (): void => {
          this.showTouchTutorial = false;
          OnboardingStore.markSeen(this.getHostContext(), OnboardingModule.FullscreenTouch);
        },
        onHaptic: (): void => this.playUiHaptic(),
      })

      MorphKeyboardTutorialOverlay({
        visible: this.showMorphTutorial,
        onDismiss: (): void => {
          this.showMorphTutorial = false;
          OnboardingStore.markSeen(this.getHostContext(), OnboardingModule.MorphKeyboard);
        },
        onHaptic: (): void => this.playUiHaptic(),
      })

      VirtualGamepadTutorialOverlay({
        visible: this.showGamepadTutorial,
        onDismiss: (): void => {
          this.showGamepadTutorial = false;
          OnboardingStore.markSeen(this.getHostContext(), OnboardingModule.VirtualGamepad);
        },
        onHaptic: (): void => this.playUiHaptic(),
      })
    }
    .width('100%')
    .height('100%')
    .backgroundColor('#FF000000')
    .onKeyEvent((event: KeyEvent): void => {
      if (this.handleDesktopKey(event)) {
        event.stopPropagation();
      }
    })
    .onAppear((): void => this.scheduleDesktopFocus())
  }
}
