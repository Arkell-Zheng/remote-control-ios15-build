import { TouchMode } from '../core/Models';

export const HOST_COORD_MAX: number = 65535;
export const MIN_ZOOM: number = 1.0;
export const MAX_ZOOM: number = 6.0;

export const GESTURE_LONG_PRESS_MS: number = 380;
export const DIRECT_LONG_PRESS_MS: number = 300;
export const GESTURE_LONG_PRESS_RING_DELAY_MS: number = 100;
export const DIRECT_HOLD_DRAG_SLOP_VP: number = 10;
export const DIRECT_DOUBLE_TAP_WINDOW_MS: number = 400;
export const DIRECT_DOUBLE_TAP_MAX_DIST_VP: number = 44;
export const TRACKPAD_DOUBLE_TAP_WINDOW_MS: number = 180;
export const TRACKPAD_DOUBLE_TAP_LIFT_MAX_MS: number = 260;
export const TRACKPAD_DRAG_MICRO_SLOP_VP: number = 6;
export const TWO_FINGER_TAP_MAX_MS: number = 270;
export const THREE_FINGER_TAP_MAX_MS: number = 280;
export const DEFAULT_TOUCH_SLOP_VP: number = 8;
export const TRACKPAD_AUTO_PAN_MARGIN_VP: number = 28;
export const EDGE_AUTO_PAN_MARGIN_VP: number = 48;
export const EDGE_AUTO_PAN_MAX_STEP_VP: number = 14;
export const MIN_CURSOR_BOX_VP: number = 16;

export interface Point2D {
  x: number;
  y: number;
}

export interface HostCoord {
  x: number;
  y: number;
  normX: number;
  normY: number;
}

export interface ViewportRect {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

export interface ViewportTransform {
  zoom: number;
  panX: number;
  panY: number;
}

export interface CursorOverlayRect {
  offX: number;
  offY: number;
  drawW: number;
  drawH: number;
}

export interface TouchSample {
  id: number;
  x: number;
  y: number;
  timestampMs: number;
  pressed: boolean;
}

export interface GestureEngineConfig {
  containerW: number;
  containerH: number;
  streamW: number;
  streamH: number;
  touchMode: TouchMode;
  cursorMetaKind: number;
  imeLiftY: number;
  doubleTapZoomEnabled: boolean;
  hostCursorVisible?: boolean;
  hostCursorNormX?: number;
  hostCursorNormY?: number;
  hasActiveModifier?: boolean;
}

export interface GestureEngineCallbacks {
  onMouseMove: (hostX: number, hostY: number, normX: number, normY: number) => void;
  onMouseButton: (button: number, down: boolean) => void;
  onWheel: (delta: number, horizontal: boolean) => void;
  onViewportChange: (zoom: number, panX: number, panY: number) => void;
  onToggleKeyboard: () => void;
  onReleaseModifiers: () => void;
  onHaptic: (heavy: boolean, isDirect: boolean) => void;
  onRipple: (x: number, y: number, isRight: boolean) => void;
  onLongPressRing: (visible: boolean, x: number, y: number, durationMs: number) => void;
  onHoldArmed: (visible: boolean, x: number, y: number) => void;
  onTapUpConfirmed: (normX: number, normY: number) => void;
  onDirectDragPos?: (visible: boolean, x: number, y: number) => void;
  onLatchImeGesture?: () => number | null;
  onInvalidateImeGesture?: () => void;
  onConfirmedTapUp?: (gesture: number | null, normX: number, normY: number) => boolean;
}

function clamp(v: number, lo: number, hi: number): number {
  if (v < lo) {
    return lo;
  }
  if (v > hi) {
    return hi;
  }
  return v;
}

function dist2D(ax: number, ay: number, bx: number, by: number): number {
  const dx = ax - bx;
  const dy = ay - by;
  return Math.sqrt(dx * dx + dy * dy);
}

/**
 * Quantized badge zoom matching Android `ViewportTransformState.badgeZoom`.
 */
export function computeBadgeZoom(scale: number): number {
  if (scale <= 1.02) {
    return 1.0;
  }
  return Math.max(1.03, Math.round(scale * 10) / 10);
}

/**
 * Zoomed threshold matching Android `ViewportTransformState.isZoomed` (> 1.05x).
 */
export function isViewportZoomed(zoom: number): boolean {
  return zoom > 1.05;
}

/**
 * Computes aspect-fit base video dimensions inside container `(cw, ch)`.
 */
export function computeVideoRect(cw: number, ch: number, sw: number, sh: number): Point2D | null {
  if (cw <= 0 || ch <= 0) {
    return null;
  }
  const safeSw = Math.max(1, sw);
  const safeSh = Math.max(1, sh);
  const streamAspect = clamp(safeSw / safeSh, 0.25, 4.0);
  const viewAspect = cw / ch;
  if (viewAspect > streamAspect) {
    return { x: ch * streamAspect, y: ch };
  }
  return { x: cw, y: cw / streamAspect };
}

/**
 * Clamps pan offset so zoomed video stays anchored within the viewport without over-panning.
 */
export function clampPanOffset(
  panX: number,
  panY: number,
  zoom: number,
  cw: number,
  ch: number,
  sw: number,
  sh: number
): Point2D {
  const vr = computeVideoRect(cw, ch, sw, sh);
  if (vr === null) {
    return { x: 0, y: 0 };
  }
  const maxX = Math.min((zoom - 1.0) * vr.x, Math.abs(vr.x * zoom - cw)) * 0.5;
  const maxY = Math.min((zoom - 1.0) * vr.y, Math.abs(vr.y * zoom - ch)) * 0.5;
  return {
    x: clamp(panX, -maxX, maxX),
    y: clamp(panY, -maxY, maxY),
  };
}

/**
 * Computes auto-focus viewport transform for a normalized remote window rect `(rx, ry, rw, rh)`.
 * 1:1 port of Android `computeWindowAutoFocus` (0.98x fit margin, maxZoom 6.0).
 */
export function computeWindowAutoFocus(
  rx: number,
  ry: number,
  rw: number,
  rh: number,
  cw: number,
  ch: number,
  sw: number,
  sh: number,
  maxZoom: number = MAX_ZOOM
): ViewportTransform | null {
  if (cw <= 0 || ch <= 0 || rw <= 0.02 || rh <= 0.02) {
    return null;
  }
  const vr = computeVideoRect(cw, ch, sw, sh);
  if (vr === null) {
    return null;
  }
  const fitZoomX = cw / (rw * vr.x);
  const fitZoomY = ch / (rh * vr.y);
  const targetZoom = clamp(Math.min(fitZoomX, fitZoomY) * 0.98, MIN_ZOOM, maxZoom);
  const scaledW = vr.x * targetZoom;
  const scaledH = vr.y * targetZoom;
  const cx = clamp(rx + rw * 0.5, 0.0, 1.0);
  const cy = clamp(ry + rh * 0.5, 0.0, 1.0);
  const rawPanX = (0.5 - cx) * scaledW;
  const rawPanY = (0.5 - cy) * scaledH;
  const clamped = clampPanOffset(rawPanX, rawPanY, targetZoom, cw, ch, sw, sh);
  return {
    zoom: targetZoom,
    panX: clamped.x,
    panY: clamped.y,
  };
}

/**
 * Converts normalized `0..1` coordinates to protocol integer host coordinates `0..65535`.
 */
export function normToHostCoord(normX: number, normY: number): HostCoord {
  const nx = clamp(normX, 0.0, 1.0);
  const ny = clamp(normY, 0.0, 1.0);
  return {
    x: Math.round(nx * HOST_COORD_MAX),
    y: Math.round(ny * HOST_COORD_MAX),
    normX: nx,
    normY: ny,
  };
}

/**
 * Maps screen-space vp coordinates to normalized stream coordinates `0..1`,
 * accounting for aspect-fit letterboxing, zoom scale, pan offset, and IME viewport lift.
 */
export function mapScreenToNorm(
  x: number,
  y: number,
  cw: number,
  ch: number,
  sw: number,
  sh: number,
  zoom: number,
  panX: number,
  panY: number,
  imeLiftY: number = 0,
  clampToStream: boolean = true
): Point2D | null {
  const vr = computeVideoRect(cw, ch, sw, sh);
  if (vr === null) {
    return null;
  }
  const scaledW = vr.x * zoom;
  const scaledH = vr.y * zoom;
  const left = cw * 0.5 + panX - scaledW * 0.5;
  const top = ch * 0.5 + panY + imeLiftY - scaledH * 0.5;
  if (!clampToStream && (x < left || x > left + scaledW || y < top || y > top + scaledH)) {
    return null;
  }
  return {
    x: clamp((x - left) / scaledW, 0.0, 1.0),
    y: clamp((y - top) / scaledH, 0.0, 1.0),
  };
}

/**
 * Maps screen-space vp coordinates directly to normalized host coordinates `0..65535`.
 */
export function mapScreenToHost(
  x: number,
  y: number,
  cw: number,
  ch: number,
  sw: number,
  sh: number,
  zoom: number,
  panX: number,
  panY: number,
  imeLiftY: number = 0,
  clampToStream: boolean = true
): HostCoord | null {
  const norm = mapScreenToNorm(x, y, cw, ch, sw, sh, zoom, panX, panY, imeLiftY, clampToStream);
  if (norm === null) {
    return null;
  }
  return normToHostCoord(norm.x, norm.y);
}

/**
 * Maps normalized stream coordinates `0..1` back to screen-space vp coordinates.
 */
export function mapNormToScreen(
  normX: number,
  normY: number,
  cw: number,
  ch: number,
  sw: number,
  sh: number,
  zoom: number,
  panX: number,
  panY: number,
  imeLiftY: number = 0
): Point2D | null {
  const vr = computeVideoRect(cw, ch, sw, sh);
  if (vr === null) {
    return null;
  }
  const scaledW = vr.x * zoom;
  const scaledH = vr.y * zoom;
  const left = cw * 0.5 + panX - scaledW * 0.5;
  const top = ch * 0.5 + panY + imeLiftY - scaledH * 0.5;
  return {
    x: left + clamp(normX, 0.0, 1.0) * scaledW,
    y: top + clamp(normY, 0.0, 1.0) * scaledH,
  };
}

/**
 * Returns visible center norm coordinate if the cursor is currently outside the visible viewport,
 * or `null` if it is already onscreen. 1:1 port of Android `offscreenCursorCenter`.
 */
export function offscreenCursorCenter(
  hostVisible: boolean,
  hostNormX: number,
  hostNormY: number,
  localX: number,
  localY: number,
  cw: number,
  ch: number,
  sw: number,
  sh: number,
  zoom: number,
  panX: number,
  panY: number,
  imeLiftY: number = 0
): Point2D | null {
  if (cw <= 0 || ch <= 0) {
    return null;
  }
  const pos = mapNormToScreen(
    hostVisible ? hostNormX : localX,
    hostVisible ? hostNormY : localY,
    cw,
    ch,
    sw,
    sh,
    zoom,
    panX,
    panY,
    imeLiftY
  );
  if (pos === null) {
    return null;
  }
  if (pos.x >= 0 && pos.x < cw && pos.y >= 0 && pos.y < ch) {
    return null;
  }
  return mapScreenToNorm(cw * 0.5, ch * 0.5, cw, ch, sw, sh, zoom, panX, panY, imeLiftY, true);
}

/**
 * Computes centroid-anchored pinch zoom step (`1.0x..6.0x`) and clamped pan offset.
 */
export function computePinchPanStep(
  zoom: number,
  panX: number,
  panY: number,
  prevCentroid: Point2D,
  centroid: Point2D,
  prevSpan: number,
  span: number,
  cw: number,
  ch: number,
  sw: number,
  sh: number,
  prevImeLiftY: number = 0,
  imeLiftY: number = prevImeLiftY
): ViewportTransform {
  const newZoom = Math.min(span, prevSpan) < 24
    ? zoom
    : clamp(zoom * (span / Math.max(1, prevSpan)), MIN_ZOOM, MAX_ZOOM);
  const k = newZoom / Math.max(0.01, zoom);
  const rawX = centroid.x - cw * 0.5 - k * (prevCentroid.x - cw * 0.5 - panX);
  const rawY = centroid.y - ch * 0.5 - imeLiftY - k * (prevCentroid.y - ch * 0.5 - panY - prevImeLiftY);
  const clamped = clampPanOffset(rawX, rawY, newZoom, cw, ch, sw, sh);
  return {
    zoom: newZoom,
    panX: clamped.x,
    panY: clamped.y,
  };
}

/**
 * Computes screen-space cursor overlay rectangle with hotspot alignment and minimum readable size.
 */
export function computeCursorOverlayRect(
  cursorX: number,
  cursorY: number,
  rawW: number,
  rawH: number,
  dispW: number,
  dispH: number,
  hotX: number,
  hotY: number,
  hostToScreen: number,
  minCursorSideVp: number = MIN_CURSOR_BOX_VP
): CursorOverlayRect {
  const safeRawW = Math.max(1, rawW);
  const safeRawH = Math.max(1, rawH);
  const safeDispW = Math.max(1, dispW > 0 ? dispW : safeRawW);
  const safeDispH = Math.max(1, dispH > 0 ? dispH : safeRawH);
  const dispScale = Math.max(hostToScreen, minCursorSideVp / Math.max(safeDispW, safeDispH));
  const drawW = Math.max(1, Math.round(safeDispW * dispScale));
  const drawH = Math.max(1, Math.round(safeDispH * dispScale));
  const offX = Math.round(cursorX - hotX * (drawW / safeRawW));
  const offY = Math.round(cursorY - hotY * (drawH / safeRawH));
  return { offX, offY, drawW, drawH };
}

/**
 * Computes viewport vp per host desktop pixel for cursor bitmap sizing.
 */
export function hostDesktopToScreenScale(
  cw: number,
  ch: number,
  sw: number,
  sh: number,
  monitorW: number,
  monitorH: number,
  zoom: number
): number {
  const vr = computeVideoRect(cw, ch, sw, sh);
  if (vr === null) {
    return 1.0;
  }
  const streamW = Math.max(1, sw);
  const streamH = Math.max(1, sh);
  const streamAspect = streamW / streamH;
  let desktopW = streamW;
  if (monitorW > 0 && monitorH > 0) {
    const monAspect = monitorW / monitorH;
    if (Math.abs(monAspect - streamAspect) <= streamAspect * 0.03) {
      desktopW = monitorW;
    }
  }
  return Math.max(0.01, (vr.x * zoom) / desktopW);
}

/**
 * Vertical displacement in video-container coordinates to keep focused IME target above keyboard & bar.
 * 1:1 port of Android `ImeViewportShift.kt`.
 */
export function computeImeViewportShift(
  focus: Point2D,
  containerHeight: number,
  bar: ViewportRect | null,
  bottomInset: number,
  margin: number = 24
): number {
  if (containerHeight <= 0) {
    return 0;
  }
  const upperLimit = Math.max(0, containerHeight - bottomInset - margin);
  let target = bottomInset > 0 ? Math.min(focus.y, upperLimit) : focus.y;
  if (
    bar !== null &&
    focus.x >= bar.left &&
    focus.x <= bar.right &&
    target >= bar.top - margin &&
    target <= bar.bottom + margin
  ) {
    const above = bar.top - margin;
    const below = bar.bottom + margin;
    if (below <= upperLimit && (above < margin || below - target <= target - above)) {
      target = below;
    } else if (above >= margin) {
      target = above;
    } else if (below <= upperLimit) {
      target = below;
    }
  }
  return target - focus.y;
}

/**
 * 1:1 port of Android `AutoIme.kt`.
 * Tracks interaction tokens, tap confirmation seqs, 1000ms reply timeout, and dismissedField guard.
 */
export interface AutoImeOwner {
  field: string;
  anchorX: number;
  anchorY: number;
  openedBar: boolean;
}

interface AutoImeTap {
  seq: number;
  sentMs: number;
  anchorX: number;
  anchorY: number;
}

export class AutoImeController {
  static readonly REPLY_TIMEOUT_MS: number = 1000;

  private _interaction: number = 1;
  private _owner: AutoImeOwner | null = null;
  private pending: AutoImeTap | null = null;
  private dismissedField: string = '';

  get interaction(): number {
    return this._interaction;
  }

  get owner(): AutoImeOwner | null {
    return this._owner;
  }

  invalidate(): void {
    this._interaction++;
    this.pending = null;
  }

  confirm(
    gesture: number | null,
    anchorX: number,
    anchorY: number,
    nowMs: number,
    sendUp: () => number | null
  ): boolean {
    if (gesture === null || gesture !== this._interaction) {
      return false;
    }
    const seq = sendUp();
    if (seq === null) {
      return false;
    }
    this.pending = {
      seq: seq,
      sentMs: nowMs,
      anchorX: anchorX,
      anchorY: anchorY,
    };
    return true;
  }

  receive(seq: number, field: string, nowMs: number, barOpen: boolean): boolean {
    const tap = this.pending;
    if (tap === null || tap.seq !== seq) {
      return false;
    }
    this.pending = null;
    const elapsed = nowMs - tap.sentMs;
    if (elapsed < 0 || elapsed > AutoImeController.REPLY_TIMEOUT_MS) {
      return false;
    }
    const isZeroField = field.length === 0 || field === '0';
    if (isZeroField) {
      this.dismissedField = '';
      this._owner = null;
      return false;
    }
    if (field !== this.dismissedField) {
      this.dismissedField = '';
      const prevOpenedBar = this._owner !== null ? this._owner.openedBar : !barOpen;
      this._owner = {
        field: field,
        anchorX: tap.anchorX,
        anchorY: tap.anchorY,
        openedBar: prevOpenedBar,
      };
      return true;
    }
    return false;
  }

  /** User hid the IME or started using the keyboard bar. It is no longer ours. */
  manual(): void {
    this.invalidate();
    if (this._owner !== null) {
      this.dismissedField = this._owner.field;
    }
    this._owner = null;
  }

  reset(clearDismissed: boolean = true): void {
    this.invalidate();
    if (clearDismissed) {
      this.dismissedField = '';
    }
    this._owner = null;
  }
}

export const autoImeController: AutoImeController = new AutoImeController();

/**
 * Fractional wheel debt accumulator shared between active 2-finger scroll and fling inertia.
 */
export class WheelCarry {
  private units: number = 0;

  add(delta: number): number {
    this.units += delta;
    if (Math.abs(this.units) < 12) {
      return 0;
    }
    const step = this.units > 0 ? Math.floor(this.units) : Math.ceil(this.units);
    this.units -= step;
    return step;
  }

  reset(): void {
    this.units = 0;
  }
}

/**
 * 60ms sliding hardware-time velocity window for smooth scroll & pan fling launch.
 */
class MotionWindow {
  private readonly capacity: number = 64;
  private readonly times: number[] = [];
  private readonly xs: number[] = [];
  private readonly ys: number[] = [];
  private first: number = 0;
  private last: number = 0;

  constructor() {
    for (let i = 0; i < this.capacity; i++) {
      this.times.push(0);
      this.xs.push(0);
      this.ys.push(0);
    }
  }

  private next(index: number): number {
    return (index + 1) % this.capacity;
  }

  private put(x: number, y: number, ms: number): void {
    this.xs[this.last] = x;
    this.ys[this.last] = y;
    this.times[this.last] = ms;
  }

  reset(x: number, y: number, ms: number): void {
    this.first = 0;
    this.last = 0;
    this.put(x, y, ms);
  }

  sample(x: number, y: number, ms: number): Point2D {
    if (this.times[this.last] !== ms) {
      this.last = this.next(this.last);
      if (this.last === this.first) {
        this.first = this.next(this.first);
      }
    }
    this.put(x, y, ms);
    const cutoff = ms - 60;
    while (this.first !== this.last && this.times[this.next(this.first)] <= cutoff) {
      this.first = this.next(this.first);
    }
    if (this.first === this.last) {
      return { x: 0, y: 0 };
    }
    const fx = this.xs[this.first];
    const fy = this.ys[this.first];
    const ft = this.times[this.first];
    if (ft >= cutoff) {
      const dt = Math.max(1, ms - ft);
      return {
        x: ((x - fx) * 1000) / dt,
        y: ((y - fy) * 1000) / dt,
      };
    }
    const second = this.next(this.first);
    if (second === this.last) {
      return {
        x: ((x - fx) * 1000) / 60,
        y: ((y - fy) * 1000) / 60,
      };
    }
    const span = Math.max(1, this.times[second] - ft);
    const t = (cutoff - ft) / span;
    const startX = fx + (this.xs[second] - fx) * t;
    const startY = fy + (this.ys[second] - fy) * t;
    return {
      x: ((x - startX) * 1000) / 60,
      y: ((y - startY) * 1000) / 60,
    };
  }
}

enum MultiPhase {
  Pending = 0,
  Scroll = 1,
  Pinch = 2,
  Three = 3,
  Pan = 4,
  Ended = 5,
}

enum PadMode {
  Done = 0,
  Pending = 1,
  Move = 2,
  TapDragArmed = 3,
  Dragging = 4,
  LongPressed = 5,
  Multi = 6,
}

enum DirectMode {
  Done = 0,
  Pending = 1,
  Pan = 2,
  Hold = 3,
  Drag = 4,
  Multi = 5,
}

interface PendingTapState {
  token: number;
  upMs: number;
  upX: number;
  upY: number;
  cursorNormX: number;
  cursorNormY: number;
  imeGesture: number | null;
}

interface PointSnapshot {
  id: number;
  x: number;
  y: number;
  timestampMs: number;
}

/**
 * Pure TypeScript Vento Trackpad & Unified Direct Touch gesture engine.
 * Zero ArkUI component dependencies — communicates solely via `GestureEngineCallbacks`.
 */
export class TouchGestureEngine {
  private readonly callbacks: GestureEngineCallbacks;
  private config: GestureEngineConfig;

  private zoom: number = 1.0;
  private panX: number = 0.0;
  private panY: number = 0.0;
  private cursorNormX: number = 0.5;
  private cursorNormY: number = 0.5;
  private lastLocalMoveMs: number = -1;
  private cursorChecked: boolean = false;

  private padMode: PadMode = PadMode.Done;
  private directMode: DirectMode = DirectMode.Done;
  private leftButtonDown: boolean = false;
  private activeGestureIsDirect: boolean = false;

  private firstId: number = -1;
  private startX: number = 0;
  private startY: number = 0;
  private downMs: number = 0;
  private prevX: number = 0;
  private prevY: number = 0;
  private prevMoveMs: number = 0;
  private firstTravel: number = 0;
  private suppressTap: boolean = false;
  private onVideo: boolean = true;

  // Trackpad delayed tap-drag state & latched AutoIme gesture token
  private nextTapToken: number = 0;
  private pendingTap: PendingTapState | null = null;
  private pendingTapTimer: number = -1;
  private latchedImeGesture: number | null = null;

  // Direct double-tap anchor state
  private tapTargetX: number = 0;
  private tapTargetY: number = 0;
  private lastTapAnchorX: number = 0;
  private lastTapAnchorY: number = 0;
  private hasLastTapAnchor: boolean = false;
  private lastTapUpMs: number = 0;
  private isMultiTapCandidate: boolean = false;
  private lastDragX: number = 0;
  private lastDragY: number = 0;

  // Single-finger pan fling tracking (Direct mode)
  private readonly panMotion: MotionWindow = new MotionWindow();
  private panVelocityX: number = 0;
  private panVelocityY: number = 0;
  private lastPanMs: number = 0;

  // Multi-finger arbitrator state
  private multiActive: boolean = false;
  private multiPhase: MultiPhase = MultiPhase.Pending;
  private multiTapEligible: boolean = false;
  private multiRemoteAllowed: boolean = true;
  private multiDownMs: number = 0;
  private multiSlop: number = DEFAULT_TOUCH_SLOP_VP;
  private multiPinchCandidate: boolean = false;
  private multiPreviousCount: number = 0;
  private multiHadPinch: boolean = false;
  private multiA0: PointSnapshot | null = null;
  private multiB0: PointSnapshot | null = null;
  private multiStartCenterX: number = 0;
  private multiStartCenterY: number = 0;
  private multiSpan0: number = 0;
  private multiPrevCenterX: number = 0;
  private multiPrevCenterY: number = 0;
  private multiPrevSpan: number = 0;
  private multiScrollStartMs: number = 0;
  private multiScrollHorizontal: boolean = false;
  private multiScrollCrossTravel: number = 0;
  private multiScrollVelocity: number = 0;
  private multiScrollLastMoveMs: number = -1;
  private multiScrollEmitted: number = 0;
  private readonly multiWheelCarry: WheelCarry = new WheelCarry();
  private readonly multiMotion: MotionWindow = new MotionWindow();
  private multiSurvivor: PointSnapshot | null = null;
  private multiOrigins: Map<number, PointSnapshot> = new Map<number, PointSnapshot>();

  // Timers
  private longPressTimer: number = -1;
  private longPressRingDelayTimer: number = -1;
  private flingTimer: number = -1;
  private edgePanTimer: number = -1;
  private prevImeLiftY: number = 0;

  constructor(config: GestureEngineConfig, callbacks: GestureEngineCallbacks) {
    this.config = config;
    this.callbacks = callbacks;
    this.prevImeLiftY = config.imeLiftY;
  }

  updateConfig(next: GestureEngineConfig): void {
    this.prevImeLiftY = this.config.imeLiftY;
    this.config = next;
    const clamped = clampPanOffset(
      this.panX,
      this.panY,
      this.zoom,
      this.config.containerW,
      this.config.containerH,
      this.config.streamW,
      this.config.streamH
    );
    if (clamped.x !== this.panX || clamped.y !== this.panY) {
      this.panX = clamped.x;
      this.panY = clamped.y;
      this.callbacks.onViewportChange(this.zoom, this.panX, this.panY);
    }
  }

  syncCursorNorm(normX: number, normY: number): void {
    this.cursorNormX = clamp(normX, 0.0, 1.0);
    this.cursorNormY = clamp(normY, 0.0, 1.0);
  }

  getCursorNorm(): Point2D {
    return { x: this.cursorNormX, y: this.cursorNormY };
  }

  getViewport(): ViewportTransform {
    return { zoom: this.zoom, panX: this.panX, panY: this.panY };
  }

  resetViewport(): void {
    this.cancelFling();
    this.zoom = 1.0;
    this.panX = 0.0;
    this.panY = 0.0;
    this.callbacks.onViewportChange(this.zoom, this.panX, this.panY);
  }

  setViewport(zoom: number, panX: number, panY: number): void {
    const nextZoom = clamp(zoom, MIN_ZOOM, MAX_ZOOM);
    const clamped = clampPanOffset(
      panX,
      panY,
      nextZoom,
      this.config.containerW,
      this.config.containerH,
      this.config.streamW,
      this.config.streamH
    );
    this.zoom = nextZoom;
    this.panX = clamped.x;
    this.panY = clamped.y;
    this.callbacks.onViewportChange(this.zoom, this.panX, this.panY);
  }

  /**
   * Edge auto-pan helper callable from external mouse drag as well as direct-touch drag.
   */
  edgeAutoPanAt(x: number, y: number): boolean {
    const target = this.computeEdgeAutoPanStep(x, y);
    if (target === null) {
      return false;
    }
    this.panX = target.x;
    this.panY = target.y;
    this.callbacks.onViewportChange(this.zoom, this.panX, this.panY);
    return true;
  }

  /**
   * Pulls an offscreen trackpad cursor back to the visible center before the first move/click/wheel.
   */
  recoverTrackpadCursor(beforeWheel: boolean): void {
    if (this.config.touchMode !== 'trackpad' || this.leftButtonDown) {
      return;
    }
    const center = offscreenCursorCenter(
      this.config.hostCursorVisible ?? false,
      this.config.hostCursorNormX ?? this.cursorNormX,
      this.config.hostCursorNormY ?? this.cursorNormY,
      this.cursorNormX,
      this.cursorNormY,
      this.config.containerW,
      this.config.containerH,
      this.config.streamW,
      this.config.streamH,
      this.zoom,
      this.panX,
      this.panY,
      this.config.imeLiftY
    );
    if (center === null) {
      return;
    }
    this.cursorNormX = center.x;
    this.cursorNormY = center.y;
    if (beforeWheel) {
      const host = normToHostCoord(center.x, center.y);
      this.lastLocalMoveMs = Date.now();
      this.callbacks.onMouseMove(host.x, host.y, host.normX, host.normY);
    }
  }

  private ensureCursorVisible(beforeWheel: boolean = false): void {
    if (!this.cursorChecked) {
      this.cursorChecked = true;
      this.recoverTrackpadCursor(beforeWheel);
    }
  }

  /**
   * Pans the zoomed canvas when the trackpad cursor approaches within 28dp of the screen edge.
   */
  private liveAutoPanForCursor(nx: number, ny: number): void {
    if (this.zoom <= 1.02) {
      return;
    }
    const pos = mapNormToScreen(
      nx,
      ny,
      this.config.containerW,
      this.config.containerH,
      this.config.streamW,
      this.config.streamH,
      this.zoom,
      this.panX,
      this.panY,
      this.config.imeLiftY
    );
    if (pos === null) {
      return;
    }
    const cw = this.config.containerW;
    const ch = this.config.containerH;
    let nextPanX = this.panX;
    let nextPanY = this.panY;
    if (pos.x < TRACKPAD_AUTO_PAN_MARGIN_VP) {
      nextPanX += TRACKPAD_AUTO_PAN_MARGIN_VP - pos.x;
    } else if (pos.x > cw - TRACKPAD_AUTO_PAN_MARGIN_VP) {
      nextPanX -= pos.x - (cw - TRACKPAD_AUTO_PAN_MARGIN_VP);
    }
    if (pos.y < TRACKPAD_AUTO_PAN_MARGIN_VP) {
      nextPanY += TRACKPAD_AUTO_PAN_MARGIN_VP - pos.y;
    } else if (pos.y > ch - TRACKPAD_AUTO_PAN_MARGIN_VP) {
      nextPanY -= pos.y - (ch - TRACKPAD_AUTO_PAN_MARGIN_VP);
    }
    if (nextPanX !== this.panX || nextPanY !== this.panY) {
      const clamped = clampPanOffset(
        nextPanX,
        nextPanY,
        this.zoom,
        cw,
        ch,
        this.config.streamW,
        this.config.streamH
      );
      if (clamped.x !== this.panX || clamped.y !== this.panY) {
        this.panX = clamped.x;
        this.panY = clamped.y;
        this.callbacks.onViewportChange(this.zoom, this.panX, this.panY);
      }
    }
  }

  /**
   * Vento 3-stage nonlinear cursor acceleration curve:
   * - Stage 1 (slow precision): `0.45x -> 0.80x`
   * - Stage 2 (comfortable mid): `0.80x -> 1.45x`
   * - Stage 3 (fast flick): `1.45x -> 2.45x`
   * Plus gentle Hover Assist magnetic damping (`0.78x`) over links/resize handles/text fields.
   */
  applyVentoTrackpadDelta(dx: number, dy: number, dtMs: number): void {
    this.ensureCursorVisible(false);
    const sw = Math.max(1, this.config.streamW);
    const sh = Math.max(1, this.config.streamH);
    const cw = Math.max(1, this.config.containerW);
    const ch = Math.max(1, this.config.containerH);
    const vr = computeVideoRect(cw, ch, sw, sh);
    const vidW = vr !== null ? vr.x : cw;
    const vidH = vr !== null ? vr.y : ch;
    const effW = Math.max(1, vidW * this.zoom);
    const effH = Math.max(1, vidH * this.zoom);

    const distVp = Math.sqrt(dx * dx + dy * dy);
    const safeDt = Math.max(1, dtMs);
    const speedVpPerMs = distVp / safeDt;

    let curveGain: number;
    if (speedVpPerMs < 0.16) {
      curveGain = 0.45 + (speedVpPerMs / 0.16) * 0.35;
    } else if (speedVpPerMs < 0.55) {
      curveGain = 0.80 + ((speedVpPerMs - 0.16) / 0.39) * 0.65;
    } else {
      curveGain = Math.min(2.45, 1.45 + (speedVpPerMs - 0.55) * 1.15);
    }

    // Hover Assist: gentle magnetic damping over interactive links, resize handles & text fields
    if ((this.config.cursorMetaKind === 1 || this.config.cursorMetaKind === 2) && speedVpPerMs < 0.28) {
      curveGain *= 0.78;
    }

    // Isotropic physical scaling: identical thumb travel moves identical host pixels on X & Y
    const hostPxPerVp = Math.min(sw / effW, sh / effH);
    const step = 1.15 * curveGain * hostPxPerVp;
    this.cursorNormX = clamp(this.cursorNormX + (dx * step) / sw, 0.0, 1.0);
    this.cursorNormY = clamp(this.cursorNormY + (dy * step) / sh, 0.0, 1.0);

    this.liveAutoPanForCursor(this.cursorNormX, this.cursorNormY);
    const host = normToHostCoord(this.cursorNormX, this.cursorNormY);
    this.lastLocalMoveMs = Date.now();
    this.callbacks.onMouseMove(host.x, host.y, host.normX, host.normY);
  }

  /**
   * Main ArkUI `onTouch` entrypoint. Receives current active & changed touch samples in container vp.
   */
  handleTouchEvent(samples: TouchSample[], nowMs: number): void {
    const pressed: TouchSample[] = [];
    for (let i = 0; i < samples.length; i++) {
      if (samples[i].pressed) {
        pressed.push(samples[i]);
      } else if (this.multiActive) {
        this.observeMultiOrigin(samples[i].id, samples[i].x, samples[i].y);
      }
    }

    const isGestureIdle = this.padMode === PadMode.Done && this.directMode === DirectMode.Done;
    if (isGestureIdle) {
      if (pressed.length === 0) {
        return;
      }
      this.activeGestureIsDirect = this.config.touchMode === 'direct';
      if (this.activeGestureIsDirect) {
        this.startDirectGesture(pressed[0], nowMs);
        if (pressed.length > 1) {
          this.updateDirectGesture(pressed, nowMs);
        }
      } else {
        this.startTrackpadGesture(pressed[0], nowMs);
        if (pressed.length > 1) {
          this.updateTrackpadGesture(pressed, nowMs);
        }
      }
      return;
    }

    if (this.activeGestureIsDirect) {
      this.updateDirectGesture(pressed, nowMs);
    } else {
      this.updateTrackpadGesture(pressed, nowMs);
    }
  }

  cancelActiveGesture(): void {
    this.clearLongPressTimer();
    this.stopEdgeAutoPan();
    this.cancelFling();
    this.callbacks.onLongPressRing(false, 0, 0, 0);
    this.callbacks.onHoldArmed(false, 0, 0);
    if (this.callbacks.onDirectDragPos !== undefined) {
      this.callbacks.onDirectDragPos(false, 0, 0);
    }
    if (this.leftButtonDown) {
      this.callbacks.onMouseButton(0, false);
      this.leftButtonDown = false;
      this.callbacks.onReleaseModifiers();
    }
    this.latchedImeGesture = null;
    this.multiActive = false;
    this.padMode = PadMode.Done;
    this.directMode = DirectMode.Done;
  }

  cancelPendingTap(): void {
    if (this.pendingTapTimer !== -1) {
      clearTimeout(this.pendingTapTimer);
      this.pendingTapTimer = -1;
    }
    this.pendingTap = null;
  }

  flushPendingTapNow(): void {
    this.flushPendingTap();
  }

  dispose(): void {
    this.cancelPendingTap();
    this.cancelActiveGesture();
  }

  // ---- Trackpad Mode ----

  private startTrackpadGesture(first: TouchSample, nowMs: number): void {
    this.startX = first.x;
    this.startY = first.y;
    this.prevX = first.x;
    this.prevY = first.y;
    this.downMs = nowMs;
    this.prevMoveMs = nowMs;
    this.firstId = first.id;
    this.firstTravel = 0;
    this.leftButtonDown = false;
    this.multiActive = false;
    this.cursorChecked = false;
    this.onVideo = true;

    // Sync to hostCursor when remote PC may have moved the mouse (>= 300ms since last local move)
    if (
      (this.lastLocalMoveMs < 0 || nowMs - this.lastLocalMoveMs >= 300) &&
      (this.config.hostCursorVisible ?? false) &&
      this.config.hostCursorNormX !== undefined &&
      this.config.hostCursorNormY !== undefined
    ) {
      this.cursorNormX = clamp(this.config.hostCursorNormX, 0.0, 1.0);
      this.cursorNormY = clamp(this.config.hostCursorNormY, 0.0, 1.0);
    }

    this.suppressTap = this.cancelFling();
    if (this.suppressTap) {
      this.cancelPendingTap();
    }

    const tap = this.pendingTap;
    if (tap !== null) {
      const withinTime = nowMs - tap.upMs <= TRACKPAD_DOUBLE_TAP_WINDOW_MS;
      const withinDist = dist2D(first.x, first.y, tap.upX, tap.upY) <= DIRECT_DOUBLE_TAP_MAX_DIST_VP;
      if (withinTime && withinDist) {
        // Delayed tap-drag: engage LeftDown cleanly without firing a premature double-click.
        this.cancelPendingTap();
        this.latchedImeGesture = null;
        if (this.callbacks.onInvalidateImeGesture !== undefined) {
          this.callbacks.onInvalidateImeGesture();
        }
        this.ensureCursorVisible(false);
        const host = normToHostCoord(this.cursorNormX, this.cursorNormY);
        this.lastLocalMoveMs = nowMs;
        this.callbacks.onMouseMove(host.x, host.y, host.normX, host.normY);
        this.callbacks.onMouseButton(0, true);
        this.leftButtonDown = true;
        this.callbacks.onHaptic(false, false);
        this.padMode = PadMode.TapDragArmed;
        return;
      }
      this.flushPendingTap();
    }

    if (this.callbacks.onInvalidateImeGesture !== undefined) {
      this.callbacks.onInvalidateImeGesture();
    }
    this.latchedImeGesture = !this.suppressTap && this.callbacks.onLatchImeGesture !== undefined
      ? this.callbacks.onLatchImeGesture()
      : null;

    this.padMode = PadMode.Pending;
    this.armLongPressTimer(GESTURE_LONG_PRESS_MS, false);
  }

  private updateTrackpadGesture(pressed: TouchSample[], nowMs: number): void {
    if (pressed.length === 0) {
      this.finishTrackpadGesture(nowMs);
      return;
    }

    if (pressed.length > 1 || this.multiActive) {
      if (this.latchedImeGesture !== null) {
        this.latchedImeGesture = null;
        if (this.callbacks.onInvalidateImeGesture !== undefined) {
          this.callbacks.onInvalidateImeGesture();
        }
      }
      this.clearLongPressTimer();
      this.callbacks.onLongPressRing(false, 0, 0, 0);
      if (this.padMode === PadMode.LongPressed) {
        this.callbacks.onHoldArmed(false, 0, 0);
      }
      if (this.leftButtonDown) {
        this.callbacks.onMouseButton(0, false);
        this.leftButtonDown = false;
        this.callbacks.onReleaseModifiers();
      }
      this.handleMultiTouch(pressed, nowMs, false);
      this.padMode = PadMode.Multi;
      return;
    }

    const p = pressed[0];
    const travel = dist2D(p.x, p.y, this.startX, this.startY);
    if (travel > this.firstTravel) {
      this.firstTravel = travel;
    }

    if (this.padMode === PadMode.Pending) {
      if (travel > DEFAULT_TOUCH_SLOP_VP) {
        this.latchedImeGesture = null;
        if (this.callbacks.onInvalidateImeGesture !== undefined) {
          this.callbacks.onInvalidateImeGesture();
        }
        this.clearLongPressTimer();
        this.callbacks.onLongPressRing(false, 0, 0, 0);
        this.padMode = PadMode.Move;
        const dt = clamp(nowMs - this.prevMoveMs, 4, 32);
        this.prevX = p.x;
        this.prevY = p.y;
        this.prevMoveMs = nowMs;
        this.applyVentoTrackpadDelta(p.x - this.startX, p.y - this.startY, dt);
      }
    } else if (this.padMode === PadMode.Move) {
      const dx = p.x - this.prevX;
      const dy = p.y - this.prevY;
      const dt = Math.max(1, nowMs - this.prevMoveMs);
      this.prevX = p.x;
      this.prevY = p.y;
      this.prevMoveMs = nowMs;
      if (dx !== 0 || dy !== 0) {
        this.applyVentoTrackpadDelta(dx, dy, dt);
      }
    } else if (this.padMode === PadMode.TapDragArmed) {
      if (travel > TRACKPAD_DRAG_MICRO_SLOP_VP) {
        this.padMode = PadMode.Dragging;
        const dt = clamp(nowMs - this.prevMoveMs, 4, 32);
        this.prevX = p.x;
        this.prevY = p.y;
        this.prevMoveMs = nowMs;
        this.applyVentoTrackpadDelta(p.x - this.startX, p.y - this.startY, dt);
      }
    } else if (this.padMode === PadMode.Dragging) {
      const dx = p.x - this.prevX;
      const dy = p.y - this.prevY;
      const dt = Math.max(1, nowMs - this.prevMoveMs);
      this.prevX = p.x;
      this.prevY = p.y;
      this.prevMoveMs = nowMs;
      if (dx !== 0 || dy !== 0) {
        this.applyVentoTrackpadDelta(dx, dy, dt);
      }
    } else if (this.padMode === PadMode.LongPressed) {
      if (travel > DEFAULT_TOUCH_SLOP_VP) {
        this.callbacks.onHoldArmed(false, 0, 0);
        this.padMode = PadMode.Move;
        const dt = clamp(nowMs - this.prevMoveMs, 4, 32);
        this.prevX = p.x;
        this.prevY = p.y;
        this.prevMoveMs = nowMs;
        this.applyVentoTrackpadDelta(p.x - this.startX, p.y - this.startY, dt);
      }
    }
  }

  private finishTrackpadGesture(upMs: number): void {
    this.clearLongPressTimer();
    this.callbacks.onLongPressRing(false, 0, 0, 0);
    if (this.multiActive) {
      this.finishMultiTouch(upMs, false);
    }

    if (this.padMode === PadMode.Pending) {
      const latchedGesture = this.latchedImeGesture;
      this.latchedImeGesture = null;
      if (!this.suppressTap && this.firstTravel <= DEFAULT_TOUCH_SLOP_VP) {
        this.ensureCursorVisible(false);
        const token = ++this.nextTapToken;
        this.pendingTap = {
          token,
          upMs,
          upX: this.startX,
          upY: this.startY,
          cursorNormX: this.cursorNormX,
          cursorNormY: this.cursorNormY,
          imeGesture: latchedGesture,
        };
        if (this.pendingTapTimer !== -1) {
          clearTimeout(this.pendingTapTimer);
        }
        this.pendingTapTimer = setTimeout(() => {
          this.pendingTapTimer = -1;
          if (this.pendingTap !== null && this.pendingTap.token === token) {
            this.flushPendingTap();
          }
        }, TRACKPAD_DOUBLE_TAP_WINDOW_MS);
      }
    } else if (this.padMode === PadMode.Move) {
      const host = normToHostCoord(this.cursorNormX, this.cursorNormY);
      this.lastLocalMoveMs = upMs;
      this.callbacks.onMouseMove(host.x, host.y, host.normX, host.normY);
    } else if (this.padMode === PadMode.TapDragArmed) {
      if (this.leftButtonDown) {
        this.callbacks.onMouseButton(0, false);
        this.leftButtonDown = false;
      }
      if (upMs - this.downMs <= TRACKPAD_DOUBLE_TAP_LIFT_MAX_MS && this.firstTravel <= TRACKPAD_DRAG_MICRO_SLOP_VP) {
        const host = normToHostCoord(this.cursorNormX, this.cursorNormY);
        this.emitCursorRipple(false);
        this.lastLocalMoveMs = upMs;
        this.callbacks.onMouseMove(host.x, host.y, host.normX, host.normY);
        this.callbacks.onMouseButton(0, true);
        this.callbacks.onMouseButton(0, false);
      }
      this.callbacks.onReleaseModifiers();
    } else if (this.padMode === PadMode.Dragging) {
      if (this.leftButtonDown) {
        const host = normToHostCoord(this.cursorNormX, this.cursorNormY);
        this.lastLocalMoveMs = upMs;
        this.callbacks.onMouseMove(host.x, host.y, host.normX, host.normY);
        this.callbacks.onMouseButton(0, false);
        this.leftButtonDown = false;
        this.callbacks.onReleaseModifiers();
      }
    } else if (this.padMode === PadMode.LongPressed) {
      this.callbacks.onHoldArmed(false, 0, 0);
      this.ensureCursorVisible(false);
      const host = normToHostCoord(this.cursorNormX, this.cursorNormY);
      this.emitCursorRipple(true);
      this.lastLocalMoveMs = upMs;
      this.callbacks.onMouseMove(host.x, host.y, host.normX, host.normY);
      this.callbacks.onMouseButton(1, true);
      this.callbacks.onMouseButton(1, false);
      this.callbacks.onReleaseModifiers();
    }

    this.padMode = PadMode.Done;
  }

  private flushPendingTap(): void {
    const tap = this.pendingTap;
    if (tap === null) {
      return;
    }
    this.cancelPendingTap();
    this.callbacks.onHaptic(false, false);
    this.emitCursorRipple(false);
    const host = normToHostCoord(tap.cursorNormX, tap.cursorNormY);
    this.lastLocalMoveMs = Date.now();
    this.callbacks.onMouseMove(host.x, host.y, host.normX, host.normY);
    this.callbacks.onMouseButton(0, true);
    const handledUp = this.callbacks.onConfirmedTapUp !== undefined
      ? this.callbacks.onConfirmedTapUp(tap.imeGesture, host.normX, host.normY)
      : false;
    if (!handledUp) {
      this.callbacks.onMouseButton(0, false);
    }
    this.callbacks.onTapUpConfirmed(host.normX, host.normY);
    this.callbacks.onReleaseModifiers();
  }

  private emitCursorRipple(isRight: boolean): void {
    const screen = mapNormToScreen(
      this.cursorNormX,
      this.cursorNormY,
      this.config.containerW,
      this.config.containerH,
      this.config.streamW,
      this.config.streamH,
      this.zoom,
      this.panX,
      this.panY,
      this.config.imeLiftY
    );
    if (screen !== null) {
      this.callbacks.onRipple(screen.x, screen.y, isRight);
    }
  }

  // ---- Direct Touch Mode ----

  private startDirectGesture(first: TouchSample, nowMs: number): void {
    const hit = mapScreenToNorm(
      first.x,
      first.y,
      this.config.containerW,
      this.config.containerH,
      this.config.streamW,
      this.config.streamH,
      this.zoom,
      this.panX,
      this.panY,
      this.config.imeLiftY,
      false
    );
    this.onVideo = hit !== null;
    if (this.onVideo) {
      this.flushPendingTap();
    } else {
      this.cancelPendingTap();
    }

    this.startX = first.x;
    this.startY = first.y;
    this.prevX = first.x;
    this.prevY = first.y;
    this.lastDragX = first.x;
    this.lastDragY = first.y;
    this.downMs = nowMs;
    this.firstId = first.id;
    this.firstTravel = 0;
    this.leftButtonDown = false;
    this.multiActive = false;
    this.panMotion.reset(first.x, first.y, nowMs);
    this.panVelocityX = 0;
    this.panVelocityY = 0;

    this.suppressTap = this.cancelFling() || !this.onVideo;
    if (this.suppressTap) {
      this.hasLastTapAnchor = false;
    }

    if (
      this.hasLastTapAnchor &&
      nowMs >= this.lastTapUpMs &&
      nowMs - this.lastTapUpMs <= DIRECT_DOUBLE_TAP_WINDOW_MS &&
      dist2D(first.x, first.y, this.lastTapAnchorX, this.lastTapAnchorY) <= DIRECT_DOUBLE_TAP_MAX_DIST_VP
    ) {
      this.tapTargetX = this.lastTapAnchorX;
      this.tapTargetY = this.lastTapAnchorY;
      this.isMultiTapCandidate = true;
    } else {
      this.tapTargetX = first.x;
      this.tapTargetY = first.y;
      this.isMultiTapCandidate = false;
      this.hasLastTapAnchor = false;
    }

    if (this.callbacks.onInvalidateImeGesture !== undefined) {
      this.callbacks.onInvalidateImeGesture();
    }
    this.latchedImeGesture = this.onVideo && !this.suppressTap && this.callbacks.onLatchImeGesture !== undefined
      ? this.callbacks.onLatchImeGesture()
      : null;

    this.directMode = DirectMode.Pending;
    if (this.onVideo) {
      this.armLongPressTimer(DIRECT_LONG_PRESS_MS, true);
    }
  }

  private updateDirectGesture(pressed: TouchSample[], nowMs: number): void {
    if (pressed.length === 0) {
      this.finishDirectGesture(nowMs);
      return;
    }

    // Track if any finger lands outside video rect in Direct mode
    for (let i = 0; i < pressed.length; i++) {
      const pt = pressed[i];
      if (!this.multiOrigins.has(pt.id) && pt.id !== this.firstId) {
        const hit = mapScreenToNorm(
          pt.x,
          pt.y,
          this.config.containerW,
          this.config.containerH,
          this.config.streamW,
          this.config.streamH,
          this.zoom,
          this.panX,
          this.panY,
          this.config.imeLiftY,
          false
        );
        if (hit === null) {
          this.onVideo = false;
        }
      }
    }

    if (pressed.length > 1 || (this.multiActive && this.directMode !== DirectMode.Pan)) {
      if (this.latchedImeGesture !== null) {
        this.latchedImeGesture = null;
        if (this.callbacks.onInvalidateImeGesture !== undefined) {
          this.callbacks.onInvalidateImeGesture();
        }
      }
      this.clearLongPressTimer();
      this.callbacks.onLongPressRing(false, 0, 0, 0);
      this.stopEdgeAutoPan();
      if (this.directMode === DirectMode.Hold) {
        this.callbacks.onHoldArmed(false, 0, 0);
      }
      if (this.directMode === DirectMode.Drag && this.callbacks.onDirectDragPos !== undefined) {
        this.callbacks.onDirectDragPos(false, 0, 0);
      }
      if (this.leftButtonDown) {
        this.callbacks.onMouseButton(0, false);
        this.leftButtonDown = false;
        this.callbacks.onReleaseModifiers();
      }
      this.isMultiTapCandidate = false;
      this.hasLastTapAnchor = false;
      this.handleMultiTouch(pressed, nowMs, true);
      if (this.multiPhase === MultiPhase.Pan && pressed.length === 1) {
        this.prevX = pressed[0].x;
        this.prevY = pressed[0].y;
        this.panMotion.reset(this.prevX, this.prevY, nowMs);
        this.panVelocityX = 0;
        this.panVelocityY = 0;
        this.directMode = DirectMode.Pan;
      } else {
        this.directMode = DirectMode.Multi;
      }
      return;
    }

    const p = pressed[0];
    const travel = dist2D(p.x, p.y, this.startX, this.startY);
    if (travel > this.firstTravel) {
      this.firstTravel = travel;
    }

    if (this.directMode === DirectMode.Pending || this.directMode === DirectMode.Pan) {
      const vel = this.panMotion.sample(p.x, p.y, nowMs);
      this.panVelocityX = vel.x;
      this.panVelocityY = vel.y;
      this.lastPanMs = nowMs;
    }

    if (this.directMode === DirectMode.Pending) {
      const effectiveSlop = this.isMultiTapCandidate ? DEFAULT_TOUCH_SLOP_VP * 1.75 : DEFAULT_TOUCH_SLOP_VP;
      if (travel > effectiveSlop) {
        this.latchedImeGesture = null;
        if (this.callbacks.onInvalidateImeGesture !== undefined) {
          this.callbacks.onInvalidateImeGesture();
        }
        this.clearLongPressTimer();
        this.callbacks.onLongPressRing(false, 0, 0, 0);
        this.directMode = DirectMode.Pan;
        this.isMultiTapCandidate = false;
        this.hasLastTapAnchor = false;
        this.prevX = p.x;
        this.prevY = p.y;
        this.applyLocalPan(p.x - this.startX, p.y - this.startY);
      }
    } else if (this.directMode === DirectMode.Pan) {
      const dx = p.x - this.prevX;
      const dy = p.y - this.prevY;
      this.prevX = p.x;
      this.prevY = p.y;
      if (dx !== 0 || dy !== 0) {
        this.applyLocalPan(dx, dy);
      }
    } else if (this.directMode === DirectMode.Hold) {
      if (travel >= DIRECT_HOLD_DRAG_SLOP_VP) {
        this.directMode = DirectMode.Drag;
        this.callbacks.onHoldArmed(false, 0, 0);
        this.moveDirectMouseTo(this.startX, this.startY);
        this.callbacks.onMouseButton(0, true);
        this.leftButtonDown = true;
        this.callbacks.onHaptic(false, true);
        this.lastDragX = p.x;
        this.lastDragY = p.y;
        if (this.callbacks.onDirectDragPos !== undefined) {
          this.callbacks.onDirectDragPos(true, p.x, p.y);
        }
        this.moveDirectMouseTo(p.x, p.y);
        this.syncEdgeAutoPan();
      }
    } else if (this.directMode === DirectMode.Drag) {
      if (p.x !== this.lastDragX || p.y !== this.lastDragY) {
        this.lastDragX = p.x;
        this.lastDragY = p.y;
        if (this.callbacks.onDirectDragPos !== undefined) {
          this.callbacks.onDirectDragPos(true, p.x, p.y);
        }
        this.moveDirectMouseTo(p.x, p.y);
        this.syncEdgeAutoPan();
      }
    }
  }

  private finishDirectGesture(upMs: number): void {
    this.clearLongPressTimer();
    this.stopEdgeAutoPan();
    this.callbacks.onLongPressRing(false, 0, 0, 0);
    if (this.callbacks.onDirectDragPos !== undefined) {
      this.callbacks.onDirectDragPos(false, 0, 0);
    }
    const fromPinchPan = this.multiActive && this.multiPhase === MultiPhase.Pan;
    if (this.multiActive) {
      this.finishMultiTouch(upMs, true);
    }

    if (this.directMode === DirectMode.Pending) {
      const latchedGesture = this.latchedImeGesture;
      this.latchedImeGesture = null;
      if (!this.suppressTap) {
        // Canonical Android DirectGestureController: always deliver immediate 0ms left-click
        // anchored to lastTapAnchor within 400ms / 44dp for reliable remote double-clicks.
        this.lastTapAnchorX = this.tapTargetX;
        this.lastTapAnchorY = this.tapTargetY;
        this.hasLastTapAnchor = true;
        this.lastTapUpMs = upMs;
        this.callbacks.onHaptic(false, true);
        this.callbacks.onRipple(this.tapTargetX, this.tapTargetY, false);
        const host = this.moveDirectMouseTo(this.tapTargetX, this.tapTargetY);
        this.callbacks.onMouseButton(0, true);
        const handledUp = host !== null && this.callbacks.onConfirmedTapUp !== undefined
          ? this.callbacks.onConfirmedTapUp(latchedGesture, host.normX, host.normY)
          : false;
        if (!handledUp) {
          this.callbacks.onMouseButton(0, false);
        }
        if (host !== null) {
          this.callbacks.onTapUpConfirmed(host.normX, host.normY);
        }
        this.callbacks.onReleaseModifiers();
      }
    } else if (this.directMode === DirectMode.Pan) {
      this.hasLastTapAnchor = false;
      if (fromPinchPan && this.zoom <= 1.04) {
        this.snapResetZoomIfNearOne();
      } else if (this.zoom > 1.02 && upMs - this.lastPanMs <= 60) {
        const speed = Math.sqrt(this.panVelocityX * this.panVelocityX + this.panVelocityY * this.panVelocityY);
        if (speed >= 100) {
          this.startPanFling(this.panVelocityX, this.panVelocityY);
        }
      }
    } else if (this.directMode === DirectMode.Drag) {
      this.hasLastTapAnchor = false;
      if (this.leftButtonDown) {
        this.moveDirectMouseTo(this.lastDragX, this.lastDragY);
        this.callbacks.onMouseButton(0, false);
        this.leftButtonDown = false;
        this.callbacks.onReleaseModifiers();
      }
    } else if (this.directMode === DirectMode.Hold) {
      this.hasLastTapAnchor = false;
      this.callbacks.onHoldArmed(false, 0, 0);
      this.callbacks.onRipple(this.startX, this.startY, true);
      this.moveDirectMouseTo(this.startX, this.startY);
      this.callbacks.onMouseButton(1, true);
      this.callbacks.onMouseButton(1, false);
      this.callbacks.onReleaseModifiers();
    }

    this.isMultiTapCandidate = false;
    this.directMode = DirectMode.Done;
  }

  private moveDirectMouseTo(x: number, y: number): HostCoord | null {
    const host = mapScreenToHost(
      x,
      y,
      this.config.containerW,
      this.config.containerH,
      this.config.streamW,
      this.config.streamH,
      this.zoom,
      this.panX,
      this.panY,
      this.config.imeLiftY,
      true
    );
    if (host === null) {
      return null;
    }
    this.cursorNormX = host.normX;
    this.cursorNormY = host.normY;
    this.callbacks.onMouseMove(host.x, host.y, host.normX, host.normY);
    return host;
  }

  private applyLocalPan(dx: number, dy: number): void {
    if (this.zoom <= 1.0) {
      return;
    }
    const clamped = clampPanOffset(
      this.panX + dx,
      this.panY + dy,
      this.zoom,
      this.config.containerW,
      this.config.containerH,
      this.config.streamW,
      this.config.streamH
    );
    if (clamped.x !== this.panX || clamped.y !== this.panY) {
      this.panX = clamped.x;
      this.panY = clamped.y;
      this.callbacks.onViewportChange(this.zoom, this.panX, this.panY);
    }
  }

  // ---- Long-Press Timer (with 100ms ring start delay matching GESTURE_LONG_PRESS_RING_DELAY_MS) ----

  private armLongPressTimer(durationMs: number, isDirect: boolean): void {
    this.clearLongPressTimer();
    const ringDelay = Math.min(GESTURE_LONG_PRESS_RING_DELAY_MS, durationMs);
    const ringSweepMs = Math.max(1, durationMs - ringDelay);

    this.longPressRingDelayTimer = setTimeout(() => {
      this.longPressRingDelayTimer = -1;
      if (isDirect) {
        if (this.directMode !== DirectMode.Pending || !this.onVideo) {
          return;
        }
        this.callbacks.onLongPressRing(true, this.startX, this.startY, ringSweepMs);
      } else {
        if (this.padMode !== PadMode.Pending) {
          return;
        }
        const screen = mapNormToScreen(
          this.cursorNormX,
          this.cursorNormY,
          this.config.containerW,
          this.config.containerH,
          this.config.streamW,
          this.config.streamH,
          this.zoom,
          this.panX,
          this.panY,
          this.config.imeLiftY
        );
        if (screen !== null) {
          this.callbacks.onLongPressRing(true, screen.x, screen.y, ringSweepMs);
        }
      }
    }, ringDelay);

    this.longPressTimer = setTimeout(() => {
      this.longPressTimer = -1;
      this.callbacks.onLongPressRing(false, 0, 0, 0);
      if (isDirect) {
        if (this.directMode !== DirectMode.Pending || !this.onVideo) {
          return;
        }
        this.latchedImeGesture = null;
        if (this.callbacks.onInvalidateImeGesture !== undefined) {
          this.callbacks.onInvalidateImeGesture();
        }
        this.directMode = DirectMode.Hold;
        this.isMultiTapCandidate = false;
        this.hasLastTapAnchor = false;
        this.callbacks.onHaptic(true, true);
        this.callbacks.onHoldArmed(true, this.startX, this.startY);
      } else {
        if (this.padMode !== PadMode.Pending) {
          return;
        }
        this.latchedImeGesture = null;
        if (this.callbacks.onInvalidateImeGesture !== undefined) {
          this.callbacks.onInvalidateImeGesture();
        }
        this.padMode = PadMode.LongPressed;
        this.callbacks.onHaptic(true, false);
        const screen = mapNormToScreen(
          this.cursorNormX,
          this.cursorNormY,
          this.config.containerW,
          this.config.containerH,
          this.config.streamW,
          this.config.streamH,
          this.zoom,
          this.panX,
          this.panY,
          this.config.imeLiftY
        );
        if (screen !== null) {
          this.callbacks.onHoldArmed(true, screen.x, screen.y);
        }
      }
    }, durationMs);
  }

  private clearLongPressTimer(): void {
    if (this.longPressRingDelayTimer !== -1) {
      clearTimeout(this.longPressRingDelayTimer);
      this.longPressRingDelayTimer = -1;
    }
    if (this.longPressTimer !== -1) {
      clearTimeout(this.longPressTimer);
      this.longPressTimer = -1;
    }
  }

  // ---- Edge Auto-Pan (Direct Hold-Drag near viewport edges, 48dp margin / 14dp max step) ----

  private computeEdgeAutoPanStep(x: number, y: number): Point2D | null {
    if (this.zoom <= 1.02) {
      return null;
    }
    const cw = this.config.containerW;
    const ch = this.config.containerH;
    if (cw <= 0 || ch <= 0) {
      return null;
    }
    let dx = 0;
    if (x < EDGE_AUTO_PAN_MARGIN_VP) {
      dx = EDGE_AUTO_PAN_MAX_STEP_VP * (1.0 - Math.max(0, x) / EDGE_AUTO_PAN_MARGIN_VP);
    } else if (x > cw - EDGE_AUTO_PAN_MARGIN_VP) {
      dx = -EDGE_AUTO_PAN_MAX_STEP_VP * (1.0 - Math.max(0, cw - x) / EDGE_AUTO_PAN_MARGIN_VP);
    }
    let dy = 0;
    if (y < EDGE_AUTO_PAN_MARGIN_VP) {
      dy = EDGE_AUTO_PAN_MAX_STEP_VP * (1.0 - Math.max(0, y) / EDGE_AUTO_PAN_MARGIN_VP);
    } else if (y > ch - EDGE_AUTO_PAN_MARGIN_VP) {
      dy = -EDGE_AUTO_PAN_MAX_STEP_VP * (1.0 - Math.max(0, ch - y) / EDGE_AUTO_PAN_MARGIN_VP);
    }
    if (dx === 0 && dy === 0) {
      return null;
    }
    const next = clampPanOffset(
      this.panX + dx,
      this.panY + dy,
      this.zoom,
      cw,
      ch,
      this.config.streamW,
      this.config.streamH
    );
    if (next.x === this.panX && next.y === this.panY) {
      return null;
    }
    return next;
  }

  private syncEdgeAutoPan(): void {
    if (this.computeEdgeAutoPanStep(this.lastDragX, this.lastDragY) !== null) {
      if (this.edgePanTimer === -1) {
        this.edgePanTimer = setInterval(() => {
          const target = this.computeEdgeAutoPanStep(this.lastDragX, this.lastDragY);
          if (target === null) {
            this.stopEdgeAutoPan();
            return;
          }
          this.panX = target.x;
          this.panY = target.y;
          this.callbacks.onViewportChange(this.zoom, this.panX, this.panY);
          this.moveDirectMouseTo(this.lastDragX, this.lastDragY);
        }, 16);
      }
    } else {
      this.stopEdgeAutoPan();
    }
  }

  private stopEdgeAutoPan(): void {
    if (this.edgePanTimer !== -1) {
      clearInterval(this.edgePanTimer);
      this.edgePanTimer = -1;
    }
  }

  // ---- Multi-Finger Arbitrator (1:1 port of Android TwoFingerArbitrator) ----

  private hasPointId(pressed: TouchSample[], id: number): boolean {
    for (let i = 0; i < pressed.length; i++) {
      if (pressed[i].id === id) {
        return true;
      }
    }
    return false;
  }

  private observeMultiOrigin(id: number, x: number, y: number): void {
    if (!this.multiTapEligible) {
      return;
    }
    const origin = this.multiOrigins.get(id);
    if (origin === undefined || dist2D(x, y, origin.x, origin.y) >= this.multiSlop) {
      this.multiTapEligible = false;
    }
  }

  private rebaseMulti(a: TouchSample, b: TouchSample): void {
    this.multiA0 = { id: a.id, x: a.x, y: a.y, timestampMs: a.timestampMs };
    this.multiB0 = { id: b.id, x: b.x, y: b.y, timestampMs: b.timestampMs };
    this.multiStartCenterX = (a.x + b.x) * 0.5;
    this.multiStartCenterY = (a.y + b.y) * 0.5;
    this.multiSpan0 = dist2D(a.x, a.y, b.x, b.y);
    this.multiPrevCenterX = this.multiStartCenterX;
    this.multiPrevCenterY = this.multiStartCenterY;
    this.multiPrevSpan = this.multiSpan0;
    this.multiPinchCandidate = false;
    this.multiMotion.reset(this.multiStartCenterX, this.multiStartCenterY, a.timestampMs);
    this.multiSurvivor = null;
  }

  private handleMultiTouch(pressed: TouchSample[], nowMs: number, isDirect: boolean): void {
    if (!this.multiActive) {
      this.multiActive = true;
      this.multiPhase = MultiPhase.Pending;
      this.multiDownMs = nowMs;
      this.multiSlop = nowMs - this.downMs <= 60 ? 8.0 : clamp(DEFAULT_TOUCH_SLOP_VP, 8.0, 10.0);
      this.multiRemoteAllowed = isDirect ? this.onVideo : true;
      this.multiPinchCandidate = false;
      this.multiPreviousCount = pressed.length;
      this.multiHadPinch = false;
      this.multiScrollEmitted = 0;
      this.multiScrollVelocity = 0;
      this.multiScrollLastMoveMs = -1;
      this.multiScrollCrossTravel = 0;
      this.multiWheelCarry.reset();
      this.multiSurvivor = null;
      this.multiOrigins.clear();
      this.multiOrigins.set(this.firstId, {
        id: this.firstId,
        x: this.startX,
        y: this.startY,
        timestampMs: this.downMs,
      });
      const canTap = !this.suppressTap &&
        this.firstTravel < this.multiSlop &&
        this.hasPointId(pressed, this.firstId) &&
        nowMs - this.downMs <= TWO_FINGER_TAP_MAX_MS;
      this.multiTapEligible = canTap;
      for (let i = 0; i < pressed.length; i++) {
        const pt = pressed[i];
        if (!this.multiOrigins.has(pt.id)) {
          this.multiOrigins.set(pt.id, { id: pt.id, x: pt.x, y: pt.y, timestampMs: pt.timestampMs });
        }
        this.observeMultiOrigin(pt.id, pt.x, pt.y);
      }
      if (pressed.length === 2) {
        this.rebaseMulti(pressed[0], pressed[1]);
      } else if (pressed.length >= 3 && pressed.length <= 4 && this.multiTapEligible) {
        this.multiPhase = MultiPhase.Three;
      } else {
        this.multiPhase = MultiPhase.Ended;
      }
      return;
    }

    if (this.multiPhase === MultiPhase.Ended) {
      return;
    }

    if (isDirect && !this.onVideo) {
      this.multiRemoteAllowed = false;
    }

    const count = pressed.length;
    if (count > 4 || (count >= 3 && this.multiPhase !== MultiPhase.Three)) {
      if (
        count >= 3 &&
        count <= 4 &&
        this.multiPhase === MultiPhase.Pending &&
        this.multiSurvivor === null &&
        nowMs - this.multiDownMs <= THREE_FINGER_TAP_MAX_MS &&
        this.multiA0 !== null &&
        this.multiB0 !== null &&
        this.hasPointId(pressed, this.multiA0.id) &&
        this.hasPointId(pressed, this.multiB0.id)
      ) {
        for (let i = 0; i < count; i++) {
          const pt = pressed[i];
          if (!this.multiOrigins.has(pt.id)) {
            this.multiOrigins.set(pt.id, { id: pt.id, x: pt.x, y: pt.y, timestampMs: pt.timestampMs });
          }
        }
        this.multiPhase = MultiPhase.Three;
      } else {
        this.multiPhase = MultiPhase.Ended;
        return;
      }
    } else if (this.multiPhase === MultiPhase.Three && count === 4 && this.multiPreviousCount === 3) {
      let missingOrigin = false;
      this.multiOrigins.forEach((_origin: PointSnapshot, id: number) => {
        if (!this.hasPointId(pressed, id)) {
          missingOrigin = true;
        }
      });
      if (
        this.multiOrigins.size !== 3 ||
        this.multiSurvivor !== null ||
        nowMs - this.multiDownMs > THREE_FINGER_TAP_MAX_MS ||
        missingOrigin
      ) {
        this.multiPhase = MultiPhase.Ended;
        return;
      }
      for (let i = 0; i < count; i++) {
        const pt = pressed[i];
        if (!this.multiOrigins.has(pt.id)) {
          this.multiOrigins.set(pt.id, { id: pt.id, x: pt.x, y: pt.y, timestampMs: pt.timestampMs });
        }
      }
    } else if (count > this.multiPreviousCount) {
      this.multiTapEligible = false;
    }
    this.multiPreviousCount = count;

    for (let i = 0; i < count; i++) {
      this.observeMultiOrigin(pressed[i].id, pressed[i].x, pressed[i].y);
    }

    if (this.multiPhase === MultiPhase.Three) {
      if (!this.multiTapEligible) {
        this.multiPhase = MultiPhase.Ended;
      }
      return;
    }

    if (count === 1) {
      const p = pressed[0];
      if (this.multiSurvivor === null) {
        this.multiSurvivor = { id: p.id, x: p.x, y: p.y, timestampMs: nowMs };
      } else if (this.multiSurvivor.id !== p.id) {
        this.multiPhase = MultiPhase.Ended;
      } else if (
        this.multiPhase === MultiPhase.Pinch &&
        isDirect &&
        this.zoom > 1.02 &&
        dist2D(p.x, p.y, this.multiSurvivor.x, this.multiSurvivor.y) > DEFAULT_TOUCH_SLOP_VP
      ) {
        this.multiPhase = MultiPhase.Pan;
        this.multiSurvivor = null;
      }
      return;
    }

    if (this.multiPhase === MultiPhase.Pan) {
      this.multiPhase = MultiPhase.Pinch;
      this.multiHadPinch = true;
      this.rebaseMulti(pressed[0], pressed[1]);
      return;
    }

    if (this.multiSurvivor !== null) {
      if (nowMs - this.multiSurvivor.timestampMs > 160 || !this.hasPointId(pressed, this.multiSurvivor.id)) {
        this.multiPhase = MultiPhase.Ended;
        return;
      }
      this.multiScrollVelocity = 0;
      this.multiScrollLastMoveMs = -1;
      this.multiWheelCarry.reset();
      this.rebaseMulti(pressed[0], pressed[1]);
      return;
    }

    if (this.multiA0 === null || this.multiB0 === null) {
      this.rebaseMulti(pressed[0], pressed[1]);
      return;
    }

    const a = pressed[0].id === this.multiA0.id ? pressed[0] : pressed[1];
    const b = pressed[0].id === this.multiA0.id ? pressed[1] : pressed[0];
    if (a.id !== this.multiA0.id || b.id !== this.multiB0.id) {
      this.multiTapEligible = false;
      this.multiScrollVelocity = 0;
      this.multiScrollLastMoveMs = -1;
      this.multiWheelCarry.reset();
      this.rebaseMulti(pressed[0], pressed[1]);
      return;
    }

    const centerX = (a.x + b.x) * 0.5;
    const centerY = (a.y + b.y) * 0.5;
    const span = dist2D(a.x, a.y, b.x, b.y);
    const velocity = this.multiMotion.sample(centerX, centerY, nowMs);

    const ux = a.x - this.multiA0.x;
    const uy = a.y - this.multiA0.y;
    const vx = b.x - this.multiB0.x;
    const vy = b.y - this.multiB0.y;
    const midX = (ux + vx) * 0.5;
    const midY = (uy + vy) * 0.5;
    const m = Math.sqrt(midX * midX + midY * midY);
    const s = Math.abs(span - this.multiSpan0);
    const dot = ux * vx + uy * vy;
    const slop = this.multiSlop;
    const pinchThreshold = 1.25 * slop;

    if (this.multiPhase === MultiPhase.Pending) {
      const shared = m === 0 ? 0 : Math.min(ux * midX + uy * midY, vx * midX + vy * midY) / m;
      const isPinch = s >= pinchThreshold && s >= 0.85 * m;
      if (m >= slop && dot > 0 && shared >= 0.5 * slop && s < 1.25 * m) {
        this.multiPhase = MultiPhase.Scroll;
        this.multiScrollStartMs = nowMs;
        this.multiScrollHorizontal = Math.abs(midX) > 1.2 * Math.abs(midY);
        if (this.multiRemoteAllowed) {
          if (isDirect) {
            this.moveDirectMouseTo(this.multiStartCenterX, this.multiStartCenterY);
          } else {
            this.ensureCursorVisible(true);
          }
        }
      } else if (
        isPinch &&
        (this.multiPinchCandidate ||
          Math.min(Math.sqrt(ux * ux + uy * uy), Math.sqrt(vx * vx + vy * vy)) >= 0.5 * slop ||
          s >= 2.0 * slop)
      ) {
        this.multiPhase = MultiPhase.Pinch;
        this.multiHadPinch = true;
      }
      this.multiPinchCandidate = isPinch;
    } else if (
      this.multiPhase === MultiPhase.Scroll &&
      nowMs - this.multiScrollStartMs <= 180 &&
      this.multiScrollEmitted < 120 &&
      dot < 0 &&
      s >= Math.max(18, pinchThreshold)
    ) {
      this.multiScrollVelocity = 0;
      this.multiScrollLastMoveMs = -1;
      this.multiWheelCarry.reset();
      this.multiPhase = MultiPhase.Pinch;
      this.multiHadPinch = true;
      this.multiPrevCenterX = centerX;
      this.multiPrevCenterY = centerY;
      this.multiPrevSpan = span;
      return;
    }

    if (this.multiPhase === MultiPhase.Scroll) {
      if (this.multiRemoteAllowed) {
        this.feedTwoFingerScroll(
          centerX - this.multiPrevCenterX,
          centerY - this.multiPrevCenterY,
          velocity.x,
          velocity.y,
          nowMs
        );
      } else {
        // Off-video 2-finger scroll falls back to local pan (span == prevSpan -> zero zoom change)
        const next = computePinchPanStep(
          this.zoom,
          this.panX,
          this.panY,
          { x: this.multiPrevCenterX, y: this.multiPrevCenterY },
          { x: centerX, y: centerY },
          span,
          span,
          this.config.containerW,
          this.config.containerH,
          this.config.streamW,
          this.config.streamH,
          this.prevImeLiftY,
          this.config.imeLiftY
        );
        this.zoom = next.zoom;
        this.panX = next.panX;
        this.panY = next.panY;
        this.callbacks.onViewportChange(this.zoom, this.panX, this.panY);
      }
    } else if (this.multiPhase === MultiPhase.Pinch) {
      const next = computePinchPanStep(
        this.zoom,
        this.panX,
        this.panY,
        { x: this.multiPrevCenterX, y: this.multiPrevCenterY },
        { x: centerX, y: centerY },
        this.multiPrevSpan,
        span,
        this.config.containerW,
        this.config.containerH,
        this.config.streamW,
        this.config.streamH,
        this.prevImeLiftY,
        this.config.imeLiftY
      );
      this.zoom = next.zoom;
      this.panX = next.panX;
      this.panY = next.panY;
      this.callbacks.onViewportChange(this.zoom, this.panX, this.panY);
    }

    this.multiPrevCenterX = centerX;
    this.multiPrevCenterY = centerY;
    this.multiPrevSpan = span;
  }

  private feedTwoFingerScroll(dx: number, dy: number, speedX: number, speedY: number, nowMs: number): void {
    const along = this.multiScrollHorizontal ? dx : dy;
    const cross = this.multiScrollHorizontal ? dy : dx;
    if (Math.abs(cross) > 2.0 * Math.abs(along)) {
      this.multiScrollCrossTravel = this.multiScrollCrossTravel * cross < 0
        ? cross
        : this.multiScrollCrossTravel + cross;
      if (Math.abs(this.multiScrollCrossTravel) >= 28) {
        this.multiScrollHorizontal = !this.multiScrollHorizontal;
        this.multiScrollCrossTravel = 0;
        this.multiScrollVelocity = 0;
        this.multiWheelCarry.reset();
      }
    } else if (along !== 0) {
      this.multiScrollCrossTravel = 0;
    }

    const vpDelta = this.multiScrollHorizontal ? -dx : dy;
    if (vpDelta === 0) {
      return;
    }
    const vpPerSec = this.multiScrollHorizontal ? -speedX : speedY;
    const t = clamp((Math.abs(vpPerSec) - 120) / 1080, 0, 1);
    const gain = 3.0 + 6.0 * t * t * (3.0 - 2.0 * t);
    this.multiScrollVelocity = vpPerSec * gain;
    this.multiScrollLastMoveMs = nowMs;
    const step = this.multiWheelCarry.add(vpDelta * gain);
    if (step !== 0) {
      this.multiScrollEmitted += Math.abs(step);
      this.callbacks.onWheel(step, this.multiScrollHorizontal);
    }
  }

  private finishMultiTouch(upMs: number, isDirect: boolean): void {
    if (this.multiPhase === MultiPhase.Pending) {
      if (this.multiRemoteAllowed && this.multiTapEligible && upMs - this.multiDownMs <= TWO_FINGER_TAP_MAX_MS) {
        this.callbacks.onHaptic(true, isDirect);
        if (isDirect) {
          this.callbacks.onRipple(this.multiStartCenterX, this.multiStartCenterY, true);
          this.moveDirectMouseTo(this.multiStartCenterX, this.multiStartCenterY);
        } else {
          this.ensureCursorVisible(false);
          const host = normToHostCoord(this.cursorNormX, this.cursorNormY);
          this.emitCursorRipple(true);
          this.lastLocalMoveMs = upMs;
          this.callbacks.onMouseMove(host.x, host.y, host.normX, host.normY);
        }
        this.callbacks.onMouseButton(1, true);
        this.callbacks.onMouseButton(1, false);
        this.callbacks.onReleaseModifiers();
      }
    } else if (this.multiPhase === MultiPhase.Three) {
      if (this.multiRemoteAllowed && this.multiTapEligible && upMs - this.multiDownMs <= THREE_FINGER_TAP_MAX_MS) {
        this.callbacks.onHaptic(false, isDirect);
        this.callbacks.onToggleKeyboard();
      }
    } else if (this.multiPhase === MultiPhase.Scroll) {
      if (this.multiRemoteAllowed && !this.config.hasActiveModifier && this.multiScrollLastMoveMs >= 0) {
        const idle = upMs - this.multiScrollLastMoveMs;
        const factor = clamp((120 - idle) / 75, 0, 1);
        const speed = clamp(this.multiScrollVelocity, -2600, 2600) * factor;
        if (Math.abs(speed) >= 160) {
          this.startScrollFling(speed, this.multiScrollHorizontal);
        }
      }
    } else if (this.multiPhase === MultiPhase.Pinch || (this.multiPhase === MultiPhase.Ended && this.multiHadPinch)) {
      this.snapResetZoomIfNearOne();
    }

    this.multiActive = false;
    this.multiSurvivor = null;
  }

  private snapResetZoomIfNearOne(): void {
    if (this.zoom > 1.0 && this.zoom <= 1.04) {
      this.zoom = 1.0;
      this.panX = 0.0;
      this.panY = 0.0;
      this.callbacks.onViewportChange(this.zoom, this.panX, this.panY);
    }
  }

  // ---- Analytic Exponential Decay Fling Inertia (rate = 8.0, 1:1 Android decayMotion) ----

  private startScrollFling(initialVelocity: number, horizontal: boolean): void {
    this.cancelFling();
    if (this.config.hasActiveModifier) {
      return;
    }
    let velocity = initialVelocity;
    let prevMs = Date.now();
    const carry = this.multiWheelCarry;
    this.flingTimer = setInterval(() => {
      const nowMs = Date.now();
      const dtSec = clamp((nowMs - prevMs) / 1000.0, 0.001, 0.05);
      prevMs = nowMs;
      const decay = Math.exp(-8.0 * dtSec);
      const distance = (velocity * (1.0 - decay)) / 8.0;
      velocity *= decay;
      const wheel = carry.add(distance);
      if (wheel !== 0) {
        this.callbacks.onWheel(wheel, horizontal);
      }
      if (Math.abs(velocity) < 40) {
        this.cancelFling();
      }
    }, 16);
  }

  private startPanFling(vx: number, vy: number): void {
    this.cancelFling();
    const initSpeed = Math.sqrt(vx * vx + vy * vy);
    if (initSpeed < 20) {
      return;
    }
    const dirX = vx / initSpeed;
    const dirY = vy / initSpeed;
    let speed = initSpeed;
    let prevMs = Date.now();
    this.flingTimer = setInterval(() => {
      const nowMs = Date.now();
      const dtSec = clamp((nowMs - prevMs) / 1000.0, 0.001, 0.05);
      prevMs = nowMs;
      const decay = Math.exp(-8.0 * dtSec);
      const distance = (speed * (1.0 - decay)) / 8.0;
      speed *= decay;
      const prevX = this.panX;
      const prevY = this.panY;
      this.applyLocalPan(dirX * distance, dirY * distance);
      if (speed < 20 || (this.panX === prevX && this.panY === prevY)) {
        this.cancelFling();
      }
    }, 16);
  }

  private cancelFling(): boolean {
    if (this.flingTimer !== -1) {
      clearInterval(this.flingTimer);
      this.flingTimer = -1;
      return true;
    }
    return false;
  }
}
