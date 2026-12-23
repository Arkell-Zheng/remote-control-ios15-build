import { displaySync } from '@kit.ArkGraphics2D';
import { UIContext } from '@kit.ArkUI';
import { deviceInfo } from '@kit.BasicServicesKit';
import { ExternalMouseController } from '../input/ExternalMouseController';
import { GameMouseCapture } from '../input/GameMouseCapture';
import { FeedbackPrefs, HostCursor, StreamMeta, TouchMode } from '../model/Models';
import { windowEnv, WindowEnvStore } from '../state/WindowEnvStore';
import { AutoIme } from './AutoIme';
import {
  clampPanOffset,
  computePinchPanStep,
  computeVideoRect,
  IntSize,
  mapScreenToStream,
  mapStreamToScreen,
  NativeTapTracker,
  offscreenCursorCenter,
  Offset,
} from './CoordinateMapping';
import {
  NATIVE_TOUCH_DOWN,
  NATIVE_TOUCH_MOVE,
  NATIVE_TOUCH_UP,
  NativeTouchInput,
} from './NativeTouchInput';
import { resolveThreeFingerKeyboardAction, ThreeFingerKeyboardAction } from './ThreeFingerKeyboardLogic';
import {
  DIRECT_DOUBLE_TAP_MAX_DIST_DP,
  DIRECT_LONG_PRESS_MS,
  DirectCallbacks,
  DirectGesture,
  DirectGestureController,
  GESTURE_LONG_PRESS_MS,
  PadGesture,
  TouchPointBuffer,
  TrackpadCallbacks,
  TrackpadGestureController,
  WheelCarry,
} from './TouchGestureLogic';

const TOUCH_SLOP_VP: number = 8;
const DRAG_MICRO_SLOP_VP: number = 6;
const EDGE_MARGIN_VP: number = 48;
const EDGE_MAX_STEP_VP: number = 14;
const DIRECT_EDGE_INTERVAL_MS: number = 16;
const SCROLL_FLING_STOP_SPEED: number = 40;
const PAN_FLING_STOP_SPEED_VP: number = 20;
const FLING_DECAY_RATE: number = 8;
const ZOOM_BOUNCE_DURATION_NS: number = 160_000_000;
const MAX_FRAME_DT_SEC: number = 0.05;
const DEFAULT_WHEEL_STEP_VP: number = 15;
const WINDOWS_WHEEL_DELTA: number = 120;
const API_LEVEL_AXIS_EVENT: number = 17;
const API_LEVEL_AXIS_PINCH: number = 21;

export const DEFAULT_GESTURES_FOCUS_ID: string = 'rc_fullscreen_gestures';

function clampNumber(value: number, min: number, max: number): number {
  if (value < min) {
    return min;
  }
  if (value > max) {
    return max;
  }
  return value;
}

function nsToMs(timestampNs: number): number {
  return Math.floor(timestampNs / 1_000_000);
}

/**
 * Requests keyboard focus on the desktop gesture overlay only when no IME,
 * bottom sheet, or control-center menu is covering the desktop.
 */
export function requestDesktopFocusIfUnblocked(
  uiContext: UIContext,
  focusId: string = DEFAULT_GESTURES_FOCUS_ID,
  imeActive: boolean = false,
  sheetCoveringDesktop: boolean = false,
  menuExpanded: boolean = false,
): boolean {
  if (imeActive || sheetCoveringDesktop || menuExpanded) {
    return false;
  }
  try {
    uiContext.getFocusController().requestFocus(focusId);
    return true;
  } catch (_err) {
    return false;
  }
}

interface GestureControllerBinding {
  requestDesktopFocus: () => boolean;
  cancelActiveGestures: () => void;
  cancelPendingTap: () => void;
  cancelInertia: () => boolean;
  releaseExternalMouseButtons: () => void;
  handleMouseBackKey: (isDown: boolean, isRepeat: boolean, nowMs: number) => boolean;
  handleMouseForwardKey: (isDown: boolean, isRepeat: boolean, nowMs: number) => boolean;
}

/**
 * Imperative handle allowing parent screens to request desktop keyboard focus
 * (guarded against IME/sheet occlusion), cancel active gestures/inertia, or
 * forward mouse side-button key events without tight coupling to store state.
 */
export class FullscreenGesturesController {
  private binding: GestureControllerBinding | null = null;

  attach(binding: GestureControllerBinding): void {
    this.binding = binding;
  }

  detach(binding: GestureControllerBinding): void {
    if (this.binding === binding) {
      this.binding = null;
    }
  }

  requestDesktopFocus(): boolean {
    return this.binding !== null ? this.binding.requestDesktopFocus() : false;
  }

  cancelActiveGestures(): void {
    if (this.binding !== null) {
      this.binding.cancelActiveGestures();
    }
  }

  cancelPendingTap(): void {
    if (this.binding !== null) {
      this.binding.cancelPendingTap();
    }
  }

  cancelInertia(): boolean {
    return this.binding !== null ? this.binding.cancelInertia() : false;
  }

  releaseExternalMouseButtons(): void {
    if (this.binding !== null) {
      this.binding.releaseExternalMouseButtons();
    }
  }

  handleMouseBackKey(isDown: boolean, isRepeat: boolean, nowMs: number = Date.now()): boolean {
    return this.binding !== null ? this.binding.handleMouseBackKey(isDown, isRepeat, nowMs) : false;
  }

  handleMouseForwardKey(isDown: boolean, isRepeat: boolean, nowMs: number = Date.now()): boolean {
    return this.binding !== null ? this.binding.handleMouseForwardKey(isDown, isRepeat, nowMs) : false;
  }
}

enum ActiveTouchRoute {
  None = 'None',
  SwallowUntilUp = 'SwallowUntilUp',
  Direct = 'Direct',
  Trackpad = 'Trackpad',
}

enum InertiaKind {
  None = 'None',
  ScrollFling = 'ScrollFling',
  PanFling = 'PanFling',
  ZoomBounce = 'ZoomBounce',
}

class AxisEventModifier implements AttributeModifier<StackAttribute> {
  private readonly handler: (event: AxisEvent) => void;

  constructor(handler: (event: AxisEvent) => void) {
    this.handler = handler;
  }

  applyNormalAttribute(instance: StackAttribute): void {
    if (deviceInfo.sdkApiVersion >= API_LEVEL_AXIS_EVENT) {
      instance.onAxisEvent(this.handler);
    }
  }
}

export class GestureBlockedRect {
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;

  constructor(x: number, y: number, width: number, height: number) {
    this.x = x;
    this.y = y;
    this.width = width;
    this.height = height;
  }
}

const EMPTY_VOID: () => void = (): void => {};
const EMPTY_QUERY_IME_GESTURE: () => number | null = (): number | null => null;
const EMPTY_IS_TOUCH_CLAIMED: (id: number) => boolean = (_id: number): boolean => false;

@ComponentV2
export struct FullscreenGestures {
  @Param gesturesEnabled: boolean = true;
  @Param connected: boolean = false;
  @Param touchMode: TouchMode = TouchMode.Trackpad;
  @Param hostSupportsNativeTouch: boolean = false;
  @Param nativeMultiTouchEnabled: boolean = false;
  @Param allowDirectMultiTouch: boolean = true;
  @Param menuExpanded: boolean = false;
  @Param virtualKbmOpen: boolean = false;
  @Param imeActive: boolean = false;
  @Param sheetCoveringDesktop: boolean = false;
  @Param inputBarOpen: boolean = false;
  @Param hasActiveModifiers: boolean = false;
  @Param externalMouseActive: boolean = false;
  @Param streamMeta: StreamMeta = new StreamMeta();
  @Param hostCursor: HostCursor = new HostCursor();
  @Param feedbackPrefs: FeedbackPrefs = new FeedbackPrefs();
  @Param zoomScale: number = 1;
  @Param panX: number = 0;
  @Param panY: number = 0;
  @Param imeLiftY: number = 0;
  @Param cursorNormX: number = 0.5;
  @Param cursorNormY: number = 0.5;
  @Param cursorMetaKind: number = 0;
  @Param cursorVisible: boolean = true;
  @Param focusId: string = DEFAULT_GESTURES_FOCUS_ID;
  @Param gameMouse: GameMouseCapture | null = null;
  @Param autoIme: AutoIme | null = null;
  @Param controller: FullscreenGesturesController | null = null;
  @Param blockedRect: GestureBlockedRect | null = null;
  @Param isTouchClaimed: (id: number) => boolean = EMPTY_IS_TOUCH_CLAIMED;
  @Param queryImeGesture: () => number | null = EMPTY_QUERY_IME_GESTURE;

  @Event onViewportChange: (zoom: number, panX: number, panY: number) => void =
    (_zoom: number, _panX: number, _panY: number): void => {};
  @Event onCursorNormChange: (nx: number, ny: number) => void =
    (_nx: number, _ny: number): void => {};
  @Event onLastTapNormChange: (nx: number, ny: number) => void =
    (_nx: number, _ny: number): void => {};
  @Event onMouseMove: (nx: number, ny: number) => void =
    (_nx: number, _ny: number): void => {};
  @Event onMouseButton: (button: number, down: boolean) => void =
    (_button: number, _down: boolean): void => {};
  @Event onPen: (
    kind: number,
    nx: number,
    ny: number,
    pressure: number,
    tiltX: number,
    tiltY: number,
    flags: number,
  ) => void = (
    _kind: number,
    _nx: number,
    _ny: number,
    _pressure: number,
    _tiltX: number,
    _tiltY: number,
    _flags: number,
  ): void => {};
  @Event onWheel: (delta: number, horizontal: boolean) => void =
    (_delta: number, _horizontal: boolean): void => {};
  @Event onSendTouchFrame: (words: Int32Array) => void = (_words: Int32Array): void => {};
  @Event onConfirmedTapUp: (gesture: number | null, anchor: Offset) => void =
    (_gesture: number | null, _anchor: Offset): void => {};
  @Event onReleaseModifiers: () => void = EMPTY_VOID;
  @Event onThreeFingerKeyboard: (action: ThreeFingerKeyboardAction) => void =
    (_action: ThreeFingerKeyboardAction): void => {};
  @Event onMenuExpandedChange: (expanded: boolean) => void = (_expanded: boolean): void => {};
  @Event onExternalMouseActiveChange: (active: boolean) => void = (_active: boolean): void => {};
  @Event onTrackpadRevealedCursor: () => void = EMPTY_VOID;
  @Event onCapsuleDimmed: () => void = EMPTY_VOID;
  @Event onUserAdjustedViewport: () => void = EMPTY_VOID;
  @Event onHaptic: (heavy: boolean, isDirect: boolean) => void =
    (_heavy: boolean, _isDirect: boolean): void => {};
  @Event onNativeTouchHoldHaptic: () => void = EMPTY_VOID;
  @Event onStartLongPressRing: (pos: Offset, durationMs: number) => void =
    (_pos: Offset, _durationMs: number): void => {};
  @Event onCancelLongPressRing: () => void = EMPTY_VOID;
  @Event onDirectHoldArmedPos: (pos: Offset | null) => void = (_pos: Offset | null): void => {};
  @Event onDirectDragPos: (pos: Offset | null) => void = (_pos: Offset | null): void => {};
  @Event onTriggerRipple: (pos: Offset, isRight: boolean) => void =
    (_pos: Offset, _isRight: boolean): void => {};
  @Event onHardwareKeyEvent: (event: KeyEvent) => boolean = (_event: KeyEvent): boolean => false;
  @Event onReleaseAllKeys: () => void = EMPTY_VOID;
  @Event onContainerSizeChange: (size: IntSize) => void = (_size: IntSize): void => {};

  @Local private env: WindowEnvStore = windowEnv;

  private containerW: number = 0;
  private containerH: number = 0;
  private localZoom: number = 1;
  private localPanX: number = 0;
  private localPanY: number = 0;
  private localCursorNormX: number = 0.5;
  private localCursorNormY: number = 0.5;
  private previousImeLiftY: number = 0;
  private currentImeLiftY: number = 0;

  private activeTouchRoute: ActiveTouchRoute = ActiveTouchRoute.None;
  private directOnVideo: boolean = true;
  private imeGesture: number | null = null;
  private pendingImeGesture: number | null = null;
  private lastLocalMoveMs: number = -1;
  private cursorChecked: boolean = false;
  private windowFocused: boolean = true;
  private readonly suppressedTouchIds: Set<number> = new Set<number>();
  private readonly suppressedNativeTouchIds: Set<number> = new Set<number>();

  // Pen tracking state (tracked strictly by pointer ID via changedTouches)
  private activePenId: number | null = null;
  private lastPenNorm: [number, number] | null = null;
  private lastPenTiltX: number = 0;
  private lastPenTiltY: number = 0;
  private activePenFlags: number = 0;

  // Touchpad axis pinch isolation state
  private axisPinchActive: boolean = false;
  private lastAxisPinchScale: number = 1;
  private lastAxisPinchPos: Offset = Offset.Zero;

  // Timers
  private longPressTimerId: number = -1;
  private pendingTapTimerId: number = -1;
  private directEdgeTimerId: number = -1;
  private directEdgeDragPos: Offset = Offset.Zero;
  private nativeFlushTimerId: number = -1;
  private readonly nativeDelayedTimers: Map<() => void, number> = new Map<() => void, number>();

  // DisplaySync inertia & zoom-bounce state (subscribed ONLY while active)
  private inertiaDisplaySync: displaySync.DisplaySync | null = null;
  private inertiaKind: InertiaKind = InertiaKind.None;
  private lastFrameTimestampNs: number = 0;
  private flingVelocity: number = 0;
  private flingHorizontal: boolean = false;
  private flingCarry: WheelCarry = new WheelCarry();
  private panFlingSpeed: number = 0;
  private panFlingDirX: number = 0;
  private panFlingDirY: number = 0;
  private bounceStartNs: number = 0;
  private bounceStartZoom: number = 1;
  private bounceStartPanX: number = 0;
  private bounceStartPanY: number = 0;

  private readonly pressedBuffer: TouchPointBuffer = new TouchPointBuffer();
  private readonly nativeTapTracker: NativeTapTracker = new NativeTapTracker(TOUCH_SLOP_VP);
  private nativeTouchInput!: NativeTouchInput;
  private trackpadCtrl!: TrackpadGestureController;
  private directCtrl!: DirectGestureController;
  private externalMouseCtrl!: ExternalMouseController;
  private axisModifier!: AxisEventModifier;

  private readonly controllerBinding: GestureControllerBinding = {
    requestDesktopFocus: (): boolean => this.requestFocusIfAllowed(),
    cancelActiveGestures: (): void => this.cancelAllActiveInteractions(),
    cancelPendingTap: (): void => this.cancelAllPendingTaps(),
    cancelInertia: (): boolean => this.stopInertia(),
    releaseExternalMouseButtons: (): void => this.externalMouseCtrl.releaseAll(),
    handleMouseBackKey: (isDown: boolean, isRepeat: boolean, nowMs: number): boolean =>
      this.externalMouseCtrl.handleMouseBackKey(isDown, isRepeat, nowMs),
    handleMouseForwardKey: (isDown: boolean, isRepeat: boolean, nowMs: number): boolean =>
      this.externalMouseCtrl.handleMouseForwardKey(isDown, isRepeat, nowMs),
  };

  private readonly onDisplaySyncFrame: (frameInfo: displaySync.IntervalInfo) => void = (
    frameInfo: displaySync.IntervalInfo,
  ): void => {
    this.stepInertiaFrame(frameInfo.timestamp);
  };

  @Computed
  get nativeInteractive(): boolean {
    return (
      this.connected &&
      this.hostSupportsNativeTouch &&
      this.nativeMultiTouchEnabled &&
      this.touchMode === TouchMode.Direct
    );
  }

  @Monitor('zoomScale', 'panX', 'panY')
  onViewportParamsChanged(): void {
    this.localZoom = this.zoomScale;
    this.localPanX = this.panX;
    this.localPanY = this.panY;
  }

  @Monitor('cursorNormX', 'cursorNormY')
  onCursorParamsChanged(): void {
    this.localCursorNormX = this.cursorNormX;
    this.localCursorNormY = this.cursorNormY;
  }

  @Monitor('imeLiftY')
  onImeLiftChanged(): void {
    this.previousImeLiftY = this.currentImeLiftY;
    this.currentImeLiftY = this.imeLiftY;
  }

  @Monitor('connected', 'hostSupportsNativeTouch', 'nativeMultiTouchEnabled', 'touchMode')
  onInputModeChanged(): void {
    if (!this.nativeInteractive) {
      this.nativeTouchInput.cancel();
      this.nativeTapTracker.cancel();
    }
    this.cancelFingerGestures();
    this.stopInertia();
  }

  @Monitor('gesturesEnabled')
  onGesturesEnabledChanged(): void {
    if (!this.gesturesEnabled) {
      this.cancelAllActiveInteractions();
    }
  }

  @Monitor('menuExpanded', 'virtualKbmOpen')
  onOverlayStateChanged(): void {
    if (this.menuExpanded) {
      this.stopInertia();
      this.cancelAllPendingTaps();
    }
  }

  @Monitor('sheetCoveringDesktop')
  onSheetCoveringChanged(): void {
    if (this.sheetCoveringDesktop) {
      this.cancelAllActiveInteractions();
      this.externalMouseCtrl.releaseAll();
      this.onReleaseAllKeys();
    }
  }

  @Monitor('imeActive', 'sheetCoveringDesktop')
  onDesktopUncovered(): void {
    if (this.connected && !this.imeActive && !this.sheetCoveringDesktop) {
      this.requestFocusIfAllowed();
    }
  }

  @Monitor('env.pageVisible')
  onPageVisibilityChanged(): void {
    if (!this.env.pageVisible) {
      this.handleFocusLost();
    }
  }

  aboutToAppear(): void {
    this.localZoom = this.zoomScale;
    this.localPanX = this.panX;
    this.localPanY = this.panY;
    this.localCursorNormX = this.cursorNormX;
    this.localCursorNormY = this.cursorNormY;
    this.previousImeLiftY = this.imeLiftY;
    this.currentImeLiftY = this.imeLiftY;

    this.nativeTouchInput = new NativeTouchInput(
      (run: () => void): void => {
        if (this.nativeFlushTimerId >= 0) {
          clearTimeout(this.nativeFlushTimerId);
        }
        this.nativeFlushTimerId = setTimeout((): void => {
          this.nativeFlushTimerId = -1;
          run();
        }, 0);
      },
      (packet: Int32Array): void => {
        this.onSendTouchFrame(packet);
      },
      (run: () => void, delayMs: number): void => {
        const existing = this.nativeDelayedTimers.get(run);
        if (existing !== undefined) {
          clearTimeout(existing);
        }
        const id: number = setTimeout((): void => {
          this.nativeDelayedTimers.delete(run);
          run();
        }, delayMs);
        this.nativeDelayedTimers.set(run, id);
      },
      (run: () => void): void => {
        const existing = this.nativeDelayedTimers.get(run);
        if (existing !== undefined) {
          clearTimeout(existing);
          this.nativeDelayedTimers.delete(run);
        }
      },
      (): void => {
        this.onNativeTouchHoldHaptic();
      },
    );

    const trackpadCallbacks: TrackpadCallbacks = {
      onCancelScrollFling: (): boolean => this.stopInertia(),
      confirmedTapUp: (nx: number, ny: number): void => {
        this.onConfirmedTapUp(this.pendingImeGesture, new Offset(nx, ny));
      },
      currentCursor: (): [number, number] => {
        this.ensureCursorVisible(false);
        return [this.localCursorNormX, this.localCursorNormY];
      },
      sendMouseMove: (nx: number, ny: number): void => {
        this.lastLocalMoveMs = Date.now();
        this.onMouseMove(nx, ny);
      },
      sendMouseButton: (button: number, down: boolean): void => {
        this.onMouseButton(button, down);
      },
      applyTrackpadDelta: (dx: number, dy: number, dtMs: number, _forceSend: boolean): void => {
        this.ensureCursorVisible(false);
        this.applyVentoTrackpadDelta(dx, dy, dtMs, (nx: number, ny: number): void => {
          this.lastLocalMoveMs = Date.now();
          this.onMouseMove(nx, ny);
        });
      },
      onLocalPinchPan: (
        centroid: Offset,
        prevCentroid: Offset,
        span: number,
        prevSpan: number,
        recenterCursor: boolean,
      ): void => {
        this.applyLocalPinchPan(centroid, prevCentroid, span, prevSpan, recenterCursor, this.previousImeLiftY);
      },
      onPinchEnded: (): void => {
        this.startZoomBounceIfNeeded();
      },
      sendWheel: (delta: number, horizontal: boolean): void => {
        this.ensureCursorVisible(true);
        this.onWheel(delta, horizontal);
      },
      onTwoFingerScrollFling: (velocity: number, horizontal: boolean, carry: WheelCarry): void => {
        this.ensureCursorVisible(true);
        this.startScrollFling(velocity, horizontal, carry);
      },
      onTapHaptic: (): void => {
        this.onHaptic(false, false);
      },
      onTapDragArmedHaptic: (): void => {
        this.onHaptic(false, false);
      },
      onLongPressRightBuzz: (): void => {
        this.onCancelLongPressRing();
        this.onHaptic(true, false);
      },
      onLongPressArmed: (): void => {
        this.onCancelLongPressRing();
        if (this.feedbackPrefs.trackpadHoldRing) {
          const pos = this.liveStreamToScreen(this.localCursorNormX, this.localCursorNormY);
          if (pos !== null) {
            this.onDirectHoldArmedPos(pos);
          }
        }
      },
      onLongPressCleared: (): void => {
        this.onDirectHoldArmedPos(null);
      },
      onRightClickHaptic: (): void => {
        this.onHaptic(true, false);
      },
      onThreeFingerHaptic: (): void => {
        this.onHaptic(false, false);
      },
      onRippleAtCursor: (isRight: boolean): void => {
        if (!this.feedbackPrefs.trackpadRipple) {
          return;
        }
        const pos = this.liveStreamToScreen(this.localCursorNormX, this.localCursorNormY);
        if (pos !== null) {
          this.onTriggerRipple(pos, isRight);
        }
      },
      onReleaseModifiers: (): void => {
        this.onReleaseModifiers();
      },
      onToggleKeyboard: (): void => {
        this.dispatchThreeFingerKeyboard();
      },
      schedulePendingTapFlush: (token: number, delayMs: number): void => {
        this.clearPendingTapTimer();
        this.pendingImeGesture = this.imeGesture;
        this.pendingTapTimerId = setTimeout((): void => {
          this.pendingTapTimerId = -1;
          this.trackpadCtrl.onPendingTapTimeout(token);
        }, delayMs);
      },
      cancelPendingTapFlush: (): void => {
        this.clearPendingTapTimer();
      },
    };

    this.trackpadCtrl = new TrackpadGestureController({
      touchSlop: TOUCH_SLOP_VP,
      dragMicroSlopPx: DRAG_MICRO_SLOP_VP,
      doubleTapMaxDistPx: DIRECT_DOUBLE_TAP_MAX_DIST_DP,
      densityScale: 1.0,
      callbacks: trackpadCallbacks,
    });

    const directCallbacks: DirectCallbacks = {
      onCancelScrollFling: (): boolean => this.stopInertia(),
      zoomScale: (): number => this.localZoom,
      onPanFling: (velocity: Offset): void => {
        this.startPanFling(velocity);
      },
      onPinchEnded: (): void => {
        this.startZoomBounceIfNeeded();
      },
      confirmedTapUp: (pos: Offset): void => {
        const anchor = this.liveMapToStream(pos, false);
        if (anchor === null) {
          this.onMouseButton(0, false);
        } else {
          this.onConfirmedTapUp(this.imeGesture, new Offset(anchor[0], anchor[1]));
        }
      },
      onMouseTo: (pos: Offset): void => {
        this.moveDirectMouseTo(pos);
      },
      sendMouseButton: (button: number, down: boolean): void => {
        this.onMouseButton(button, down);
      },
      onLocalPan: (dx: number, dy: number): void => {
        this.applyLocalPan(dx, dy);
      },
      onLocalPinchPan: (
        centroid: Offset,
        prevCentroid: Offset,
        span: number,
        prevSpan: number,
        recenterCursor: boolean,
      ): void => {
        this.applyLocalPinchPan(centroid, prevCentroid, span, prevSpan, recenterCursor, this.previousImeLiftY);
      },
      sendWheel: (delta: number, horizontal: boolean): void => {
        this.onWheel(delta, horizontal);
      },
      onTwoFingerScrollFling: (velocity: number, horizontal: boolean, carry: WheelCarry): void => {
        this.startScrollFling(velocity, horizontal, carry);
      },
      onHoldArmed: (pos: Offset): void => {
        this.onCancelLongPressRing();
        if (this.feedbackPrefs.directHoldRing) {
          this.onDirectHoldArmedPos(pos);
        }
      },
      onHoldCleared: (): void => {
        this.onDirectHoldArmedPos(null);
      },
      onTapHaptic: (): void => {
        this.onHaptic(false, true);
      },
      onDragHaptic: (): void => {
        this.onHaptic(false, true);
      },
      onDragStarted: (pos: Offset): void => {
        this.directEdgeDragPos = pos;
        if (this.feedbackPrefs.directHoldRing) {
          this.onDirectDragPos(pos);
        }
        this.syncDirectEdgeAutoPan();
      },
      onDragMoved: (pos: Offset): void => {
        this.directEdgeDragPos = pos;
        if (this.feedbackPrefs.directHoldRing) {
          this.onDirectDragPos(pos);
        }
        this.syncDirectEdgeAutoPan();
      },
      onDragEnded: (): void => {
        this.clearDirectEdgeTimer();
        this.onDirectDragPos(null);
      },
      onHoldBuzz: (): void => {
        this.onCancelLongPressRing();
        this.onHaptic(true, true);
      },
      onThreeFingerHaptic: (): void => {
        this.onHaptic(false, true);
      },
      onRipple: (pos: Offset, isRight: boolean): void => {
        if (!this.feedbackPrefs.directRipple) {
          return;
        }
        this.onTriggerRipple(pos, isRight);
      },
      onReleaseModifiers: (): void => {
        this.onReleaseModifiers();
      },
      onToggleKeyboard: (): void => {
        this.dispatchThreeFingerKeyboard();
      },
    };

    this.directCtrl = new DirectGestureController({
      touchSlop: TOUCH_SLOP_VP,
      densityScale: 1.0,
      doubleTapMaxDistPx: DIRECT_DOUBLE_TAP_MAX_DIST_DP,
      callbacks: directCallbacks,
    });

    this.externalMouseCtrl = new ExternalMouseController({
      sendMouseButton: (button: number, down: boolean): void => {
        this.onMouseButton(button, down);
      },
    });

    this.axisModifier = new AxisEventModifier((event: AxisEvent): void => {
      this.handleAxisEvent(event);
    });

    if (this.controller !== null) {
      this.controller.attach(this.controllerBinding);
    }
  }

  aboutToDisappear(): void {
    if (this.controller !== null) {
      this.controller.detach(this.controllerBinding);
    }
    this.cancelAllActiveInteractions();
    this.externalMouseCtrl.releaseAll();
    this.clearNativeTimers();
    this.destroyDisplaySync();
  }

  private requestFocusIfAllowed(): boolean {
    if (!this.env.pageVisible) {
      return false;
    }
    return requestDesktopFocusIfUnblocked(
      this.getUIContext(),
      this.focusId,
      this.imeActive,
      this.sheetCoveringDesktop,
      this.menuExpanded,
    );
  }

  private dispatchThreeFingerKeyboard(): void {
    const action = resolveThreeFingerKeyboardAction(this.feedbackPrefs.threeFingerAutoIme, this.inputBarOpen);
    this.onThreeFingerKeyboard(action);
  }

  private liveEffectivePanY(): number {
    return this.localPanY + this.imeLiftY;
  }

  private liveMapToStream(pos: Offset, clamp: boolean): [number, number] | null {
    return mapScreenToStream(
      pos,
      this.containerW,
      this.containerH,
      this.streamMeta.width,
      this.streamMeta.height,
      this.localZoom,
      this.localPanX,
      this.liveEffectivePanY(),
      clamp,
    );
  }

  private liveStreamToScreen(nx: number, ny: number): Offset | null {
    return mapStreamToScreen(
      nx,
      ny,
      this.containerW,
      this.containerH,
      this.streamMeta.width,
      this.streamMeta.height,
      this.localZoom,
      this.localPanX,
      this.liveEffectivePanY(),
    );
  }

  private commitViewport(zoom: number, panX: number, panY: number): void {
    this.localZoom = zoom;
    this.localPanX = panX;
    this.localPanY = panY;
    this.onViewportChange(zoom, panX, panY);
  }

  private setLocalCursorNorm(nx: number, ny: number): void {
    this.localCursorNormX = nx;
    this.localCursorNormY = ny;
    this.onCursorNormChange(nx, ny);
  }

  private moveDirectMouseTo(pos: Offset): void {
    const mapped = this.liveMapToStream(pos, true);
    if (mapped !== null) {
      this.onLastTapNormChange(mapped[0], mapped[1]);
      this.onMouseMove(mapped[0], mapped[1]);
    }
  }

  private ensureCursorVisible(beforeWheel: boolean): void {
    if (this.cursorChecked) {
      return;
    }
    this.cursorChecked = true;
    this.recoverTrackpadCursor(beforeWheel);
  }

  private recoverTrackpadCursor(beforeWheel: boolean): void {
    if (
      this.touchMode !== TouchMode.Trackpad ||
      this.externalMouseActive ||
      (this.gameMouse !== null && this.gameMouse.armed) ||
      this.externalMouseCtrl.currentHeldButtons().size > 0 ||
      this.trackpadCtrl.leftButtonDown
    ) {
      return;
    }
    const centered = offscreenCursorCenter(
      this.hostCursor,
      this.localCursorNormX,
      this.localCursorNormY,
      new IntSize(this.containerW, this.containerH),
      this.streamMeta,
      this.localZoom,
      this.localPanX,
      this.liveEffectivePanY(),
    );
    if (centered === null) {
      return;
    }
    this.setLocalCursorNorm(centered[0], centered[1]);
    if (beforeWheel) {
      this.onMouseMove(centered[0], centered[1]);
    }
  }

  private applyVentoTrackpadDelta(
    dx: number,
    dy: number,
    dtMs: number,
    sendNow: (nx: number, ny: number) => void,
  ): void {
    const sw = Math.max(this.streamMeta.width, 1);
    const sh = Math.max(this.streamMeta.height, 1);
    const cw = Math.max(this.containerW, 1);
    const ch = Math.max(this.containerH, 1);
    const vr = computeVideoRect(cw, ch, sw, sh);
    const vidW = vr !== null ? vr[0] : cw;
    const vidH = vr !== null ? vr[1] : ch;
    const effW = Math.max(vidW * this.localZoom, 1);
    const effH = Math.max(vidH * this.localZoom, 1);

    const distVp = Math.hypot(dx, dy);
    const speedVpPerMs = distVp / Math.max(dtMs, 1);
    let curveGain: number;
    if (speedVpPerMs < 0.16) {
      curveGain = 0.45 + (speedVpPerMs / 0.16) * 0.35;
    } else if (speedVpPerMs < 0.55) {
      curveGain = 0.80 + ((speedVpPerMs - 0.16) / 0.39) * 0.65;
    } else {
      curveGain = Math.min(1.45 + (speedVpPerMs - 0.55) * 1.15, 2.45);
    }
    if ((this.cursorMetaKind === 1 || this.cursorMetaKind === 2) && speedVpPerMs < 0.28) {
      curveGain *= 0.78;
    }

    const winPxPerScreenVp = Math.min(sw / effW, sh / effH);
    const step = 1.15 * curveGain * winPxPerScreenVp;
    const nextX = clampNumber(this.localCursorNormX + (dx * step) / sw, 0, 1);
    const nextY = clampNumber(this.localCursorNormY + (dy * step) / sh, 0, 1);
    this.setLocalCursorNorm(nextX, nextY);
    if (
      this.touchMode === TouchMode.Trackpad &&
      !this.externalMouseActive &&
      !this.cursorVisible &&
      (this.gameMouse === null || !this.gameMouse.armed)
    ) {
      this.onTrackpadRevealedCursor();
    }
    this.autoPanForTrackpadCursor(nextX, nextY);
    sendNow(nextX, nextY);
  }

  private autoPanForTrackpadCursor(nx: number, ny: number): void {
    if (this.localZoom <= 1.02 || this.containerW <= 0 || this.containerH <= 0) {
      return;
    }
    const screenPos = this.liveStreamToScreen(nx, ny);
    if (screenPos === null) {
      return;
    }
    const margin = 28;
    let deltaX = 0;
    let deltaY = 0;
    if (screenPos.x < margin) {
      deltaX = margin - screenPos.x;
    } else if (screenPos.x > this.containerW - margin) {
      deltaX = this.containerW - margin - screenPos.x;
    }
    if (screenPos.y < margin) {
      deltaY = margin - screenPos.y;
    } else if (screenPos.y > this.containerH - margin) {
      deltaY = this.containerH - margin - screenPos.y;
    }
    if (deltaX === 0 && deltaY === 0) {
      return;
    }
    const clamped = clampPanOffset(
      this.localPanX + deltaX,
      this.localPanY + deltaY,
      this.localZoom,
      this.containerW,
      this.containerH,
      this.streamMeta.width,
      this.streamMeta.height,
    );
    if (clamped[0] !== this.localPanX || clamped[1] !== this.localPanY) {
      this.commitViewport(this.localZoom, clamped[0], clamped[1]);
    }
  }

  private applyLocalPinchPan(
    centroid: Offset,
    prevCentroid: Offset,
    span: number,
    prevSpan: number,
    recenterCursor: boolean,
    previousLift: number,
  ): void {
    this.onUserAdjustedViewport();
    const step = computePinchPanStep(
      this.localZoom,
      this.localPanX,
      this.localPanY,
      prevCentroid,
      centroid,
      prevSpan,
      span,
      this.containerW,
      this.containerH,
      this.streamMeta.width,
      this.streamMeta.height,
      1.0,
      previousLift,
      this.imeLiftY,
    );
    this.commitViewport(step.zoomScale, step.panX, step.panY);
    if (recenterCursor) {
      this.recoverTrackpadCursor(true);
    }
  }

  private applyLocalPan(dx: number, dy: number): boolean {
    if (this.localZoom <= 1) {
      return false;
    }
    this.onUserAdjustedViewport();
    const prevX = this.localPanX;
    const prevY = this.localPanY;
    const clamped = clampPanOffset(
      this.localPanX + dx,
      this.localPanY + dy,
      this.localZoom,
      this.containerW,
      this.containerH,
      this.streamMeta.width,
      this.streamMeta.height,
    );
    if (clamped[0] === prevX && clamped[1] === prevY) {
      return false;
    }
    this.commitViewport(this.localZoom, clamped[0], clamped[1]);
    return true;
  }

  private computeEdgeAutoPanTarget(pos: Offset): [number, number] | null {
    if (this.localZoom <= 1.02 || this.containerW <= 0 || this.containerH <= 0) {
      return null;
    }
    const edgeStep = (v: number, size: number): number => {
      if (v < EDGE_MARGIN_VP) {
        return EDGE_MAX_STEP_VP * (1 - Math.max(v, 0) / EDGE_MARGIN_VP);
      }
      if (v > size - EDGE_MARGIN_VP) {
        return -EDGE_MAX_STEP_VP * (1 - Math.max(size - v, 0) / EDGE_MARGIN_VP);
      }
      return 0;
    };
    const dx = edgeStep(pos.x, this.containerW);
    const dy = edgeStep(pos.y, this.containerH);
    if (dx === 0 && dy === 0) {
      return null;
    }
    const clamped = clampPanOffset(
      this.localPanX + dx,
      this.localPanY + dy,
      this.localZoom,
      this.containerW,
      this.containerH,
      this.streamMeta.width,
      this.streamMeta.height,
    );
    if (clamped[0] === this.localPanX && clamped[1] === this.localPanY) {
      return null;
    }
    return clamped;
  }

  private edgeAutoPan(pos: Offset): boolean {
    const target = this.computeEdgeAutoPanTarget(pos);
    if (target === null) {
      return false;
    }
    this.onUserAdjustedViewport();
    this.commitViewport(this.localZoom, target[0], target[1]);
    return true;
  }

  private syncDirectEdgeAutoPan(): void {
    if (this.computeEdgeAutoPanTarget(this.directEdgeDragPos) !== null) {
      if (this.directEdgeTimerId < 0) {
        this.directEdgeTimerId = setInterval((): void => {
          if (this.edgeAutoPan(this.directEdgeDragPos)) {
            this.moveDirectMouseTo(this.directEdgeDragPos);
          } else {
            this.clearDirectEdgeTimer();
          }
        }, DIRECT_EDGE_INTERVAL_MS);
      }
    } else {
      this.clearDirectEdgeTimer();
    }
  }

  // -------------------------------------------------------------------------
  // DisplaySync inertia & zoom-bounce (subscribed ONLY while active)
  // -------------------------------------------------------------------------

  private startDisplaySync(): void {
    if (this.inertiaDisplaySync === null) {
      this.inertiaDisplaySync = displaySync.create();
    }
    this.lastFrameTimestampNs = 0;
    this.inertiaDisplaySync.off('frame', this.onDisplaySyncFrame);
    this.inertiaDisplaySync.on('frame', this.onDisplaySyncFrame);
    this.inertiaDisplaySync.start();
  }

  private stopInertia(): boolean {
    const wasActive = this.inertiaKind !== InertiaKind.None;
    const wasZoomBounce = this.inertiaKind === InertiaKind.ZoomBounce;
    this.inertiaKind = InertiaKind.None;
    this.lastFrameTimestampNs = 0;
    if (this.inertiaDisplaySync !== null) {
      this.inertiaDisplaySync.stop();
      this.inertiaDisplaySync.off('frame', this.onDisplaySyncFrame);
    }
    if (wasZoomBounce) {
      this.commitViewport(1, 0, 0);
    }
    return wasActive && !wasZoomBounce;
  }

  private destroyDisplaySync(): void {
    this.inertiaKind = InertiaKind.None;
    this.lastFrameTimestampNs = 0;
    if (this.inertiaDisplaySync !== null) {
      this.inertiaDisplaySync.stop();
      this.inertiaDisplaySync.off('frame', this.onDisplaySyncFrame);
      this.inertiaDisplaySync = null;
    }
  }

  private startScrollFling(velocity: number, horizontal: boolean, carry: WheelCarry): void {
    this.stopInertia();
    if (!this.windowFocused || !this.env.pageVisible || this.hasActiveModifiers) {
      return;
    }
    if (Math.abs(velocity) < SCROLL_FLING_STOP_SPEED) {
      return;
    }
    this.inertiaKind = InertiaKind.ScrollFling;
    this.flingVelocity = velocity;
    this.flingHorizontal = horizontal;
    this.flingCarry = carry;
    this.startDisplaySync();
  }

  private startPanFling(velocity: Offset): void {
    this.stopInertia();
    if (!this.windowFocused || !this.env.pageVisible) {
      return;
    }
    const speed = velocity.getDistance();
    if (speed < PAN_FLING_STOP_SPEED_VP) {
      return;
    }
    this.inertiaKind = InertiaKind.PanFling;
    this.panFlingSpeed = speed;
    this.panFlingDirX = velocity.x / speed;
    this.panFlingDirY = velocity.y / speed;
    this.startDisplaySync();
  }

  private startZoomBounceIfNeeded(): void {
    if (this.localZoom <= 1 || this.localZoom > 1.04) {
      return;
    }
    this.stopInertia();
    this.inertiaKind = InertiaKind.ZoomBounce;
    this.bounceStartNs = 0;
    this.bounceStartZoom = this.localZoom;
    this.bounceStartPanX = this.localPanX;
    this.bounceStartPanY = this.localPanY;
    this.startDisplaySync();
  }

  private stepInertiaFrame(timestampNs: number): void {
    if (this.inertiaKind === InertiaKind.None) {
      this.stopInertia();
      return;
    }
    const nominalFrameNs = 16_666_667;
    if (this.inertiaKind === InertiaKind.ZoomBounce) {
      if (this.bounceStartNs === 0) {
        this.bounceStartNs = timestampNs - nominalFrameNs;
      }
      const elapsedNs = Math.max(timestampNs - this.bounceStartNs, 0);
      const t = Math.min(elapsedNs / ZOOM_BOUNCE_DURATION_NS, 1);
      const remaining = (1 - t) * (1 - t) * (1 + 2 * t);
      this.commitViewport(
        1 + (this.bounceStartZoom - 1) * remaining,
        this.bounceStartPanX * remaining,
        this.bounceStartPanY * remaining,
      );
      if (t >= 1) {
        this.inertiaKind = InertiaKind.None;
        this.lastFrameTimestampNs = 0;
        if (this.inertiaDisplaySync !== null) {
          this.inertiaDisplaySync.stop();
          this.inertiaDisplaySync.off('frame', this.onDisplaySyncFrame);
        }
        this.commitViewport(1, 0, 0);
      }
      return;
    }

    if (this.lastFrameTimestampNs === 0) {
      this.lastFrameTimestampNs = timestampNs - nominalFrameNs;
    }
    const rawDtSec = (timestampNs - this.lastFrameTimestampNs) / 1_000_000_000;
    this.lastFrameTimestampNs = timestampNs;
    if (rawDtSec <= 0) {
      return;
    }
    const dtSec = Math.min(rawDtSec, MAX_FRAME_DT_SEC);
    const decay = Math.exp(-FLING_DECAY_RATE * dtSec);

    if (this.inertiaKind === InertiaKind.ScrollFling) {
      if (!this.windowFocused || !this.env.pageVisible || this.hasActiveModifiers) {
        this.stopInertia();
        return;
      }
      const delta = (this.flingVelocity * (1 - decay)) / FLING_DECAY_RATE;
      const wheel = this.flingCarry.add(delta);
      if (wheel !== 0) {
        this.onWheel(wheel, this.flingHorizontal);
      }
      this.flingVelocity *= decay;
      if (Math.abs(this.flingVelocity) < SCROLL_FLING_STOP_SPEED) {
        this.stopInertia();
      }
      return;
    }

    if (this.inertiaKind === InertiaKind.PanFling) {
      if (!this.windowFocused || !this.env.pageVisible) {
        this.stopInertia();
        return;
      }
      const distance = (this.panFlingSpeed * (1 - decay)) / FLING_DECAY_RATE;
      const moved = this.applyLocalPan(this.panFlingDirX * distance, this.panFlingDirY * distance);
      this.panFlingSpeed *= decay;
      if (!moved || this.panFlingSpeed < PAN_FLING_STOP_SPEED_VP) {
        this.stopInertia();
      }
    }
  }

  // -------------------------------------------------------------------------
  // Timers & cancellation helpers
  // -------------------------------------------------------------------------

  private clearLongPressTimer(): void {
    if (this.longPressTimerId >= 0) {
      clearTimeout(this.longPressTimerId);
      this.longPressTimerId = -1;
    }
  }

  private clearPendingTapTimer(): void {
    if (this.pendingTapTimerId >= 0) {
      clearTimeout(this.pendingTapTimerId);
      this.pendingTapTimerId = -1;
    }
  }

  private clearDirectEdgeTimer(): void {
    if (this.directEdgeTimerId >= 0) {
      clearInterval(this.directEdgeTimerId);
      this.directEdgeTimerId = -1;
    }
  }

  private clearNativeTimers(): void {
    if (this.nativeFlushTimerId >= 0) {
      clearTimeout(this.nativeFlushTimerId);
      this.nativeFlushTimerId = -1;
    }
    this.nativeDelayedTimers.forEach((timerId: number): void => {
      clearTimeout(timerId);
    });
    this.nativeDelayedTimers.clear();
  }

  private scheduleLongPressTimer(isDirect: boolean, nowMs: number): void {
    this.clearLongPressTimer();
    const remaining = isDirect
      ? this.directCtrl.longPressRemainingMs(nowMs)
      : this.trackpadCtrl.longPressRemainingMs(nowMs);
    if (remaining === null) {
      return;
    }
    this.longPressTimerId = setTimeout((): void => {
      this.longPressTimerId = -1;
      if (isDirect) {
        if (this.activeTouchRoute === ActiveTouchRoute.Direct) {
          this.directCtrl.onLongPressTimeout();
          this.onCancelLongPressRing();
        }
      } else {
        if (this.activeTouchRoute === ActiveTouchRoute.Trackpad) {
          this.trackpadCtrl.onLongPressTimeout();
          this.onCancelLongPressRing();
        }
      }
    }, remaining);
  }

  private cancelAllPendingTaps(): void {
    this.clearPendingTapTimer();
    this.trackpadCtrl.cancelPendingTap();
    this.directCtrl.cancelPendingTap();
  }

  private cancelFingerGestures(): void {
    this.clearLongPressTimer();
    this.clearDirectEdgeTimer();
    this.onCancelLongPressRing();
    this.onDirectHoldArmedPos(null);
    this.onDirectDragPos(null);
    this.directCtrl.cancelActiveGesture();
    this.directCtrl.cancelPendingTap();
    this.trackpadCtrl.cancelActiveGesture();
    this.trackpadCtrl.cancelPendingTap();
    this.activeTouchRoute = ActiveTouchRoute.None;
  }

  private finishActivePenWithLastCoords(): void {
    if (this.activePenId === null) {
      return;
    }
    const norm = this.lastPenNorm;
    const tiltX = this.lastPenTiltX;
    const tiltY = this.lastPenTiltY;
    const flags = this.activePenFlags;
    this.activePenId = null;
    this.lastPenNorm = null;
    if (norm !== null) {
      this.onPen(3, norm[0], norm[1], 0, tiltX, tiltY, flags);
    }
    this.onReleaseModifiers();
  }

  private cancelAllActiveInteractions(): void {
    this.stopInertia();
    this.finishActivePenWithLastCoords();
    this.suppressedTouchIds.clear();
    this.suppressedNativeTouchIds.clear();
    this.nativeTouchInput.cancel();
    this.nativeTapTracker.cancel();
    this.cancelFingerGestures();
    this.axisPinchActive = false;
  }

  private handleFocusLost(): void {
    this.windowFocused = false;
    this.cancelAllActiveInteractions();
    this.externalMouseCtrl.releaseAll();
    this.onReleaseAllKeys();
  }

  // -------------------------------------------------------------------------
  // Stylus / Pen path (SourceTool.Pen, tracked by pointer ID via changedTouches)
  // -------------------------------------------------------------------------

  private resolvePenPressure(rawPressure: number | undefined): number {
    if (rawPressure === undefined || !Number.isFinite(rawPressure)) {
      return 0;
    }
    return clampNumber(rawPressure, 0, 1);
  }

  private resolvePenTilt(rawTilt: number | undefined): number {
    if (rawTilt === undefined || !Number.isFinite(rawTilt)) {
      return 0;
    }
    return Math.round(clampNumber(rawTilt, -90, 90));
  }

  private findPenTouch(event: TouchEvent): TouchObject | null {
    const changed = event.changedTouches;
    if (this.activePenId !== null) {
      for (let i = 0; i < changed.length; i++) {
        if (changed[i].id === this.activePenId) {
          return changed[i];
        }
      }
      const all = event.touches;
      for (let i = 0; i < all.length; i++) {
        if (all[i].id === this.activePenId) {
          return all[i];
        }
      }
      return null;
    }
    for (let i = 0; i < changed.length; i++) {
      if (changed[i].type === TouchType.Down) {
        return changed[i];
      }
    }
    return changed.length > 0 ? changed[0] : null;
  }

  private handleStylusTouch(event: TouchEvent): boolean {
    if (!this.allowDirectMultiTouch) {
      return false;
    }
    const isPenEvent = event.sourceTool === SourceTool.Pen;
    if (!isPenEvent && this.activePenId === null) {
      return false;
    }
    const penTouch = this.findPenTouch(event);
    if (!isPenEvent && penTouch === null) {
      return false;
    }

    const pressure = this.resolvePenPressure(event.pressure);
    const tiltX = this.resolvePenTilt(event.tiltX);
    const tiltY = this.resolvePenTilt(event.tiltY);
    const flags = 0;

    if (event.type === TouchType.Down) {
      if (penTouch === null) {
        return true;
      }
      if (this.isTouchBlocked(penTouch.id, penTouch.x, penTouch.y)) {
        return true;
      }
      this.stopInertia();
      this.trackpadCtrl.flushPendingTap();
      this.onCancelLongPressRing();
      this.onDirectHoldArmedPos(null);
      this.onCapsuleDimmed();
      this.onUserAdjustedViewport();
      if (this.autoIme !== null) {
        this.autoIme.invalidate();
      }
      if (this.menuExpanded) {
        this.trackpadCtrl.cancelPendingTap();
        this.onMenuExpandedChange(false);
        return true;
      }
      this.requestFocusIfAllowed();
      const mapped = this.liveMapToStream(new Offset(penTouch.x, penTouch.y), true);
      if (mapped === null) {
        return true;
      }
      this.activePenId = penTouch.id;
      this.lastPenNorm = mapped;
      this.lastPenTiltX = tiltX;
      this.lastPenTiltY = tiltY;
      this.activePenFlags = flags;
      this.onPen(1, mapped[0], mapped[1], pressure, tiltX, tiltY, flags);
      return true;
    }

    if (this.activePenId === null) {
      return isPenEvent;
    }

    // Drain historical points in chronological order for smooth stroke capture
    if (event.type === TouchType.Move || event.type === TouchType.Up) {
      let historical: Array<HistoricalPoint> = [];
      try {
        historical = event.getHistoricalPoints();
      } catch (_err) {
        historical = [];
      }
      for (let i = 0; i < historical.length; i++) {
        const hp = historical[i];
        if (hp.touchObject.id !== this.activePenId) {
          continue;
        }
        const hMapped = this.liveMapToStream(new Offset(hp.touchObject.x, hp.touchObject.y), true);
        if (hMapped !== null) {
          this.lastPenNorm = hMapped;
          this.onPen(2, hMapped[0], hMapped[1], pressure, tiltX, tiltY, flags);
        }
      }
    }

    if (penTouch !== null) {
      const mapped = this.liveMapToStream(new Offset(penTouch.x, penTouch.y), true);
      if (mapped !== null) {
        this.lastPenNorm = mapped;
      }
    }
    this.lastPenTiltX = tiltX;
    this.lastPenTiltY = tiltY;
    this.activePenFlags = flags;

    if (event.type === TouchType.Move) {
      if (this.lastPenNorm !== null) {
        this.onPen(2, this.lastPenNorm[0], this.lastPenNorm[1], pressure, tiltX, tiltY, flags);
      }
      return true;
    }

    if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
      this.finishActivePenWithLastCoords();
      return true;
    }
    return true;
  }

  // -------------------------------------------------------------------------
  // Native Multi-Touch path (exclusively routed to NativeTouchInput)
  // -------------------------------------------------------------------------

  private hasHardwareModifiers(event: TouchEvent): boolean {
    try {
      if (typeof event.getModifierKeyState === 'function') {
        return (
          event.getModifierKeyState(['Ctrl']) ||
          event.getModifierKeyState(['Alt']) ||
          event.getModifierKeyState(['Shift'])
        );
      }
    } catch (_err) {
      return false;
    }
    return false;
  }

  private filterActiveNativeTouches(touches: TouchObject[]): TouchObject[] {
    if (this.suppressedNativeTouchIds.size === 0) {
      return touches;
    }
    const filtered: TouchObject[] = [];
    for (let i = 0; i < touches.length; i++) {
      if (!this.suppressedNativeTouchIds.has(touches[i].id)) {
        filtered.push(touches[i]);
      }
    }
    return filtered;
  }

  private handleNativeMultiTouch(event: TouchEvent): void {
    const nowMs = nsToMs(event.timestamp);
    if (event.type === TouchType.Cancel) {
      this.suppressedNativeTouchIds.clear();
      this.nativeTapTracker.cancel();
      this.nativeTouchInput.cancel();
      return;
    }

    const touches = event.touches;
    const changed = event.changedTouches;
    if (event.type === TouchType.Down) {
      let hasAllowedDown = false;
      let primary: TouchObject | null = null;
      for (let c = 0; c < changed.length; c++) {
        const ch = changed[c];
        if (ch.type !== TouchType.Down) {
          continue;
        }
        if (this.isTouchBlocked(ch.id, ch.x, ch.y)) {
          this.suppressedNativeTouchIds.add(ch.id);
        } else {
          hasAllowedDown = true;
          if (primary === null) {
            primary = ch;
          }
        }
      }
      if (!hasAllowedDown) {
        return;
      }

      const activeTouches = this.filterActiveNativeTouches(touches);
      if (activeTouches.length === 0) {
        return;
      }

      this.stopInertia();
      this.onCapsuleDimmed();
      this.onUserAdjustedViewport();
      if (this.menuExpanded) {
        this.onMenuExpandedChange(false);
        this.nativeTapTracker.cancel();
        this.nativeTouchInput.cancel();
        return;
      }
      this.requestFocusIfAllowed();
      if (primary === null) {
        primary = activeTouches[0];
      }
      const hasMods = this.hasHardwareModifiers(event);
      const norm = this.liveMapToStream(new Offset(primary.x, primary.y), false);
      const gesture = !hasMods ? this.queryImeGesture() : null;
      this.nativeTapTracker.onDown(
        primary.x,
        primary.y,
        nowMs,
        activeTouches.length,
        event.sourceTool === SourceTool.Finger || event.sourceTool === SourceTool.Unknown,
        hasMods,
        norm,
        gesture,
      );
      for (let c = 0; c < changed.length; c++) {
        const ch = changed[c];
        if (ch.type !== TouchType.Down || this.suppressedNativeTouchIds.has(ch.id)) {
          continue;
        }
        const idx = this.indexOfTouchId(activeTouches, ch.id);
        if (idx >= 0) {
          this.dispatchNativeFrame(activeTouches, idx, NATIVE_TOUCH_DOWN, event.sourceTool);
        }
      }
      return;
    }

    if (event.type === TouchType.Move) {
      const activeTouches = this.filterActiveNativeTouches(touches);
      if (activeTouches.length === 0) {
        return;
      }
      if (activeTouches.length === 1) {
        this.nativeTapTracker.onMove(activeTouches[0].x, activeTouches[0].y, activeTouches.length);
      } else {
        this.nativeTapTracker.cancel();
      }
      this.dispatchNativeFrame(activeTouches, -1, NATIVE_TOUCH_MOVE, event.sourceTool);
      return;
    }

    if (event.type === TouchType.Up) {
      const activeTouches = this.filterActiveNativeTouches(touches);
      let primary: TouchObject | null = null;
      let hasAllowedUp = false;
      for (let c = 0; c < changed.length; c++) {
        const ch = changed[c];
        if (ch.type !== TouchType.Up) {
          continue;
        }
        if (this.suppressedNativeTouchIds.has(ch.id)) {
          this.suppressedNativeTouchIds.delete(ch.id);
        } else {
          hasAllowedUp = true;
          if (primary === null) {
            primary = ch;
          }
        }
      }
      if (!hasAllowedUp) {
        return;
      }
      if (primary === null && activeTouches.length > 0) {
        primary = activeTouches[0];
      }
      if (primary !== null) {
        const norm = this.liveMapToStream(new Offset(primary.x, primary.y), false);
        const tap = this.nativeTapTracker.onUp(primary.x, primary.y, nowMs, activeTouches.length, norm);
        if (tap !== null) {
          this.onConfirmedTapUp(tap.gesture, tap.norm);
        }
      }
      for (let c = 0; c < changed.length; c++) {
        const ch = changed[c];
        if (ch.type !== TouchType.Up) {
          continue;
        }
        const idx = this.indexOfTouchId(activeTouches, ch.id);
        if (idx >= 0) {
          this.dispatchNativeFrame(activeTouches, idx, NATIVE_TOUCH_UP, event.sourceTool);
        }
      }
    }
  }

  private indexOfTouchId(touches: TouchObject[], id: number): number {
    for (let i = 0; i < touches.length; i++) {
      if (touches[i].id === id) {
        return i;
      }
    }
    return -1;
  }

  private dispatchNativeFrame(
    touches: TouchObject[],
    changedIndex: number,
    phase: number,
    sourceTool: SourceTool,
  ): void {
    const isFingerTool = sourceTool === SourceTool.Finger || sourceTool === SourceTool.Unknown;
    this.nativeTouchInput.frame(
      touches.length,
      changedIndex,
      phase,
      (index: number): number => touches[index].id,
      (_index: number): boolean => isFingerTool,
      (index: number, clamp: boolean): [number, number] | null =>
        this.liveMapToStream(new Offset(touches[index].x, touches[index].y), clamp),
    );
  }

  // -------------------------------------------------------------------------
  // Main Finger Touch path (Direct & Precision Trackpad)
  // -------------------------------------------------------------------------

  private isPointInBlockedRect(x: number, y: number): boolean {
    const r = this.blockedRect;
    if (r === null || r.width <= 0 || r.height <= 0) {
      return false;
    }
    const pad: number = 4;
    return x >= r.x - pad && x <= r.x + r.width + pad && y >= r.y - pad && y <= r.y + r.height + pad;
  }

  private isTouchBlocked(id: number, x: number, y: number): boolean {
    return this.isTouchClaimed(id) || this.isPointInBlockedRect(x, y);
  }

  private handleTouchEvent(event: TouchEvent): void {
    if (!this.gesturesEnabled) {
      return;
    }
    if (event.source === SourceType.Mouse) {
      return;
    }
    if (this.handleStylusTouch(event)) {
      return;
    }
    if (this.externalMouseActive) {
      this.onExternalMouseActiveChange(false);
    }

    // Native multi-touch exclusively routes through NativeTouchInput (suppresses mouse & local pinch).
    if (this.nativeInteractive) {
      this.handleNativeMultiTouch(event);
      return;
    }

    // TouchType.Cancel MUST route strictly to cancelActiveGesture() / cancelPendingTap().
    if (event.type === TouchType.Cancel) {
      this.suppressedTouchIds.clear();
      this.stopInertia();
      this.cancelFingerGestures();
      return;
    }

    const nowMs = nsToMs(event.timestamp);
    this.previousImeLiftY = this.currentImeLiftY;
    this.currentImeLiftY = this.imeLiftY;

    const changed = event.changedTouches;
    if (event.type === TouchType.Down) {
      for (let i = 0; i < changed.length; i++) {
        const ch = changed[i];
        if (ch.type === TouchType.Down && this.isTouchBlocked(ch.id, ch.x, ch.y)) {
          this.suppressedTouchIds.add(ch.id);
        }
      }
    }

    // Collect currently live touches strictly by Down | Move, skipping suppressed touches
    this.pressedBuffer.clear();
    const touches = event.touches;
    for (let i = 0; i < touches.length; i++) {
      const t = touches[i];
      if ((t.type === TouchType.Down || t.type === TouchType.Move) && !this.suppressedTouchIds.has(t.id)) {
        this.pressedBuffer.add(t.id, new Offset(t.x, t.y), nowMs);
      }
    }

    // Handle active gesture swallowing after dismissing menuExpanded
    if (this.activeTouchRoute === ActiveTouchRoute.SwallowUntilUp) {
      if (event.type === TouchType.Up) {
        for (let i = 0; i < changed.length; i++) {
          if (changed[i].type === TouchType.Up) {
            this.suppressedTouchIds.delete(changed[i].id);
          }
        }
      }
      if (this.pressedBuffer.size === 0) {
        this.activeTouchRoute = ActiveTouchRoute.None;
      }
      return;
    }

    // Start of a new finger gesture
    if (this.activeTouchRoute === ActiveTouchRoute.None) {
      if (event.type === TouchType.Up) {
        for (let i = 0; i < changed.length; i++) {
          if (changed[i].type === TouchType.Up) {
            this.suppressedTouchIds.delete(changed[i].id);
          }
        }
      }
      if (event.type !== TouchType.Down || this.pressedBuffer.size === 0) {
        return;
      }
      const firstTouch = this.pressedBuffer.get(0);
      const hasMods = this.hasHardwareModifiers(event);
      this.imeGesture = !hasMods ? this.queryImeGesture() : null;
      this.onCancelLongPressRing();
      this.onDirectHoldArmedPos(null);
      this.onCapsuleDimmed();
      this.onUserAdjustedViewport();

      if (this.menuExpanded) {
        this.stopInertia();
        this.trackpadCtrl.cancelPendingTap();
        this.onMenuExpandedChange(false);
        this.activeTouchRoute = ActiveTouchRoute.SwallowUntilUp;
        return;
      }

      this.requestFocusIfAllowed();
      const useDirect = this.allowDirectMultiTouch && this.touchMode === TouchMode.Direct;
      if (useDirect) {
        this.activeTouchRoute = ActiveTouchRoute.Direct;
        this.directOnVideo = this.liveMapToStream(firstTouch.pos, false) !== null;
        if (this.directOnVideo) {
          this.trackpadCtrl.flushPendingTap();
        } else {
          this.trackpadCtrl.cancelPendingTap();
        }
        this.directCtrl.onFirstDown(firstTouch.pos, nowMs, firstTouch.id, this.directOnVideo);
        if (
          this.directOnVideo &&
          this.directCtrl.mode === DirectGesture.Pending &&
          this.feedbackPrefs.directHoldRing
        ) {
          this.onStartLongPressRing(firstTouch.pos, DIRECT_LONG_PRESS_MS);
        }
        this.scheduleLongPressTimer(true, nowMs);
        if (this.pressedBuffer.size > 1) {
          const done = this.directCtrl.onTouchPoints(this.pressedBuffer, nowMs, this.directOnVideo);
          if (this.directCtrl.mode !== DirectGesture.Pending) {
            this.clearLongPressTimer();
            this.onCancelLongPressRing();
          }
          if (done) {
            this.finishDirectGestureCleanup();
          }
        }
      } else {
        this.activeTouchRoute = ActiveTouchRoute.Trackpad;
        this.cursorChecked = false;
        const wallNow = Date.now();
        if (this.lastLocalMoveMs < 0 || wallNow - this.lastLocalMoveMs >= 300) {
          if (this.hostCursor.visible) {
            this.setLocalCursorNorm(this.hostCursor.normX, this.hostCursor.normY);
          }
        }
        this.trackpadCtrl.onFirstDown(firstTouch.pos, nowMs, firstTouch.id);
        if (this.trackpadCtrl.mode === PadGesture.Pending && this.feedbackPrefs.trackpadHoldRing) {
          const cursorPos = this.liveStreamToScreen(this.localCursorNormX, this.localCursorNormY);
          if (cursorPos !== null) {
            this.onStartLongPressRing(cursorPos, GESTURE_LONG_PRESS_MS);
          }
        }
        this.scheduleLongPressTimer(false, nowMs);
        if (this.pressedBuffer.size > 1) {
          const done = this.trackpadCtrl.onTouchPoints(this.pressedBuffer, nowMs);
          if (this.trackpadCtrl.mode !== PadGesture.Pending) {
            this.clearLongPressTimer();
            this.onCancelLongPressRing();
          }
          if (done) {
            this.finishTrackpadGestureCleanup();
          }
        }
      }
      return;
    }

    // Ongoing finger gesture: observe finger lifts and new downs on letterboxing
    for (let i = 0; i < changed.length; i++) {
      const ch = changed[i];
      if (ch.type === TouchType.Up) {
        if (this.suppressedTouchIds.has(ch.id)) {
          this.suppressedTouchIds.delete(ch.id);
          continue;
        }
        if (this.activeTouchRoute === ActiveTouchRoute.Direct) {
          this.directCtrl.onFingerLift(ch.id, new Offset(ch.x, ch.y));
        } else if (this.activeTouchRoute === ActiveTouchRoute.Trackpad) {
          this.trackpadCtrl.onFingerLift(ch.id, new Offset(ch.x, ch.y));
        }
      } else if (ch.type === TouchType.Down && this.activeTouchRoute === ActiveTouchRoute.Direct) {
        if (this.suppressedTouchIds.has(ch.id)) {
          continue;
        }
        if (this.liveMapToStream(new Offset(ch.x, ch.y), false) === null) {
          this.directOnVideo = false;
        }
      }
    }

    if (this.activeTouchRoute === ActiveTouchRoute.Direct) {
      const done = this.directCtrl.onTouchPoints(this.pressedBuffer, nowMs, this.directOnVideo);
      if (this.directCtrl.mode !== DirectGesture.Pending) {
        this.clearLongPressTimer();
        this.onCancelLongPressRing();
      }
      if (done) {
        this.finishDirectGestureCleanup();
      }
    } else if (this.activeTouchRoute === ActiveTouchRoute.Trackpad) {
      const done = this.trackpadCtrl.onTouchPoints(this.pressedBuffer, nowMs);
      if (this.trackpadCtrl.mode !== PadGesture.Pending) {
        this.clearLongPressTimer();
        this.onCancelLongPressRing();
      }
      if (done) {
        this.finishTrackpadGestureCleanup();
      }
    }
  }

  private finishDirectGestureCleanup(): void {
    this.clearLongPressTimer();
    this.clearDirectEdgeTimer();
    this.onCancelLongPressRing();
    this.onDirectHoldArmedPos(null);
    this.onDirectDragPos(null);
    this.directCtrl.onGestureFinally();
    this.activeTouchRoute = ActiveTouchRoute.None;
  }

  private finishTrackpadGestureCleanup(): void {
    this.clearLongPressTimer();
    this.onCancelLongPressRing();
    this.trackpadCtrl.onGestureFinally();
    this.activeTouchRoute = ActiveTouchRoute.None;
  }

  // -------------------------------------------------------------------------
  // External Mouse & Hardware Axis Wheel (API 17+)
  // -------------------------------------------------------------------------

  private moveExternalMouseTo(x: number, y: number, updateLastTap: boolean): void {
    const mapped = this.liveMapToStream(new Offset(x, y), true);
    if (mapped !== null) {
      this.setLocalCursorNorm(mapped[0], mapped[1]);
      if (updateLastTap) {
        this.onLastTapNormChange(mapped[0], mapped[1]);
      }
      this.onMouseMove(mapped[0], mapped[1]);
    }
  }

  private handleMouseEvent(event: MouseEvent): void {
    if (!this.gesturesEnabled || (this.gameMouse !== null && this.gameMouse.granted)) {
      return;
    }
    const nowMs = nsToMs(event.timestamp);
    if (event.action === MouseAction.Press) {
      this.stopInertia();
      this.onExternalMouseActiveChange(true);
      this.onCapsuleDimmed();
      this.onUserAdjustedViewport();
      if (this.autoIme !== null) {
        this.autoIme.invalidate();
      }
      if (this.menuExpanded) {
        this.onMenuExpandedChange(false);
        return;
      }
      if (!this.isPointInBlockedRect(event.x, event.y)) {
        this.requestFocusIfAllowed();
      }
      this.moveExternalMouseTo(event.x, event.y, true);
      this.externalMouseCtrl.onMouseEvent(event, nowMs);
      return;
    }

    if (event.action === MouseAction.Move) {
      this.onExternalMouseActiveChange(true);
      this.moveExternalMouseTo(event.x, event.y, false);
      this.externalMouseCtrl.onMouseEvent(event, nowMs);
      if (this.externalMouseCtrl.currentHeldButtons().size > 0) {
        this.edgeAutoPan(new Offset(event.x, event.y));
      }
      return;
    }

    if (event.action === MouseAction.Release) {
      this.moveExternalMouseTo(event.x, event.y, false);
      this.externalMouseCtrl.onMouseEvent(event, nowMs);
      if (this.externalMouseCtrl.currentHeldButtons().size === 0) {
        this.onReleaseModifiers();
      }
    }
  }

  private handleAxisEvent(event: AxisEvent): void {
    if (!this.gesturesEnabled) {
      return;
    }
    // Isolate touchpad pinch axis from hardware scroll wheel
    const pinchScale = this.readAxisPinchScale(event);
    if (pinchScale > 0 || (this.axisPinchActive && (event.action === AxisAction.END || event.action === AxisAction.CANCEL))) {
      this.handleTouchpadPinchAxis(event, pinchScale);
      return;
    }

    const vAxis = event.getVerticalAxisValue();
    const hAxis = event.getHorizontalAxisValue();
    if (vAxis === 0 && hAxis === 0) {
      return;
    }
    this.stopInertia();
    this.onExternalMouseActiveChange(true);

    const stepVp = event.scrollStep !== undefined && event.scrollStep > 0 ? event.scrollStep : DEFAULT_WHEEL_STEP_VP;
    if (this.gameMouse !== null && this.gameMouse.granted) {
      this.gameMouse.onCapturedScroll(-vAxis / stepVp, hAxis / stepVp);
      return;
    }

    this.moveExternalMouseTo(event.x, event.y, false);
    if (vAxis !== 0) {
      let vDelta = Math.trunc((-vAxis / stepVp) * WINDOWS_WHEEL_DELTA);
      if (vDelta === 0) {
        vDelta = vAxis < 0 ? WINDOWS_WHEEL_DELTA : -WINDOWS_WHEEL_DELTA;
      }
      this.onWheel(vDelta, false);
    }
    if (hAxis !== 0) {
      let hDelta = Math.trunc((hAxis / stepVp) * WINDOWS_WHEEL_DELTA);
      if (hDelta === 0) {
        hDelta = hAxis > 0 ? WINDOWS_WHEEL_DELTA : -WINDOWS_WHEEL_DELTA;
      }
      this.onWheel(hDelta, true);
    }
  }

  private readAxisPinchScale(event: AxisEvent): number {
    if (deviceInfo.sdkApiVersion >= API_LEVEL_AXIS_PINCH) {
      try {
        const s = event.getPinchAxisScaleValue();
        if (Number.isFinite(s) && s > 0) {
          return s;
        }
      } catch (_err) {
        // Fall through to axisPinch property
      }
    }
    if (event.axisPinch !== undefined && Number.isFinite(event.axisPinch) && event.axisPinch > 0) {
      return event.axisPinch;
    }
    return 0;
  }

  private handleTouchpadPinchAxis(event: AxisEvent, pinchScale: number): void {
    const pos = new Offset(event.x, event.y);
    if (event.action === AxisAction.BEGIN || !this.axisPinchActive) {
      this.stopInertia();
      this.axisPinchActive = true;
      this.lastAxisPinchScale = pinchScale > 0 ? pinchScale : 1;
      this.lastAxisPinchPos = pos;
      return;
    }
    if (event.action === AxisAction.UPDATE && pinchScale > 0 && this.lastAxisPinchScale > 0) {
      const prevSpan = 100 * this.lastAxisPinchScale;
      const nextSpan = 100 * pinchScale;
      this.applyLocalPinchPan(pos, this.lastAxisPinchPos, nextSpan, prevSpan, false, this.imeLiftY);
      this.lastAxisPinchScale = pinchScale;
      this.lastAxisPinchPos = pos;
      return;
    }
    if (event.action === AxisAction.END || event.action === AxisAction.CANCEL) {
      this.axisPinchActive = false;
      this.lastAxisPinchScale = 1;
      if (event.action === AxisAction.END) {
        this.startZoomBounceIfNeeded();
      }
    }
  }

  build(): void {
    Stack()
      .id(this.focusId)
      .width('100%')
      .height('100%')
      .backgroundColor(Color.Transparent)
      .focusable(true)
      .focusOnTouch(this.connected && this.gesturesEnabled && !this.imeActive && !this.sheetCoveringDesktop)
      .defaultFocus(true)
      .hitTestBehavior(HitTestMode.Default)
      .onAreaChange((_oldArea: Area, newArea: Area): void => {
        const w = typeof newArea.width === 'number' ? newArea.width : 0;
        const h = typeof newArea.height === 'number' ? newArea.height : 0;
        if (Math.abs(w - this.containerW) > 0.5 || Math.abs(h - this.containerH) > 0.5) {
          this.containerW = w;
          this.containerH = h;
          this.onContainerSizeChange(new IntSize(w, h));
        }
      })
      .onTouch((event: TouchEvent): void => {
        this.handleTouchEvent(event);
      })
      .onMouse((event: MouseEvent): void => {
        this.handleMouseEvent(event);
      })
      .onHover((isHover: boolean): void => {
        if (!isHover && this.externalMouseActive) {
          this.onExternalMouseActiveChange(false);
        }
      })
      .attributeModifier(this.axisModifier)
      .onFocus((): void => {
        this.windowFocused = true;
      })
      .onBlur((): void => {
        this.handleFocusLost();
      })
      .onKeyEvent((event: KeyEvent): void => {
        if (this.onHardwareKeyEvent(event)) {
          event.stopPropagation();
        }
      })
  }
}
