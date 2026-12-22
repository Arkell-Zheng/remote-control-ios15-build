import { KeyCode } from '@kit.InputKit';
import { remote } from '../core/Remote';
import { CursorState, MonitorInfo, StreamInfo, TouchMode } from '../core/Models';
import { haptics } from '../core/Services';
import {
  autoImeController,
  computeCursorOverlayRect,
  computeImeViewportShift,
  computeVideoRect,
  CursorOverlayRect,
  DIRECT_LONG_PRESS_MS,
  GESTURE_LONG_PRESS_MS,
  GestureEngineCallbacks,
  GestureEngineConfig,
  hostDesktopToScreenScale,
  mapNormToScreen,
  mapScreenToHost,
  MIN_CURSOR_BOX_VP,
  TouchGestureEngine,
  TouchSample,
  ViewportRect,
} from '../input/TouchGestureEngine';
import { ImeFocusAnchor } from './DirectIme';
import { ScanCodes } from './KeyBar';

const RIPPLE_DURATION_MS: number = 240;
const OVERLAY_FRAME_MS: number = 16;

// Protocol button indices expected by rc_ohos_send_mouse_button (0..=4).
const MOUSE_BTN_NONE: number = -1;
const MOUSE_BTN_LEFT: number = 0;
const MOUSE_BTN_RIGHT: number = 1;
const MOUSE_BTN_MIDDLE: number = 2;
const MOUSE_BTN_BACK: number = 3;
const MOUSE_BTN_FORWARD: number = 4;

interface FallbackArrowGeometry {
  boxW: number;
  boxH: number;
  strokeVp: number;
  strokePad: number;
  points: Array<[number, number]>;
}

class DesktopXComponentController extends XComponentController {
  private readonly onCreatedCb: (surfaceId: string) => void;
  private readonly onDestroyedCb: (surfaceId: string) => void;

  constructor(
    onCreated: (surfaceId: string) => void,
    onDestroyed: (surfaceId: string) => void
  ) {
    super();
    this.onCreatedCb = onCreated;
    this.onDestroyedCb = onDestroyed;
  }

  onSurfaceCreated(surfaceId: string): void {
    this.onCreatedCb(surfaceId);
  }

  onSurfaceDestroyed(surfaceId: string): void {
    this.onDestroyedCb(surfaceId);
  }
}

/**
 * Maps HarmonyOS `@kit.InputKit` KeyCode values to PC Set-1 scan codes.
 * When `isHostMac` is true, Meta maps to Command (`0x1D`) and Ctrl maps to Control (`0xE05B`).
 */
export function mapHarmonyKeyToScan(keyCode: number, isHostMac: boolean): number {
  switch (keyCode) {
    case KeyCode.KEYCODE_Q: return 0x10;
    case KeyCode.KEYCODE_W: return 0x11;
    case KeyCode.KEYCODE_E: return 0x12;
    case KeyCode.KEYCODE_R: return 0x13;
    case KeyCode.KEYCODE_T: return 0x14;
    case KeyCode.KEYCODE_Y: return 0x15;
    case KeyCode.KEYCODE_U: return 0x16;
    case KeyCode.KEYCODE_I: return 0x17;
    case KeyCode.KEYCODE_O: return 0x18;
    case KeyCode.KEYCODE_P: return 0x19;
    case KeyCode.KEYCODE_A: return 0x1E;
    case KeyCode.KEYCODE_S: return 0x1F;
    case KeyCode.KEYCODE_D: return 0x20;
    case KeyCode.KEYCODE_F: return 0x21;
    case KeyCode.KEYCODE_G: return 0x22;
    case KeyCode.KEYCODE_H: return 0x23;
    case KeyCode.KEYCODE_J: return 0x24;
    case KeyCode.KEYCODE_K: return 0x25;
    case KeyCode.KEYCODE_L: return 0x26;
    case KeyCode.KEYCODE_Z: return 0x2C;
    case KeyCode.KEYCODE_X: return 0x2D;
    case KeyCode.KEYCODE_C: return 0x2E;
    case KeyCode.KEYCODE_V: return 0x2F;
    case KeyCode.KEYCODE_B: return 0x30;
    case KeyCode.KEYCODE_N: return 0x31;
    case KeyCode.KEYCODE_M: return 0x32;

    // Digits 0..9
    case KeyCode.KEYCODE_1: return 0x02;
    case KeyCode.KEYCODE_2: return 0x03;
    case KeyCode.KEYCODE_3: return 0x04;
    case KeyCode.KEYCODE_4: return 0x05;
    case KeyCode.KEYCODE_5: return 0x06;
    case KeyCode.KEYCODE_6: return 0x07;
    case KeyCode.KEYCODE_7: return 0x08;
    case KeyCode.KEYCODE_8: return 0x09;
    case KeyCode.KEYCODE_9: return 0x0A;
    case KeyCode.KEYCODE_0: return 0x0B;

    // Editing & Navigation
    case KeyCode.KEYCODE_ESCAPE: return ScanCodes.ESC;
    case KeyCode.KEYCODE_DEL: return ScanCodes.BACKSPACE;
    case KeyCode.KEYCODE_FORWARD_DEL: return ScanCodes.DELETE;
    case KeyCode.KEYCODE_TAB: return ScanCodes.TAB;
    case KeyCode.KEYCODE_ENTER:
    case KeyCode.KEYCODE_NUMPAD_ENTER: return ScanCodes.ENTER;
    case KeyCode.KEYCODE_SPACE: return ScanCodes.SPACE;
    case KeyCode.KEYCODE_CAPS_LOCK: return 0x3A;
    case KeyCode.KEYCODE_DPAD_UP: return ScanCodes.UP;
    case KeyCode.KEYCODE_DPAD_DOWN: return ScanCodes.DOWN;
    case KeyCode.KEYCODE_DPAD_LEFT: return ScanCodes.LEFT;
    case KeyCode.KEYCODE_DPAD_RIGHT: return ScanCodes.RIGHT;
    case KeyCode.KEYCODE_MOVE_HOME: return ScanCodes.HOME;
    case KeyCode.KEYCODE_MOVE_END: return ScanCodes.END;
    case KeyCode.KEYCODE_PAGE_UP: return ScanCodes.PGUP;
    case KeyCode.KEYCODE_PAGE_DOWN: return ScanCodes.PGDN;
    case KeyCode.KEYCODE_INSERT: return 0xE052;
    case KeyCode.KEYCODE_SYSRQ: return 0xE037;

    // Punctuation
    case KeyCode.KEYCODE_MINUS: return 0x0C;
    case KeyCode.KEYCODE_EQUALS: return 0x0D;
    case KeyCode.KEYCODE_LEFT_BRACKET: return 0x1A;
    case KeyCode.KEYCODE_RIGHT_BRACKET: return 0x1B;
    case KeyCode.KEYCODE_SEMICOLON: return 0x27;
    case KeyCode.KEYCODE_APOSTROPHE: return 0x28;
    case KeyCode.KEYCODE_GRAVE: return 0x29;
    case KeyCode.KEYCODE_BACKSLASH: return 0x2B;
    case KeyCode.KEYCODE_COMMA: return 0x33;
    case KeyCode.KEYCODE_PERIOD: return 0x34;
    case KeyCode.KEYCODE_SLASH: return 0x35;

    // Function keys F1..F12
    case KeyCode.KEYCODE_F1: return ScanCodes.fnKey(1);
    case KeyCode.KEYCODE_F2: return ScanCodes.fnKey(2);
    case KeyCode.KEYCODE_F3: return ScanCodes.fnKey(3);
    case KeyCode.KEYCODE_F4: return ScanCodes.fnKey(4);
    case KeyCode.KEYCODE_F5: return ScanCodes.fnKey(5);
    case KeyCode.KEYCODE_F6: return ScanCodes.fnKey(6);
    case KeyCode.KEYCODE_F7: return ScanCodes.fnKey(7);
    case KeyCode.KEYCODE_F8: return ScanCodes.fnKey(8);
    case KeyCode.KEYCODE_F9: return ScanCodes.fnKey(9);
    case KeyCode.KEYCODE_F10: return ScanCodes.fnKey(10);
    case KeyCode.KEYCODE_F11: return ScanCodes.fnKey(11);
    case KeyCode.KEYCODE_F12: return ScanCodes.fnKey(12);

    // Modifiers (with Mac host mapping)
    case KeyCode.KEYCODE_SHIFT_LEFT: return ScanCodes.SHIFT;
    case KeyCode.KEYCODE_SHIFT_RIGHT: return 0x36;
    case KeyCode.KEYCODE_ALT_LEFT: return ScanCodes.ALT;
    case KeyCode.KEYCODE_ALT_RIGHT: return 0xE038;
    case KeyCode.KEYCODE_CTRL_LEFT: return isHostMac ? ScanCodes.WIN : ScanCodes.CTRL;
    case KeyCode.KEYCODE_CTRL_RIGHT: return isHostMac ? ScanCodes.WIN : 0xE01D;
    case KeyCode.KEYCODE_META_LEFT: return isHostMac ? ScanCodes.CTRL : ScanCodes.WIN;
    case KeyCode.KEYCODE_META_RIGHT: return isHostMac ? 0xE01D : 0xE05C;
    default: return 0;
  }
}

function mapMouseButtonToProtocol(button: MouseButton): number {
  switch (button) {
    case MouseButton.Left: return MOUSE_BTN_LEFT;
    case MouseButton.Right: return MOUSE_BTN_RIGHT;
    case MouseButton.Middle: return MOUSE_BTN_MIDDLE;
    case MouseButton.Back: return MOUSE_BTN_BACK;
    case MouseButton.Forward: return MOUSE_BTN_FORWARD;
    default: return MOUSE_BTN_NONE;
  }
}

/**
 * Independent screen-space cursor overlay sub-component.
 * Bound ONLY to `@StorageProp('rcCursor')` so 60Hz host cursor updates never trigger
 * re-renders of the video `XComponent` or surrounding HUD toolbars.
 *
 * Matches Android `FullscreenOverlays.kt` `CursorOverlay` & `FallbackArrowCursor` 1:1.
 */
@Component
struct CursorOverlay {
  @StorageProp('rcCursor') cursor: CursorState | undefined = undefined;
  @Prop containerW: number = 0;
  @Prop containerH: number = 0;
  @Prop streamW: number = 1920;
  @Prop streamH: number = 1080;
  @Prop monitorW: number = 0;
  @Prop monitorH: number = 0;
  @Prop zoom: number = 1.0;
  @Prop panX: number = 0;
  @Prop panY: number = 0;
  @Prop imeLiftY: number = 0;
  @Prop localNormX: number = 0.5;
  @Prop localNormY: number = 0.5;
  @Prop forceVisible: boolean = false;

  private shouldRender(): boolean {
    if (this.containerW <= 0 || this.containerH <= 0) {
      return false;
    }
    if (this.forceVisible) {
      return true;
    }
    return this.cursor !== undefined && this.cursor.posVisible;
  }

  private resolvedNormX(): number {
    if (this.cursor !== undefined && this.cursor.posVisible) {
      return this.cursor.normX;
    }
    return this.localNormX;
  }

  private resolvedNormY(): number {
    if (this.cursor !== undefined && this.cursor.posVisible) {
      return this.cursor.normY;
    }
    return this.localNormY;
  }

  private hostToScreen(): number {
    return hostDesktopToScreenScale(
      this.containerW,
      this.containerH,
      this.streamW,
      this.streamH,
      this.monitorW,
      this.monitorH,
      this.zoom
    );
  }

  private bitmapRect(cur: CursorState): CursorOverlayRect {
    const pos = mapNormToScreen(
      this.resolvedNormX(),
      this.resolvedNormY(),
      this.containerW,
      this.containerH,
      this.streamW,
      this.streamH,
      this.zoom,
      this.panX,
      this.panY,
      this.imeLiftY
    );
    const sx = pos !== null ? pos.x : 0;
    const sy = pos !== null ? pos.y : 0;
    return computeCursorOverlayRect(
      sx,
      sy,
      cur.width,
      cur.height,
      cur.dispW,
      cur.dispH,
      cur.hotspotX,
      cur.hotspotY,
      this.hostToScreen()
    );
  }

  private fallbackGeometry(): FallbackArrowGeometry {
    const s = Math.max(17 * this.hostToScreen(), MIN_CURSOR_BOX_VP * 0.6) / 1.12;
    const strokeVp = 2.6;
    const strokePad = strokeVp * 0.6;
    const boxW = s * 0.76 + strokePad * 2;
    const boxH = s * 1.12 + strokePad * 2;
    const p = strokePad;
    const points: Array<[number, number]> = [
      [p, p],
      [p, p + s],
      [p + s * 0.28, p + s * 0.74],
      [p + s * 0.50, p + s * 1.12],
      [p + s * 0.66, p + s * 1.04],
      [p + s * 0.44, p + s * 0.66],
      [p + s * 0.76, p + s * 0.62],
    ];
    return {
      boxW: boxW,
      boxH: boxH,
      strokeVp: strokeVp,
      strokePad: strokePad,
      points: points,
    };
  }

  private fallbackPosX(strokePad: number): number {
    const pos = mapNormToScreen(
      this.resolvedNormX(),
      this.resolvedNormY(),
      this.containerW,
      this.containerH,
      this.streamW,
      this.streamH,
      this.zoom,
      this.panX,
      this.panY,
      this.imeLiftY
    );
    return (pos !== null ? pos.x : 0) - strokePad;
  }

  private fallbackPosY(strokePad: number): number {
    const pos = mapNormToScreen(
      this.resolvedNormX(),
      this.resolvedNormY(),
      this.containerW,
      this.containerH,
      this.streamW,
      this.streamH,
      this.zoom,
      this.panX,
      this.panY,
      this.imeLiftY
    );
    return (pos !== null ? pos.y : 0) - strokePad;
  }

  build() {
    Stack({ alignContent: Alignment.TopStart }) {
      if (this.shouldRender()) {
        this.CursorGraphic()
      }
    }
    .width('100%')
    .height('100%')
    .hitTestBehavior(HitTestMode.None)
  }

  @Builder
  private CursorGraphic() {
    if (this.cursor !== undefined && this.cursor.pixelMap !== undefined) {
      this.BitmapCursor()
    } else {
      this.VectorFallbackCursor(this.fallbackGeometry())
    }
  }

  @Builder
  private BitmapCursor() {
    if (this.cursor !== undefined && this.cursor.pixelMap !== undefined) {
      Image(this.cursor.pixelMap)
        .width(this.bitmapRect(this.cursor).drawW)
        .height(this.bitmapRect(this.cursor).drawH)
        .objectFit(ImageFit.Fill)
        .interpolation(ImageInterpolation.Low)
        .position({
          x: this.bitmapRect(this.cursor).offX,
          y: this.bitmapRect(this.cursor).offY,
        })
        .hitTestBehavior(HitTestMode.None)
    }
  }

  @Builder
  private VectorFallbackCursor(geo: FallbackArrowGeometry) {
    // 1:1 Android FallbackArrowCursor: dark #CC0D0D12 2.6vp Round-join stroke under #FFFFFFFF fill, no shadow.
    Stack({ alignContent: Alignment.TopStart }) {
      Polygon({ width: geo.boxW, height: geo.boxH })
        .points(geo.points)
        .fill(Color.Transparent)
        .stroke('#CC0D0D12')
        .strokeWidth(geo.strokeVp)
        .strokeLineJoin(LineJoinStyle.Round)
        .antiAlias(true)
      Polygon({ width: geo.boxW, height: geo.boxH })
        .points(geo.points)
        .fill('#FFFFFFFF')
        .antiAlias(true)
    }
    .width(geo.boxW)
    .height(geo.boxH)
    .position({
      x: this.fallbackPosX(geo.strokePad),
      y: this.fallbackPosY(geo.strokePad),
    })
    .hitTestBehavior(HitTestMode.None)
  }
}

/**
 * Fullscreen remote desktop video surface with XComponent hardware decode binding,
 * zoom/pan + IME viewport lift transform, Vento Trackpad / Direct Touch gesture engine,
 * independent 60Hz screen-space cursor overlay, animated Canvas touch feedback overlays,
 * external mouse & stylus pen pass-through, and hardware keyboard pass-through.
 */
@Component
export struct DesktopView {
  @StorageProp('rcStreamInfo') @Watch('onStreamInfoChanged') streamInfo: StreamInfo | undefined = undefined;
  @StorageProp('rcMonitors') monitors: MonitorInfo[] = [];
  @StorageProp('rcCurrentMonitor') currentMonitorIndex: number = 0;
  @StorageProp('rcHostMac') isHostMac: boolean = false;
  @StorageProp('rcRelativeMouse') relativeMouse: boolean = false;
  @StorageProp('rcImeHeightVp') @Watch('recomputeImeLift') imeHeightVp: number = 0;
  @StorageProp('rcKeyBarRect') @Watch('recomputeImeLift') keyBarRect: ViewportRect | undefined = undefined;
  @StorageProp('rcImeFocusAnchor') @Watch('recomputeImeLift') imeFocusAnchor: ImeFocusAnchor | undefined = undefined;
  @StorageProp('rcSessionToken') @Watch('onSessionTokenChanged') sessionToken: number = 0;

  @Prop @Watch('syncEngineConfig') touchMode: TouchMode = 'trackpad';
  @Prop @Watch('syncEngineConfig') imeLiftY: number = 0;
  @Prop @Watch('recomputeImeLift') imeActive: boolean = false;
  @Prop doubleTapZoomEnabled: boolean = false;

  hasActiveModifier: () => boolean = () => false;
  onToggleKeyboard: () => void = () => {};
  onReleaseModifiers: () => void = () => {};
  onTapUpConfirmed: (normX: number, normY: number) => void = () => {};
  onViewportChanged: (zoom: number, panX: number, panY: number) => void = () => {};
  onUserInteract: () => void = () => {};

  @State private containerW: number = 0;
  @State private containerH: number = 0;
  @State private zoom: number = 1.0;
  @State private panX: number = 0;
  @State private panY: number = 0;
  @State private computedImeLiftY: number = 0;

  @State private localCursorNormX: number = 0.5;
  @State private localCursorNormY: number = 0.5;
  @State private externalMouseActive: boolean = false;

  // Touch feedback overlay visibility flags (Canvas renders only while active).
  @State private overlayActive: boolean = false;

  private readonly xController: DesktopXComponentController = new DesktopXComponentController(
    (surfaceId: string) => {
      if (this.surfaceId === surfaceId) {
        return;
      }
      if (this.surfaceId.length > 0) {
        remote.detachSurface(this.surfaceId);
      }
      this.surfaceId = surfaceId;
      remote.attachSurface(surfaceId);
    },
    (surfaceId: string) => {
      const targetId = surfaceId.length > 0 ? surfaceId : this.surfaceId;
      if (targetId.length > 0) {
        remote.detachSurface(targetId);
      }
      if (this.surfaceId === targetId) {
        this.surfaceId = '';
      }
    }
  );
  private readonly overlaySettings: RenderingContextSettings = new RenderingContextSettings(true);
  private readonly overlayCtx: CanvasRenderingContext2D = new CanvasRenderingContext2D(this.overlaySettings);
  private overlayCanvasReady: boolean = false;

  private surfaceId: string = '';
  private engine: TouchGestureEngine | undefined = undefined;
  private overlayTimer: number = -1;

  // Animated ripple state
  private rippleVisible: boolean = false;
  private rippleX: number = 0;
  private rippleY: number = 0;
  private rippleIsRight: boolean = false;
  private rippleStartMs: number = 0;

  // Long-press charging ring state
  private lpRingVisible: boolean = false;
  private lpRingX: number = 0;
  private lpRingY: number = 0;
  private lpRingStartMs: number = 0;
  private lpRingDurationMs: number = GESTURE_LONG_PRESS_MS;

  // Hold-armed ring state
  private holdArmedVisible: boolean = false;
  private holdArmedX: number = 0;
  private holdArmedY: number = 0;

  // Direct-touch drag indicator state
  private directDragVisible: boolean = false;
  private directDragX: number = 0;
  private directDragY: number = 0;

  // External mouse & stylus pen state
  private externalMouseButtonsMask: number = 0;
  private penDown: boolean = false;
  private lastTapNormX: number = 0.5;
  private lastTapNormY: number = 0.5;
  private imeTapSeq: number = 0;

  aboutToAppear(): void {
    const callbacks: GestureEngineCallbacks = {
      onMouseMove: (hostX: number, hostY: number, normX: number, normY: number) => {
        this.localCursorNormX = normX;
        this.localCursorNormY = normY;
        remote.sendMouseMove(hostX, hostY);
      },
      onMouseButton: (button: number, down: boolean) => {
        remote.sendMouseButton(button, down);
      },
      onWheel: (delta: number, horizontal: boolean) => {
        remote.sendWheel(delta, horizontal);
      },
      onViewportChange: (nextZoom: number, nextPanX: number, nextPanY: number) => {
        this.zoom = nextZoom;
        this.panX = nextPanX;
        this.panY = nextPanY;
        this.onViewportChanged(nextZoom, nextPanX, nextPanY);
      },
      onToggleKeyboard: () => {
        this.onToggleKeyboard();
      },
      onReleaseModifiers: () => {
        this.onReleaseModifiers();
      },
      onHaptic: (heavy: boolean, _isDirect: boolean) => {
        if (heavy) {
          haptics.heavy();
        } else {
          haptics.light();
        }
      },
      onRipple: (x: number, y: number, isRight: boolean) => {
        this.startRipple(x, y, isRight);
      },
      onLongPressRing: (visible: boolean, x: number, y: number, durationMs: number) => {
        this.lpRingVisible = visible;
        this.lpRingX = x;
        this.lpRingY = y;
        if (visible) {
          this.lpRingStartMs = Date.now();
          this.lpRingDurationMs = durationMs > 0
            ? durationMs
            : (this.touchMode === 'direct' ? DIRECT_LONG_PRESS_MS : GESTURE_LONG_PRESS_MS);
        }
        this.syncOverlayLoop();
      },
      onHoldArmed: (visible: boolean, x: number, y: number) => {
        this.holdArmedVisible = visible;
        this.holdArmedX = x;
        this.holdArmedY = y;
        this.syncOverlayLoop();
      },
      onDirectDragPos: (visible: boolean, x: number, y: number) => {
        this.directDragVisible = visible;
        this.directDragX = x;
        this.directDragY = y;
        this.syncOverlayLoop();
      },
      onTapUpConfirmed: (normX: number, normY: number) => {
        this.lastTapNormX = normX;
        this.lastTapNormY = normY;
        this.recomputeImeLift();
        this.onTapUpConfirmed(normX, normY);
      },
      onLatchImeGesture: (): number | null => {
        return this.canProbeAutoIme() ? autoImeController.interaction : null;
      },
      onInvalidateImeGesture: () => {
        autoImeController.invalidate();
      },
      onConfirmedTapUp: (gesture: number | null, normX: number, normY: number): boolean => {
        if (!this.canProbeAutoIme() || gesture === null) {
          return false;
        }
        return autoImeController.confirm(
          gesture,
          normX,
          normY,
          Date.now(),
          (): number | null => {
            this.imeTapSeq++;
            const seq = this.imeTapSeq;
            remote.imeTapUp(this.sessionToken, seq);
            return seq;
          }
        );
      },
    };
    this.engine = new TouchGestureEngine(this.buildEngineConfig(), callbacks);
  }

  aboutToDisappear(): void {
    this.stopOverlayLoop();
    autoImeController.reset(true);
    if (this.engine !== undefined) {
      this.engine.dispose();
      this.engine = undefined;
    }
    if (this.surfaceId.length > 0) {
      remote.detachSurface(this.surfaceId);
      this.surfaceId = '';
    }
  }

  private canProbeAutoIme(): boolean {
    return !this.isHostMac && !this.hasActiveModifier();
  }

  private onSessionTokenChanged(): void {
    autoImeController.reset(true);
  }

  private streamW(): number {
    return this.streamInfo !== undefined && this.streamInfo.width > 0 ? this.streamInfo.width : 1920;
  }

  private streamH(): number {
    return this.streamInfo !== undefined && this.streamInfo.height > 0 ? this.streamInfo.height : 1080;
  }

  private currentMonitorW(): number {
    const idx = this.currentMonitorIndex;
    if (idx >= 0 && idx < this.monitors.length) {
      return this.monitors[idx].width;
    }
    return 0;
  }

  private currentMonitorH(): number {
    const idx = this.currentMonitorIndex;
    if (idx >= 0 && idx < this.monitors.length) {
      return this.monitors[idx].height;
    }
    return 0;
  }

  private effectiveImeLiftY(): number {
    return this.imeLiftY !== 0 ? this.imeLiftY : this.computedImeLiftY;
  }

  private recomputeImeLift(): void {
    if (this.containerW <= 0 || this.containerH <= 0) {
      this.computedImeLiftY = 0;
      return;
    }
    const bottomInset = this.imeHeightVp > 0 ? this.imeHeightVp : 0;
    if (bottomInset <= 0 && !this.imeActive) {
      if (this.computedImeLiftY !== 0) {
        this.computedImeLiftY = 0;
        this.syncEngineConfig();
      }
      return;
    }
    const anchorX = this.imeFocusAnchor !== undefined ? this.imeFocusAnchor.x : this.lastTapNormX;
    const anchorY = this.imeFocusAnchor !== undefined ? this.imeFocusAnchor.y : this.lastTapNormY;
    const focusScreen = mapNormToScreen(
      anchorX,
      anchorY,
      this.containerW,
      this.containerH,
      this.streamW(),
      this.streamH(),
      this.zoom,
      this.panX,
      this.panY,
      0
    );
    if (focusScreen === null) {
      return;
    }
    const barRect: ViewportRect | null = this.keyBarRect !== undefined ? this.keyBarRect : null;
    const nextLift = computeImeViewportShift(
      focusScreen,
      this.containerH,
      barRect,
      bottomInset,
      24
    );
    if (Math.abs(nextLift - this.computedImeLiftY) > 0.5) {
      this.computedImeLiftY = nextLift;
      this.syncEngineConfig();
    }
  }

  private buildEngineConfig(): GestureEngineConfig {
    const cur = AppStorage.get<CursorState>('rcCursor');
    return {
      containerW: this.containerW,
      containerH: this.containerH,
      streamW: this.streamW(),
      streamH: this.streamH(),
      touchMode: this.touchMode,
      cursorMetaKind: cur !== undefined ? cur.metaKind : 0,
      imeLiftY: this.effectiveImeLiftY(),
      doubleTapZoomEnabled: this.doubleTapZoomEnabled,
      hostCursorVisible: cur !== undefined ? cur.posVisible : false,
      hostCursorNormX: cur !== undefined ? cur.normX : this.localCursorNormX,
      hostCursorNormY: cur !== undefined ? cur.normY : this.localCursorNormY,
      hasActiveModifier: this.hasActiveModifier(),
    };
  }

  private onStreamInfoChanged(): void {
    this.syncEngineConfig();
  }

  private syncEngineConfig(): void {
    if (this.engine !== undefined) {
      this.engine.updateConfig(this.buildEngineConfig());
    }
  }

  private startRipple(x: number, y: number, isRight: boolean): void {
    this.rippleX = x;
    this.rippleY = y;
    this.rippleIsRight = isRight;
    this.rippleStartMs = Date.now();
    this.rippleVisible = true;
    this.syncOverlayLoop();
  }

  private stopOverlayLoop(): void {
    if (this.overlayTimer !== -1) {
      clearInterval(this.overlayTimer);
      this.overlayTimer = -1;
    }
  }

  private syncOverlayLoop(): void {
    const anyVisible = this.rippleVisible || this.lpRingVisible || this.holdArmedVisible || this.directDragVisible;
    this.overlayActive = anyVisible;
    const needsTick = this.rippleVisible || this.lpRingVisible;
    if (needsTick && this.overlayTimer === -1) {
      this.overlayTimer = setInterval(() => {
        this.drawOverlays();
      }, OVERLAY_FRAME_MS);
    } else if (!needsTick) {
      this.stopOverlayLoop();
    }
    if (this.overlayCanvasReady) {
      this.drawOverlays();
    }
  }

  private drawOverlays(): void {
    if (!this.overlayCanvasReady || this.containerW <= 0 || this.containerH <= 0) {
      return;
    }
    const ctx = this.overlayCtx;
    ctx.clearRect(0, 0, this.containerW, this.containerH);
    const now = Date.now();

    // 1. Tap ripple (stroke-only expanding ring, 240ms)
    if (this.rippleVisible) {
      const elapsed = now - this.rippleStartMs;
      const p = elapsed / RIPPLE_DURATION_MS;
      if (p >= 1.0) {
        this.rippleVisible = false;
      } else {
        const clampedP = Math.max(0, p);
        const radius = 6 + 16 * clampedP;
        const alpha = (1 - clampedP) * 0.72;
        ctx.save();
        ctx.beginPath();
        ctx.arc(this.rippleX, this.rippleY, radius, 0, Math.PI * 2);
        ctx.strokeStyle = this.rippleIsRight
          ? `rgba(255, 214, 10, ${alpha.toFixed(3)})`
          : `rgba(255, 255, 255, ${alpha.toFixed(3)})`;
        ctx.lineWidth = 1.75;
        ctx.stroke();
        ctx.restore();
      }
    }

    // 2. Long-press radial charging ring (track + sweep arc)
    if (this.lpRingVisible) {
      const elapsed = Math.max(0, now - this.lpRingStartMs);
      const p = Math.min(1.0, elapsed / Math.max(1, this.lpRingDurationMs));
      const radius = this.touchMode === 'direct' ? 24 : 20;
      ctx.save();
      ctx.beginPath();
      ctx.arc(this.lpRingX, this.lpRingY, radius, 0, Math.PI * 2);
      ctx.strokeStyle = 'rgba(255, 214, 10, 0.22)';
      ctx.lineWidth = 2.5;
      ctx.stroke();

      if (p > 0.005) {
        const startAngle = -Math.PI * 0.5;
        const endAngle = startAngle + Math.PI * 2 * p;
        ctx.beginPath();
        ctx.arc(this.lpRingX, this.lpRingY, radius, startAngle, endAngle);
        ctx.strokeStyle = 'rgba(255, 214, 10, 0.90)';
        ctx.lineWidth = 2.75;
        ctx.lineCap = 'round';
        ctx.stroke();
      }
      ctx.restore();
    }

    // 3. Hold-armed ring (solid gold outline, no fill)
    if (this.holdArmedVisible) {
      const radius = this.touchMode === 'direct' ? 24 : 20;
      ctx.save();
      ctx.beginPath();
      ctx.arc(this.holdArmedX, this.holdArmedY, radius, 0, Math.PI * 2);
      ctx.strokeStyle = 'rgba(255, 214, 10, 0.95)';
      ctx.lineWidth = 2.5;
      ctx.stroke();
      ctx.restore();
    }

    // 4. Direct-touch drag indicator (blue 32x32, radius 14)
    if (this.directDragVisible) {
      ctx.save();
      ctx.beginPath();
      ctx.arc(this.directDragX, this.directDragY, 14, 0, Math.PI * 2);
      ctx.fillStyle = 'rgba(77, 163, 255, 0.24)';
      ctx.fill();
      ctx.strokeStyle = 'rgba(77, 163, 255, 0.92)';
      ctx.lineWidth = 2.0;
      ctx.stroke();
      ctx.restore();
    }

    const stillActive = this.rippleVisible || this.lpRingVisible || this.holdArmedVisible || this.directDragVisible;
    if (!stillActive) {
      this.stopOverlayLoop();
      this.overlayActive = false;
    } else if (!this.rippleVisible && !this.lpRingVisible) {
      this.stopOverlayLoop();
    }
  }

  private videoBaseWidth(): number {
    const vr = computeVideoRect(this.containerW, this.containerH, this.streamW(), this.streamH());
    return vr !== null ? vr.x : this.containerW;
  }

  private videoBaseHeight(): number {
    const vr = computeVideoRect(this.containerW, this.containerH, this.streamW(), this.streamH());
    return vr !== null ? vr.y : this.containerH;
  }

  private handleStylusTouch(event: TouchEvent): boolean {
    if (event.sourceTool !== SourceTool.Pen) {
      return false;
    }
    if (event.touches.length === 0) {
      return true;
    }
    const t = event.touches[0];
    const host = mapScreenToHost(
      t.x,
      t.y,
      this.containerW,
      this.containerH,
      this.streamW(),
      this.streamH(),
      this.zoom,
      this.panX,
      this.panY,
      this.effectiveImeLiftY(),
      true
    );
    if (host === null) {
      return true;
    }
    const rawPressure = event.pressure !== undefined && event.pressure > 0 ? event.pressure : 0.5;
    const scaledPressure = Math.round(Math.max(0, Math.min(1, rawPressure)) * 1024);
    const tiltX = Math.round(Math.max(-90, Math.min(90, event.tiltX !== undefined ? event.tiltX : 0)));
    const tiltY = Math.round(Math.max(-90, Math.min(90, event.tiltY !== undefined ? event.tiltY : 0)));
    // ArkUI SourceTool exposes Pen (no dedicated Eraser/Rubber member in SDK); flags=2 is reserved for eraser.
    const flags = 0;

    if (event.type === TouchType.Down) {
      this.penDown = true;
      autoImeController.invalidate();
      this.onUserInteract();
      remote.sendPen(1, host.x, host.y, scaledPressure, tiltX, tiltY, flags);
    } else if (event.type === TouchType.Move) {
      remote.sendPen(this.penDown ? 2 : 0, host.x, host.y, scaledPressure, tiltX, tiltY, flags);
    } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
      this.penDown = false;
      remote.sendPen(3, host.x, host.y, 0, tiltX, tiltY, flags);
      this.onReleaseModifiers();
    }
    return true;
  }

  private handleTouch(event: TouchEvent): void {
    if (this.engine === undefined) {
      return;
    }
    if (this.handleStylusTouch(event)) {
      return;
    }
    if (this.externalMouseActive) {
      this.externalMouseActive = false;
    }
    if (event.type === TouchType.Down) {
      this.onUserInteract();
    }
    // Sync live host cursor metaKind & position into engine right before touch dispatch (zero 60Hz re-render).
    this.syncEngineConfig();

    const nowMs = Date.now();
    const samples: TouchSample[] = [];
    const touches = event.touches;
    for (let i = 0; i < touches.length; i++) {
      const t = touches[i];
      const isPressed = t.type === TouchType.Down || t.type === TouchType.Move;
      samples.push({
        id: t.id,
        x: t.x,
        y: t.y,
        timestampMs: nowMs,
        pressed: isPressed,
      });
    }
    this.engine.handleTouchEvent(samples, nowMs);
  }

  private handleMouseEvent(event: MouseEvent): void {
    if (this.containerW <= 0 || this.containerH <= 0) {
      return;
    }
    if (!this.externalMouseActive) {
      this.externalMouseActive = true;
    }
    const host = mapScreenToHost(
      event.x,
      event.y,
      this.containerW,
      this.containerH,
      this.streamW(),
      this.streamH(),
      this.zoom,
      this.panX,
      this.panY,
      this.effectiveImeLiftY(),
      true
    );
    if (host !== null) {
      this.localCursorNormX = host.normX;
      this.localCursorNormY = host.normY;
      remote.sendMouseMove(host.x, host.y);
    }

    if (event.action === MouseAction.Press) {
      autoImeController.invalidate();
      this.onUserInteract();
      const btn = mapMouseButtonToProtocol(event.button);
      if (btn >= 0) {
        this.externalMouseButtonsMask |= (1 << btn);
        remote.sendMouseButton(btn, true);
      }
    } else if (event.action === MouseAction.Release) {
      const btn = mapMouseButtonToProtocol(event.button);
      if (btn >= 0) {
        this.externalMouseButtonsMask &= ~(1 << btn);
        remote.sendMouseButton(btn, false);
        if (this.externalMouseButtonsMask === 0) {
          this.onReleaseModifiers();
        }
      }
    } else if (event.action === MouseAction.Move) {
      if (this.externalMouseButtonsMask !== 0 && this.engine !== undefined) {
        this.engine.edgeAutoPanAt(event.x, event.y);
      }
    }
  }

  private handleHardwareKey(event: KeyEvent): boolean {
    if (this.imeActive) {
      return false;
    }
    if (event.keyCode === KeyCode.KEYCODE_VOLUME_UP || event.keyCode === KeyCode.KEYCODE_VOLUME_DOWN) {
      return false;
    }
    const scan = mapHarmonyKeyToScan(event.keyCode, this.isHostMac);
    if (scan === 0) {
      return false;
    }
    if (event.type === KeyType.Down) {
      autoImeController.invalidate();
      remote.sendKey(scan, true);
      return true;
    }
    if (event.type === KeyType.Up) {
      remote.sendKey(scan, false);
      return true;
    }
    return false;
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      // Outer wrapper smoothly animates IME viewport lift without adding lag to pinch/pan
      Stack({ alignContent: Alignment.Center }) {
        // Hardware-decoded desktop video surface with immediate zoom/pan transform
        Stack({ alignContent: Alignment.Center }) {
          XComponent({
            id: 'rc_surface',
            type: XComponentType.SURFACE,
            controller: this.xController,
          })
            .width(this.videoBaseWidth() > 0 ? this.videoBaseWidth() : '100%')
            .height(this.videoBaseHeight() > 0 ? this.videoBaseHeight() : '100%')
            .hitTestBehavior(HitTestMode.None)
        }
        .scale({ x: this.zoom, y: this.zoom })
        .translate({ x: this.panX, y: this.panY })
        .hitTestBehavior(HitTestMode.None)
      }
      .translate({ x: 0, y: this.effectiveImeLiftY() })
      .animation({ duration: 200, curve: Curve.EaseOut })
      .hitTestBehavior(HitTestMode.None)

      // Independent 60Hz screen-space cursor overlay (never re-renders video or toolbars)
      CursorOverlay({
        containerW: this.containerW,
        containerH: this.containerH,
        streamW: this.streamW(),
        streamH: this.streamH(),
        monitorW: this.currentMonitorW(),
        monitorH: this.currentMonitorH(),
        zoom: this.zoom,
        panX: this.panX,
        panY: this.panY,
        imeLiftY: this.effectiveImeLiftY(),
        localNormX: this.localCursorNormX,
        localNormY: this.localCursorNormY,
        forceVisible: this.touchMode === 'trackpad' && !this.relativeMouse && !this.externalMouseActive,
      })

      // Animated Canvas touch feedback overlay (ripple, radial long-press ring, armed ring, direct-drag dot)
      if (this.overlayActive) {
        Canvas(this.overlayCtx)
          .width('100%')
          .height('100%')
          .hitTestBehavior(HitTestMode.None)
          .onReady(() => {
            this.overlayCanvasReady = true;
            this.drawOverlays();
          })
      }
    }
    .width('100%')
    .height('100%')
    .backgroundColor('#FF000000')
    .clip(true)
    .focusable(true)
    .onAreaChange((_oldArea: Area, newArea: Area) => {
      const w = Number(newArea.width);
      const h = Number(newArea.height);
      if (w > 0 && h > 0 && (w !== this.containerW || h !== this.containerH)) {
        this.containerW = w;
        this.containerH = h;
        this.syncEngineConfig();
        this.recomputeImeLift();
      }
    })
    .onTouch((event: TouchEvent) => {
      this.handleTouch(event);
    })
    .onMouse((event: MouseEvent) => {
      this.handleMouseEvent(event);
    })
    .onKeyPreIme((event: KeyEvent): boolean => {
      return this.handleHardwareKey(event);
    })
    .onKeyEvent((event: KeyEvent) => {
      this.handleHardwareKey(event);
    })
  }
}
