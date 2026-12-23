import { Offset } from './CoordinateMapping';

export const GESTURE_LONG_PRESS_MS: number = 380;
export const DIRECT_LONG_PRESS_MS: number = 300;
export const DIRECT_HOLD_DRAG_SLOP_DP: number = 10;
export const DIRECT_DOUBLE_TAP_WINDOW_MS: number = 400;
export const DIRECT_DOUBLE_TAP_MAX_DIST_DP: number = 44;
export const GESTURE_LONG_PRESS_RING_DELAY_MS: number = 100;
export const TRACKPAD_DOUBLE_TAP_WINDOW_MS: number = 180;
export const TRACKPAD_DOUBLE_TAP_LIFT_MAX_MS: number = 260;
export const TWO_FINGER_TAP_MAX_MS: number = 270;
export const THREE_FINGER_TAP_MAX_MS: number = 280;

function clampNumber(value: number, min: number, max: number): number {
  if (value < min) {
    return min;
  }
  if (value > max) {
    return max;
  }
  return value;
}

export class TouchPoint {
  readonly id: number;
  readonly pos: Offset;
  readonly uptimeMs: number;

  constructor(id: number, pos: Offset, uptimeMs: number = 0) {
    this.id = id;
    this.pos = pos;
    this.uptimeMs = uptimeMs;
  }
}

export class TouchPointSlot {
  id: number;
  pos: Offset;
  uptimeMs: number;

  constructor(id: number, pos: Offset, uptimeMs: number) {
    this.id = id;
    this.pos = pos;
    this.uptimeMs = uptimeMs;
  }

  snapshot(): TouchPoint {
    return new TouchPoint(this.id, this.pos, this.uptimeMs);
  }
}

/** Event-local slots. Gesture anchors that outlive an event must snapshot their values. */
export class TouchPointBuffer {
  private readonly slots: TouchPointSlot[] = [];
  private _size: number = 0;

  get size(): number {
    return this._size;
  }

  get(index: number): TouchPointSlot {
    return this.slots[index];
  }

  clear(): void {
    this._size = 0;
  }

  add(id: number, pos: Offset, uptimeMs: number): void {
    if (this._size === this.slots.length) {
      this.slots.push(new TouchPointSlot(id, pos, uptimeMs));
    } else {
      const slot = this.slots[this._size];
      slot.id = id;
      slot.pos = pos;
      slot.uptimeMs = uptimeMs;
    }
    this._size += 1;
  }

  indexOfId(id: number): number {
    for (let i = 0; i < this._size; i++) {
      if (this.slots[i].id === id) {
        return i;
      }
    }
    return -1;
  }
}

function listToBuffer(points: ReadonlyArray<TouchPoint>): TouchPointBuffer {
  const buffer = new TouchPointBuffer();
  for (let i = 0; i < points.length; i++) {
    const point = points[i];
    buffer.add(point.id, point.pos, point.uptimeMs);
  }
  return buffer;
}

export class TwoFingerPolicy {
  static readonly Trackpad: TwoFingerPolicy = new TwoFingerPolicy(false, false, false, false);
  static readonly Direct: TwoFingerPolicy = new TwoFingerPolicy(true, false, true, true);

  readonly anchorCursorOnScrollStart: boolean;
  readonly recenterCursorOnPinch: boolean;
  readonly allowPinchToSinglePanHandoff: boolean;
  readonly rightClickAtCentroid: boolean;

  constructor(
    anchorCursorOnScrollStart: boolean,
    recenterCursorOnPinch: boolean,
    allowPinchToSinglePanHandoff: boolean,
    rightClickAtCentroid: boolean,
  ) {
    this.anchorCursorOnScrollStart = anchorCursorOnScrollStart;
    this.recenterCursorOnPinch = recenterCursorOnPinch;
    this.allowPinchToSinglePanHandoff = allowPinchToSinglePanHandoff;
    this.rightClickAtCentroid = rightClickAtCentroid;
  }
}

export interface TwoFingerCallbacks {
  onCancelScrollFling?: () => boolean;
  onLocalPinchPan(centroid: Offset, prevCentroid: Offset, span: number, prevSpan: number, recenterCursor: boolean): void;
  onPinchEnded?: () => void;
  sendWheel(delta: number, horizontal: boolean): void;
  onTwoFingerScrollFling?: (velocity: number, horizontal: boolean, carry: WheelCarry) => void;
  onScrollStart?: (anchor: Offset | null) => void;
  onTwoFingerTap?: (anchor: Offset | null) => void;
  onThreeFingerHaptic(): void;
  onToggleKeyboard(): void;
}

interface ResolvedTwoFingerCallbacks {
  onLocalPinchPan(centroid: Offset, prevCentroid: Offset, span: number, prevSpan: number, recenterCursor: boolean): void;
  onPinchEnded(): void;
  sendWheel(delta: number, horizontal: boolean): void;
  onTwoFingerScrollFling(velocity: number, horizontal: boolean, carry: WheelCarry): void;
  onScrollStart(anchor: Offset | null): void;
  onTwoFingerTap(anchor: Offset | null): void;
  onThreeFingerHaptic(): void;
  onToggleKeyboard(): void;
}

// Finger-driven motion and its deceleration share the exact same fractional wheel debt.
export class WheelCarry {
  private units: number = 0;

  add(delta: number): number {
    this.units += delta;
    if (Math.abs(this.units) < 12) {
      return 0;
    }
    const step = Math.trunc(this.units);
    this.units -= step;
    return step;
  }
}

/** Velocity over the last 60 ms of hardware time, interpolating the oldest interval. */
class MotionWindow {
  private readonly times: Float64Array = new Float64Array(64);
  private readonly xs: Float64Array = new Float64Array(64);
  private readonly ys: Float64Array = new Float64Array(64);
  private first: number = 0;
  private last: number = 0;

  private next(index: number): number {
    return (index + 1) % this.times.length;
  }

  private put(pos: Offset, ms: number): void {
    this.xs[this.last] = pos.x;
    this.ys[this.last] = pos.y;
    this.times[this.last] = ms;
  }

  reset(pos: Offset, ms: number): void {
    this.first = 0;
    this.last = 0;
    this.put(pos, ms);
  }

  sample(pos: Offset, ms: number): Offset {
    if (this.times[this.last] !== ms) {
      this.last = this.next(this.last);
    }
    this.put(pos, ms);
    const cutoff = ms - 60;
    while (this.first !== this.last && this.times[this.next(this.first)] <= cutoff) {
      this.first = this.next(this.first);
    }
    if (this.first === this.last) {
      return Offset.Zero;
    }
    const firstPos = new Offset(this.xs[this.first], this.ys[this.first]);
    if (this.times[this.first] >= cutoff) {
      return pos.minus(firstPos).times(1000 / (ms - this.times[this.first]));
    }
    const second = this.next(this.first);
    // No intervening events during a dwell: start the window at the last known position.
    if (second === this.last) {
      return pos.minus(firstPos).times(1000 / 60);
    }
    const t = (cutoff - this.times[this.first]) / (this.times[second] - this.times[this.first]);
    const secondPos = new Offset(this.xs[second], this.ys[second]);
    const start = firstPos.plus(secondPos.minus(firstPos).times(t));
    return pos.minus(start).times(1000 / 60);
  }
}

class TwoFingerScrollEmitter {
  private readonly density: number;
  private readonly callbacks: ResolvedTwoFingerCallbacks;
  private horizontal: boolean = false;
  private crossTravel: number = 0;
  private carry: WheelCarry = new WheelCarry();
  private velocity: number = 0;
  private lastMoveMs: number | null = null;
  private _emitted: number = 0;

  constructor(density: number, callbacks: ResolvedTwoFingerCallbacks) {
    this.density = density;
    this.callbacks = callbacks;
  }

  get emitted(): number {
    return this._emitted;
  }

  lock(displacement: Offset): void {
    this.horizontal = Math.abs(displacement.x) > 1.2 * Math.abs(displacement.y);
  }

  stop(): void {
    this.velocity = 0;
    this.lastMoveMs = null;
    this.crossTravel = 0;
    this.carry = new WheelCarry();
  }

  feed(delta: Offset, speed: Offset, nowMs: number): void {
    const along = this.horizontal ? delta.x : delta.y;
    const cross = this.horizontal ? delta.y : delta.x;
    if (Math.abs(cross) > 2 * Math.abs(along)) {
      this.crossTravel = this.crossTravel * cross < 0 ? cross : this.crossTravel + cross;
      if (Math.abs(this.crossTravel) >= 28 * this.density) {
        this.horizontal = !this.horizontal;
        this.stop();
      }
    } else if (along !== 0) {
      this.crossTravel = 0;
    }
    const dp = (this.horizontal ? -delta.x : delta.y) / this.density;
    if (dp === 0) {
      return;
    }
    const dpPerSec = (this.horizontal ? -speed.x : speed.y) / this.density;
    const t = clampNumber((Math.abs(dpPerSec) - 120) / 1080, 0, 1);
    const gain = 3 + 6 * t * t * (3 - 2 * t);
    this.velocity = dpPerSec * gain;
    this.lastMoveMs = nowMs;
    const step = this.carry.add(dp * gain);
    if (step !== 0) {
      this._emitted += Math.abs(step);
      this.callbacks.sendWheel(step, this.horizontal);
    }
  }

  fling(upMs: number): void {
    if (this.lastMoveMs === null) {
      return;
    }
    const idle = upMs - this.lastMoveMs;
    const factor = clampNumber((120 - idle) / 75, 0, 1);
    const speed = clampNumber(this.velocity, -2600, 2600) * factor;
    if (Math.abs(speed) >= 160) {
      this.callbacks.onTwoFingerScrollFling(speed, this.horizontal, this.carry);
    }
  }
}

enum MultiPhase {
  Pending = 'Pending',
  Scroll = 'Scroll',
  Pinch = 'Pinch',
  Three = 'Three',
  Suspended = 'Suspended',
  Pan = 'Pan',
  Ended = 'Ended',
}

/** One arbiter owns each multi-finger sequence, including staggered lifts and re-contact. */
class TwoFingerArbitrator {
  private readonly policy: TwoFingerPolicy;
  private readonly callbacks: ResolvedTwoFingerCallbacks;
  private readonly touchSlop: number;
  private readonly density: number;
  private readonly twoTapMs: number;
  private readonly threeTapMs: number;
  private remoteAllowed: boolean;

  private readonly downMs: number;
  private readonly slop: number;
  private readonly pinchThreshold: number;
  private readonly motion: MotionWindow = new MotionWindow();
  private readonly scroll: TwoFingerScrollEmitter;
  private readonly tapOrigins: TouchPointBuffer = new TouchPointBuffer();
  private tapEligible: boolean;
  private readonly tapDownMs: number;
  private previousCount: number;
  private a0: TouchPoint;
  private b0: TouchPoint;
  private span0: number = 0;
  private startCenter: Offset = Offset.Zero;
  private prevCenter: Offset = Offset.Zero;
  private prevSpan: number = 0;
  private pinchCandidate: boolean = false;
  private hadPinch: boolean = false;
  private scrollStartMs: number = 0;
  private remaining: TouchPoint | null = null;
  private _phase: MultiPhase = MultiPhase.Pending;

  constructor(
    policy: TwoFingerPolicy,
    callbacks: ResolvedTwoFingerCallbacks,
    touchSlop: number,
    density: number,
    explicitPinchSlopPx: number,
    twoTapMs: number,
    threeTapMs: number,
    first: TouchPoint,
    firstTravel: number,
    canTap: boolean,
    points: TouchPointBuffer,
    remoteAllowed: boolean = true,
  ) {
    this.policy = policy;
    this.callbacks = callbacks;
    this.touchSlop = touchSlop;
    this.density = density;
    this.twoTapMs = twoTapMs;
    this.threeTapMs = threeTapMs;
    this.remoteAllowed = remoteAllowed;

    this.downMs = points.get(0).uptimeMs;
    this.slop = this.downMs - first.uptimeMs <= 60
      ? 8 * density
      : clampNumber(touchSlop, 8 * density, 10 * density);
    this.pinchThreshold = Math.max(1.25 * this.slop, explicitPinchSlopPx);
    this.scroll = new TwoFingerScrollEmitter(density, callbacks);
    this.tapOrigins.add(first.id, first.pos, first.uptimeMs);
    this.tapEligible = canTap && firstTravel < this.slop && points.indexOfId(first.id) >= 0;
    this.tapDownMs = this.downMs;
    this.previousCount = points.size;
    this.a0 = points.get(0).snapshot();
    this.b0 = points.get(1).snapshot();

    for (let i = 0; i < points.size; i++) {
      const p = points.get(i);
      if (this.tapOrigins.indexOfId(p.id) < 0) {
        this.tapOrigins.add(p.id, p.pos, p.uptimeMs);
      }
      this.observe(p.id, p.pos);
    }
    if (points.size === 2) {
      this.rebase(points);
    } else if (points.size >= 3 && points.size <= 4 && this.tapEligible) {
      this._phase = MultiPhase.Three;
    } else {
      this._phase = MultiPhase.Ended;
    }
  }

  get phase(): MultiPhase {
    return this._phase;
  }

  get visiblePhase(): MultiPhase {
    return this.remaining !== null ? MultiPhase.Suspended : this._phase;
  }

  observe(id: number, pos: Offset): void {
    if (!this.tapEligible) {
      return;
    }
    const i = this.tapOrigins.indexOfId(id);
    if (i < 0 || pos.minus(this.tapOrigins.get(i).pos).getDistance() >= this.slop) {
      this.tapEligible = false;
    }
  }

  private rebase(points: TouchPointBuffer): void {
    this.a0 = points.get(0).snapshot();
    this.b0 = points.get(1).snapshot();
    this.startCenter = this.a0.pos.plus(this.b0.pos).times(0.5);
    this.span0 = this.a0.pos.minus(this.b0.pos).getDistance();
    this.prevCenter = this.startCenter;
    this.prevSpan = this.span0;
    this.pinchCandidate = false;
    this.motion.reset(this.startCenter, this.a0.uptimeMs);
    this.remaining = null;
  }

  update(points: TouchPointBuffer, allowRemote: boolean = true, zoom: number = 1): void {
    if (this._phase === MultiPhase.Ended) {
      return;
    }
    const now = points.get(0).uptimeMs;
    if (!allowRemote) {
      this.remoteAllowed = false;
    }
    const count = points.size;
    if (count > 4 || (count >= 3 && this._phase !== MultiPhase.Three)) {
      if (
        count < 3 ||
        count > 4 ||
        this._phase !== MultiPhase.Pending ||
        this.remaining !== null ||
        now - this.downMs > this.threeTapMs ||
        points.indexOfId(this.a0.id) < 0 ||
        points.indexOfId(this.b0.id) < 0
      ) {
        this._phase = MultiPhase.Ended;
        return;
      }
      for (let i = 0; i < count; i++) {
        const p = points.get(i);
        if (this.tapOrigins.indexOfId(p.id) < 0) {
          this.tapOrigins.add(p.id, p.pos, p.uptimeMs);
        }
      }
      this._phase = MultiPhase.Three;
    } else if (this._phase === MultiPhase.Three && count === 4 && this.previousCount === 3) {
      let missingOrigin = false;
      for (let i = 0; i < this.tapOrigins.size; i++) {
        if (points.indexOfId(this.tapOrigins.get(i).id) < 0) {
          missingOrigin = true;
          break;
        }
      }
      if (
        this.tapOrigins.size !== 3 ||
        this.remaining !== null ||
        now - this.downMs > this.threeTapMs ||
        missingOrigin
      ) {
        this._phase = MultiPhase.Ended;
        return;
      }
      for (let i = 0; i < count; i++) {
        const p = points.get(i);
        if (this.tapOrigins.indexOfId(p.id) < 0) {
          this.tapOrigins.add(p.id, p.pos, p.uptimeMs);
        }
      }
    } else if (count > this.previousCount) {
      this.tapEligible = false;
    }
    this.previousCount = count;
    for (let i = 0; i < count; i++) {
      this.observe(points.get(i).id, points.get(i).pos);
    }
    if (this._phase === MultiPhase.Three) {
      if (!this.tapEligible) {
        this._phase = MultiPhase.Ended;
      }
      return;
    }
    const survivor = this.remaining;
    if (count === 1) {
      const p = points.get(0);
      if (survivor === null) {
        this.remaining = p.snapshot();
      } else if (survivor.id !== p.id) {
        this._phase = MultiPhase.Ended;
      } else if (
        this._phase === MultiPhase.Pinch &&
        this.policy.allowPinchToSinglePanHandoff &&
        zoom > 1.02 &&
        p.pos.minus(survivor.pos).getDistance() > this.touchSlop
      ) {
        // Consume the dead zone. Future deltas start at the crossing, never at the old centroid.
        this._phase = MultiPhase.Pan;
        this.remaining = null;
      }
      return;
    }
    if (this._phase === MultiPhase.Pan) {
      // Direct retained one finger across a pinch. Adding a finger returns to the same
      // pinch, not a fresh scroll candidate, even after local panning.
      this._phase = MultiPhase.Pinch;
      this.hadPinch = true;
      this.rebase(points);
      return;
    }
    if (survivor !== null) {
      if (now - survivor.uptimeMs > 160 || points.indexOfId(survivor.id) < 0) {
        this._phase = MultiPhase.Ended;
        return;
      }
      this.scroll.stop();
      this.rebase(points);
      return;
    }
    const a = points.get(0).id === this.a0.id ? points.get(0) : points.get(1);
    const b = points.get(0).id === this.a0.id ? points.get(1) : points.get(0);
    if (a.id !== this.a0.id || b.id !== this.b0.id) {
      this.tapEligible = false;
      this.scroll.stop();
      this.rebase(points);
      return;
    }
    const center = a.pos.plus(b.pos).times(0.5);
    const span = a.pos.minus(b.pos).getDistance();
    const velocity = this.motion.sample(center, now);
    const u = a.pos.minus(this.a0.pos);
    const v = b.pos.minus(this.b0.pos);
    const mid = u.plus(v).times(0.5);
    const m = mid.getDistance();
    const s = Math.abs(span - this.span0);
    const dot = u.x * v.x + u.y * v.y;
    if (this._phase === MultiPhase.Pending) {
      const shared = m === 0 ? 0 : Math.min(u.x * mid.x + u.y * mid.y, v.x * mid.x + v.y * mid.y) / m;
      const pinch = s >= this.pinchThreshold && s >= 0.85 * m;
      if (m >= this.slop && dot > 0 && shared >= 0.5 * this.slop && s < 1.25 * m) {
        this._phase = MultiPhase.Scroll;
        this.scrollStartMs = now;
        this.scroll.lock(mid);
        if (this.remoteAllowed) {
          this.callbacks.onScrollStart(this.policy.anchorCursorOnScrollStart ? this.startCenter : null);
        }
      } else if (pinch && (this.pinchCandidate || Math.min(u.getDistance(), v.getDistance()) >= 0.5 * this.slop || s >= 2 * this.slop)) {
        this._phase = MultiPhase.Pinch;
        this.hadPinch = true;
      }
      this.pinchCandidate = pinch;
    } else if (
      this._phase === MultiPhase.Scroll &&
      now - this.scrollStartMs <= 180 &&
      this.scroll.emitted < 120 &&
      dot < 0 &&
      s >= Math.max(18 * this.density, this.pinchThreshold)
    ) {
      // dot < 0 has exactly the sign of cos(theta). Re-anchor without applying the spread twice.
      this.scroll.stop();
      this._phase = MultiPhase.Pinch;
      this.hadPinch = true;
      this.prevCenter = center;
      this.prevSpan = span;
      return;
    }
    if (this._phase === MultiPhase.Scroll) {
      if (this.remoteAllowed) {
        this.scroll.feed(center.minus(this.prevCenter), velocity, now);
      } else {
        this.callbacks.onLocalPinchPan(center, this.prevCenter, span, span, false);
      }
    } else if (this._phase === MultiPhase.Pinch) {
      this.callbacks.onLocalPinchPan(center, this.prevCenter, span, this.prevSpan, this.policy.recenterCursorOnPinch);
    }
    this.prevCenter = center;
    this.prevSpan = span;
  }

  finish(upMs: number): void {
    switch (this._phase) {
      case MultiPhase.Pending:
        if (this.remoteAllowed && this.tapEligible && upMs - this.tapDownMs <= this.twoTapMs) {
          this.callbacks.onTwoFingerTap(this.policy.rightClickAtCentroid ? this.startCenter : null);
        }
        break;
      case MultiPhase.Three:
        if (this.remoteAllowed && this.tapEligible && upMs - this.tapDownMs <= this.threeTapMs) {
          this.callbacks.onThreeFingerHaptic();
          this.callbacks.onToggleKeyboard();
        }
        break;
      case MultiPhase.Scroll:
        if (this.remoteAllowed) {
          this.scroll.fling(upMs);
        }
        break;
      case MultiPhase.Pinch:
        this.callbacks.onPinchEnded();
        break;
      case MultiPhase.Ended:
        if (this.hadPinch) {
          this.callbacks.onPinchEnded();
        }
        break;
      default:
        break;
    }
  }
}

export enum PadGesture {
  Pending = 'Pending',
  TrackpadMove = 'TrackpadMove',
  TapDragArmed = 'TapDragArmed',
  Dragging = 'Dragging',
  LongPressed = 'LongPressed',
  TwoPending = 'TwoPending',
  TwoPinchLocal = 'TwoPinchLocal',
  TwoScroll = 'TwoScroll',
  ThreePending = 'ThreePending',
  Done = 'Done',
}

export enum DirectGesture {
  Pending = 'Pending',
  Pan = 'Pan',
  Drag = 'Drag',
  Hold = 'Hold',
  TwoPending = 'TwoPending',
  TwoPinch = 'TwoPinch',
  TwoScroll = 'TwoScroll',
  Three = 'Three',
  Done = 'Done',
}

export interface TrackpadCallbacks extends TwoFingerCallbacks {
  confirmedTapUp(nx: number, ny: number): void;
  currentCursor(): [number, number];
  sendMouseMove(nx: number, ny: number): void;
  sendMouseButton(button: number, down: boolean): void;
  applyTrackpadDelta(dx: number, dy: number, dtMs: number, forceSend: boolean): void;
  onTapHaptic?: () => void;
  onTapDragArmedHaptic(): void;
  onLongPressRightBuzz(): void;
  onLongPressArmed?: () => void;
  onLongPressCleared?: () => void;
  onRightClickHaptic(): void;
  onRippleAtCursor(isRight: boolean): void;
  onReleaseModifiers(): void;
  schedulePendingTapFlush(token: number, delayMs: number): void;
  cancelPendingTapFlush(): void;
}

export interface TrackpadGestureControllerOptions {
  touchSlop: number;
  dragMicroSlopPx: number;
  doubleTapMaxDistPx: number;
  pinchSlopPx?: number;
  callbacks: TrackpadCallbacks;
  densityScale?: number;
  longPressTimeoutMs?: number;
  doubleTapWindowMs?: number;
  doubleTapLiftMaxMs?: number;
  twoFingerTapMaxMs?: number;
  threeFingerTapMaxMs?: number;
}

interface PendingTap {
  readonly token: number;
  readonly upMs: number;
  readonly upPos: Offset;
  readonly cursorX: number;
  readonly cursorY: number;
}

/**
 * Pure laptop Precision Touchpad state machine:
 * - Single tap is held back for doubleTapWindowMs so a quick second tap-and-hold starts a clean
 *   single-button drag without sending WM_LBUTTONDBLCLK (no accidental title-bar maximize / file open).
 * - Second tap lifted quickly without moving past dragMicroSlopPx completes a clean double-click on lift.
 * - Single-finger long-press (longPressTimeoutMs) is strictly right-click on lift (never drag).
 * - Two-finger tap is also right-click. No cursor fling on lift.
 * - Two-finger parallel drag always scrolls naturally (vertical & horizontal) with gentle fling inertia.
 * - Two-finger pinch zooms & pans the canvas.
 * - Three-finger tap toggles the keyboard bar.
 */
export class TrackpadGestureController {
  private readonly touchSlop: number;
  private readonly dragMicroSlopPx: number;
  private readonly doubleTapMaxDistPx: number;
  private readonly pinchSlopPx: number;
  private readonly callbacks: TrackpadCallbacks;
  private readonly twoFingerCallbacks: ResolvedTwoFingerCallbacks;
  private readonly densityScale: number;
  private readonly longPressTimeoutMs: number;
  private readonly doubleTapWindowMs: number;
  private readonly doubleTapLiftMaxMs: number;
  private readonly twoFingerTapMaxMs: number;
  private readonly threeFingerTapMaxMs: number;

  private nextTapToken: number = 0;
  private pendingTap: PendingTap | null = null;

  private _mode: PadGesture = PadGesture.Done;
  private _leftButtonDown: boolean = false;

  private startPos: Offset = Offset.Zero;
  private downTime: number = 0;
  private lastEventMs: number = 0;
  private prevSinglePos: Offset = Offset.Zero;
  private prevMoveMs: number = 0;

  private firstId: number = 0;
  private firstTravel: number = 0;
  private suppressTap: boolean = false;
  private multi: TwoFingerArbitrator | null = null;

  constructor(options: TrackpadGestureControllerOptions) {
    this.touchSlop = options.touchSlop;
    this.dragMicroSlopPx = options.dragMicroSlopPx;
    this.doubleTapMaxDistPx = options.doubleTapMaxDistPx;
    this.pinchSlopPx = options.pinchSlopPx !== undefined ? options.pinchSlopPx : 0;
    this.callbacks = options.callbacks;
    this.densityScale = options.densityScale !== undefined ? options.densityScale : 1.0;
    this.longPressTimeoutMs = options.longPressTimeoutMs !== undefined ? options.longPressTimeoutMs : GESTURE_LONG_PRESS_MS;
    this.doubleTapWindowMs = options.doubleTapWindowMs !== undefined ? options.doubleTapWindowMs : TRACKPAD_DOUBLE_TAP_WINDOW_MS;
    this.doubleTapLiftMaxMs = options.doubleTapLiftMaxMs !== undefined ? options.doubleTapLiftMaxMs : TRACKPAD_DOUBLE_TAP_LIFT_MAX_MS;
    this.twoFingerTapMaxMs = options.twoFingerTapMaxMs !== undefined ? options.twoFingerTapMaxMs : TWO_FINGER_TAP_MAX_MS;
    this.threeFingerTapMaxMs = options.threeFingerTapMaxMs !== undefined ? options.threeFingerTapMaxMs : THREE_FINGER_TAP_MAX_MS;

    const cb = this.callbacks;
    this.twoFingerCallbacks = {
      onLocalPinchPan: (centroid: Offset, prevCentroid: Offset, span: number, prevSpan: number, recenterCursor: boolean): void => {
        cb.onLocalPinchPan(centroid, prevCentroid, span, prevSpan, recenterCursor);
      },
      onPinchEnded: (): void => {
        if (cb.onPinchEnded !== undefined) {
          cb.onPinchEnded();
        }
      },
      sendWheel: (delta: number, horizontal: boolean): void => {
        cb.sendWheel(delta, horizontal);
      },
      onTwoFingerScrollFling: (velocity: number, horizontal: boolean, carry: WheelCarry): void => {
        if (cb.onTwoFingerScrollFling !== undefined) {
          cb.onTwoFingerScrollFling(velocity, horizontal, carry);
        }
      },
      onScrollStart: (anchor: Offset | null): void => {
        if (cb.onScrollStart !== undefined) {
          cb.onScrollStart(anchor);
        }
      },
      onTwoFingerTap: (anchor: Offset | null): void => {
        if (cb.onTwoFingerTap !== undefined) {
          cb.onTwoFingerTap(anchor);
          return;
        }
        cb.onRightClickHaptic();
        const cursor = cb.currentCursor();
        cb.onRippleAtCursor(true);
        cb.sendMouseMove(cursor[0], cursor[1]);
        cb.sendMouseButton(1, true);
        cb.sendMouseButton(1, false);
        cb.onReleaseModifiers();
      },
      onThreeFingerHaptic: (): void => {
        cb.onThreeFingerHaptic();
      },
      onToggleKeyboard: (): void => {
        cb.onToggleKeyboard();
      },
    };
  }

  get mode(): PadGesture {
    return this._mode;
  }

  get leftButtonDown(): boolean {
    return this._leftButtonDown;
  }

  hasPendingTap(): boolean {
    return this.pendingTap !== null;
  }

  /** Remaining ms until single-finger long-press fires, or null if no timer applies. */
  longPressRemainingMs(nowMs: number): number | null {
    if (this._mode !== PadGesture.Pending) {
      return null;
    }
    return Math.max(this.longPressTimeoutMs - (nowMs - this.downTime), 0);
  }

  flushPendingTap(): void {
    const tap = this.pendingTap;
    if (tap === null) {
      return;
    }
    this.pendingTap = null;
    this.callbacks.cancelPendingTapFlush();
    if (this.callbacks.onTapHaptic !== undefined) {
      this.callbacks.onTapHaptic();
    }
    this.callbacks.onRippleAtCursor(false);
    this.callbacks.sendMouseMove(tap.cursorX, tap.cursorY);
    this.callbacks.sendMouseButton(0, true);
    this.callbacks.confirmedTapUp(tap.cursorX, tap.cursorY);
    this.callbacks.onReleaseModifiers();
  }

  cancelPendingTap(): void {
    if (this.pendingTap !== null) {
      this.pendingTap = null;
      this.callbacks.cancelPendingTapFlush();
    }
  }

  /** Cancels the active gesture (e.g. TouchType.Cancel) without confirming tap or starting fling/inertia. */
  cancelActiveGesture(): void {
    this.clearLongPressIfArmed();
    this.releaseLeftIfHeld();
    this.multi = null;
    this._mode = PadGesture.Done;
  }

  onPendingTapTimeout(token: number): void {
    if (this.pendingTap !== null && this.pendingTap.token === token) {
      this.flushPendingTap();
    }
  }

  onFirstDown(pos: Offset, nowMs: number, id: number = 0): void {
    this.startPos = pos;
    this.downTime = nowMs;
    this.lastEventMs = nowMs;
    this.prevSinglePos = pos;
    this.prevMoveMs = nowMs;
    this._leftButtonDown = false;
    this.firstId = id;
    this.firstTravel = 0;
    this.multi = null;
    this.suppressTap = this.callbacks.onCancelScrollFling !== undefined ? this.callbacks.onCancelScrollFling() : false;
    if (this.suppressTap) {
      this.cancelPendingTap();
    }

    const tap = this.pendingTap;
    if (tap !== null) {
      const withinTime = nowMs - tap.upMs <= this.doubleTapWindowMs;
      const withinDist = pos.minus(tap.upPos).getDistance() <= this.doubleTapMaxDistPx;
      if (withinTime && withinDist) {
        this.pendingTap = null;
        this.callbacks.cancelPendingTapFlush();
        const cursor = this.callbacks.currentCursor();
        this.callbacks.sendMouseMove(cursor[0], cursor[1]);
        this.callbacks.sendMouseButton(0, true);
        this._leftButtonDown = true;
        this.callbacks.onTapDragArmedHaptic();
        this._mode = PadGesture.TapDragArmed;
        return;
      } else {
        this.flushPendingTap();
      }
    }
    this._mode = PadGesture.Pending;
  }

  onLongPressTimeout(): void {
    if (this._mode !== PadGesture.Pending) {
      return;
    }
    this._mode = PadGesture.LongPressed;
    this.callbacks.onLongPressRightBuzz();
    if (this.callbacks.onLongPressArmed !== undefined) {
      this.callbacks.onLongPressArmed();
    }
  }

  onFingerLift(pointOrId: TouchPoint | number, pos?: Offset): void {
    const id = pointOrId instanceof TouchPoint ? pointOrId.id : pointOrId;
    const p = pointOrId instanceof TouchPoint ? pointOrId.pos : (pos !== undefined ? pos : Offset.Zero);
    if (id === this.firstId) {
      this.firstTravel = Math.max(this.firstTravel, p.minus(this.startPos).getDistance());
    }
    if (this.multi !== null) {
      this.multi.observe(id, p);
    }
  }

  onTouchPoints(pressed: TouchPointBuffer | ReadonlyArray<TouchPoint>, nowMs: number): boolean {
    const buffer = pressed instanceof TouchPointBuffer ? pressed : listToBuffer(pressed);
    const eventDtMs = clampNumber(nowMs - this.lastEventMs, 4, 32);
    this.lastEventMs = nowMs;
    if (buffer.size === 0) {
      this.finishOnAllUp(nowMs);
      return true;
    }
    if (buffer.size > 1 || this.multi !== null) {
      this.clearLongPressIfArmed();
      this.releaseLeftIfHeld();
      const active = this.multi;
      let gesture: TwoFingerArbitrator;
      if (active === null) {
        gesture = new TwoFingerArbitrator(
          TwoFingerPolicy.Trackpad,
          this.twoFingerCallbacks,
          this.touchSlop,
          this.densityScale,
          this.pinchSlopPx,
          this.twoFingerTapMaxMs,
          this.threeFingerTapMaxMs,
          new TouchPoint(this.firstId, this.startPos, this.downTime),
          this.firstTravel,
          !this.suppressTap && this._mode === PadGesture.Pending && nowMs - this.downTime <= this.twoFingerTapMaxMs,
          buffer,
        );
        this.multi = gesture;
      } else {
        active.update(buffer);
        gesture = active;
      }
      switch (gesture.visiblePhase) {
        case MultiPhase.Pending:
          this._mode = PadGesture.TwoPending;
          break;
        case MultiPhase.Scroll:
          this._mode = PadGesture.TwoScroll;
          break;
        case MultiPhase.Pinch:
          this._mode = PadGesture.TwoPinchLocal;
          break;
        case MultiPhase.Three:
          this._mode = PadGesture.ThreePending;
          break;
        default:
          this._mode = PadGesture.Done;
          break;
      }
      return false;
    }

    const pos = buffer.get(0).pos;
    this.firstTravel = Math.max(this.firstTravel, pos.minus(this.startPos).getDistance());
    switch (this._mode) {
      case PadGesture.Pending:
        if (pos.minus(this.startPos).getDistance() > this.touchSlop) {
          this._mode = PadGesture.TrackpadMove;
          this.prevSinglePos = pos;
          this.prevMoveMs = nowMs;
          this.callbacks.applyTrackpadDelta(
            pos.x - this.startPos.x,
            pos.y - this.startPos.y,
            eventDtMs,
            false,
          );
        }
        break;
      case PadGesture.TrackpadMove: {
        const dx = pos.x - this.prevSinglePos.x;
        const dy = pos.y - this.prevSinglePos.y;
        const dt = Math.max(nowMs - this.prevMoveMs, 1);
        this.prevSinglePos = pos;
        this.prevMoveMs = nowMs;
        this.callbacks.applyTrackpadDelta(dx, dy, dt, false);
        break;
      }
      case PadGesture.TapDragArmed:
        if (pos.minus(this.startPos).getDistance() > this.dragMicroSlopPx) {
          this._mode = PadGesture.Dragging;
          this.prevSinglePos = pos;
          this.prevMoveMs = nowMs;
          this.callbacks.applyTrackpadDelta(
            pos.x - this.startPos.x,
            pos.y - this.startPos.y,
            eventDtMs,
            true,
          );
        }
        break;
      case PadGesture.Dragging: {
        const dx = pos.x - this.prevSinglePos.x;
        const dy = pos.y - this.prevSinglePos.y;
        const dt = Math.max(nowMs - this.prevMoveMs, 1);
        this.prevSinglePos = pos;
        this.prevMoveMs = nowMs;
        this.callbacks.applyTrackpadDelta(dx, dy, dt, false);
        break;
      }
      case PadGesture.LongPressed:
        if (pos.minus(this.startPos).getDistance() > this.touchSlop) {
          if (this.callbacks.onLongPressCleared !== undefined) {
            this.callbacks.onLongPressCleared();
          }
          this._mode = PadGesture.TrackpadMove;
          this.prevSinglePos = pos;
          this.prevMoveMs = nowMs;
          this.callbacks.applyTrackpadDelta(
            pos.x - this.startPos.x,
            pos.y - this.startPos.y,
            eventDtMs,
            false,
          );
        }
        break;
      default:
        break;
    }
    return false;
  }

  private finishOnAllUp(upMs: number): void {
    if (this.multi !== null) {
      this.multi.finish(upMs);
      this.multi = null;
    }
    switch (this._mode) {
      case PadGesture.Pending:
        if (!this.suppressTap && this.firstTravel <= this.touchSlop) {
          const cursor = this.callbacks.currentCursor();
          const token = ++this.nextTapToken;
          this.pendingTap = {
            token,
            upMs,
            upPos: this.startPos,
            cursorX: cursor[0],
            cursorY: cursor[1],
          };
          this.callbacks.schedulePendingTapFlush(token, this.doubleTapWindowMs);
        }
        break;
      case PadGesture.TrackpadMove: {
        const cursor = this.callbacks.currentCursor();
        this.callbacks.sendMouseMove(cursor[0], cursor[1]);
        break;
      }
      case PadGesture.TapDragArmed: {
        if (this._leftButtonDown) {
          this.callbacks.sendMouseButton(0, false);
          this._leftButtonDown = false;
        }
        const dt = upMs - this.downTime;
        if (dt >= 0 && dt <= this.doubleTapLiftMaxMs && this.firstTravel <= this.dragMicroSlopPx) {
          const cursor = this.callbacks.currentCursor();
          this.callbacks.onRippleAtCursor(false);
          this.callbacks.sendMouseMove(cursor[0], cursor[1]);
          this.callbacks.sendMouseButton(0, true);
          this.callbacks.sendMouseButton(0, false);
        }
        this.callbacks.onReleaseModifiers();
        break;
      }
      case PadGesture.Dragging:
        if (this._leftButtonDown) {
          const cursor = this.callbacks.currentCursor();
          this.callbacks.sendMouseMove(cursor[0], cursor[1]);
          this.callbacks.sendMouseButton(0, false);
          this._leftButtonDown = false;
          this.callbacks.onReleaseModifiers();
        }
        break;
      case PadGesture.LongPressed: {
        if (this.callbacks.onLongPressCleared !== undefined) {
          this.callbacks.onLongPressCleared();
        }
        const cursor = this.callbacks.currentCursor();
        this.callbacks.onRippleAtCursor(true);
        this.callbacks.sendMouseMove(cursor[0], cursor[1]);
        this.callbacks.sendMouseButton(1, true);
        this.callbacks.sendMouseButton(1, false);
        this.callbacks.onReleaseModifiers();
        break;
      }
      default:
        break;
    }
    this._mode = PadGesture.Done;
  }

  /** Called from `finally` if the gesture coroutine is cancelled mid-gesture. */
  onGestureFinally(): void {
    this.cancelActiveGesture();
  }

  private clearLongPressIfArmed(): void {
    if (this._mode === PadGesture.LongPressed && this.callbacks.onLongPressCleared !== undefined) {
      this.callbacks.onLongPressCleared();
    }
  }

  private releaseLeftIfHeld(): void {
    if (this._leftButtonDown) {
      this.callbacks.sendMouseButton(0, false);
      this._leftButtonDown = false;
      this.callbacks.onReleaseModifiers();
    }
  }
}

export interface DirectCallbacks extends TwoFingerCallbacks {
  confirmedTapUp(pos: Offset): void;
  onMouseTo(pos: Offset): void;
  sendMouseButton(button: number, down: boolean): void;
  onLocalPan?: (dx: number, dy: number) => void;
  zoomScale?: () => number;
  onPanFling?: (velocity: Offset) => void;
  onHoldArmed?: (pos: Offset) => void;
  onHoldCleared?: () => void;
  onTapHaptic?: () => void;
  onDragHaptic?: () => void;
  onDragStarted(pos: Offset): void;
  onDragMoved(pos: Offset): void;
  onDragEnded(): void;
  onHoldBuzz(): void;
  onRipple(pos: Offset, isRight: boolean): void;
  onReleaseModifiers(): void;
}

export interface DirectGestureControllerOptions {
  touchSlop: number;
  pinchSlopPx?: number;
  callbacks: DirectCallbacks;
  densityScale?: number;
  holdDragSlopPx?: number;
  longPressTimeoutMs?: number;
  doubleTapWindowMs?: number;
  doubleTapMaxDistPx?: number;
  twoFingerTapMaxMs?: number;
  threeFingerTapMaxMs?: number;
}

/**
 * Unified Direct Touch state machine (consistent across all zoom levels):
 * - 1-finger tap: immediate left-click at finger position (0ms delay; rapid taps = native double-click).
 * - 1-finger direct swipe (move > touchSlop before hold): pans the local canvas (no accidental drags;
 *   at 1.0x zoom it is a no-op so it never mutates remote desktop items).
 * - 1-finger hold (longPressTimeoutMs, 300ms) -> Armed (`Hold`):
 *   - Lift within holdDragSlopPx (10dp deadzone): right-click at press point.
 *   - Drag past holdDragSlopPx (10dp): left-button drag / text selection anchored at the original
 *     press point, with edge auto-pan and lift releasing left button.
 * - 2-finger tap: right-click at midpoint.
 * - 2-finger parallel drag: natural scroll (vertical & horizontal) with gentle fling inertia.
 * - 2-finger pinch: zoom & pan canvas.
 * - 3-finger tap: toggle keyboard bar.
 */
export class DirectGestureController {
  private readonly touchSlop: number;
  private readonly pinchSlopPx: number;
  private readonly callbacks: DirectCallbacks;
  private readonly twoFingerCallbacks: ResolvedTwoFingerCallbacks;
  private readonly densityScale: number;
  private readonly holdDragSlopPx: number;
  private readonly longPressTimeoutMs: number;
  private readonly doubleTapWindowMs: number;
  private readonly doubleTapMaxDistPx: number;
  private readonly twoFingerTapMaxMs: number;
  private readonly threeFingerTapMaxMs: number;

  private _mode: DirectGesture = DirectGesture.Done;
  private _leftButtonDown: boolean = false;

  private startPos: Offset = Offset.Zero;
  private tapTargetPos: Offset = Offset.Zero;
  private prevSinglePos: Offset = Offset.Zero;
  private downMs: number = 0;
  private lastDragPos: Offset = Offset.Zero;
  private lastTapAnchorPos: Offset | null = null;
  private lastTapUpMs: number = 0;
  private isMultiTapCandidate: boolean = false;
  private firstId: number = 0;
  private firstTravel: number = 0;
  private multi: TwoFingerArbitrator | null = null;
  private remoteAllowed: boolean = true;
  private suppressTap: boolean = false;
  private readonly panMotion: MotionWindow = new MotionWindow();
  private panVelocity: Offset = Offset.Zero;
  private lastPanMs: number = 0;

  constructor(options: DirectGestureControllerOptions) {
    this.touchSlop = options.touchSlop;
    this.pinchSlopPx = options.pinchSlopPx !== undefined ? options.pinchSlopPx : 0;
    this.callbacks = options.callbacks;
    this.densityScale = options.densityScale !== undefined ? options.densityScale : 1.0;
    this.holdDragSlopPx = options.holdDragSlopPx !== undefined
      ? options.holdDragSlopPx
      : DIRECT_HOLD_DRAG_SLOP_DP * this.densityScale;
    this.longPressTimeoutMs = options.longPressTimeoutMs !== undefined
      ? options.longPressTimeoutMs
      : DIRECT_LONG_PRESS_MS;
    this.doubleTapWindowMs = options.doubleTapWindowMs !== undefined
      ? options.doubleTapWindowMs
      : DIRECT_DOUBLE_TAP_WINDOW_MS;
    this.doubleTapMaxDistPx = options.doubleTapMaxDistPx !== undefined
      ? options.doubleTapMaxDistPx
      : DIRECT_DOUBLE_TAP_MAX_DIST_DP * Math.max(this.densityScale, 1);
    this.twoFingerTapMaxMs = options.twoFingerTapMaxMs !== undefined
      ? options.twoFingerTapMaxMs
      : TWO_FINGER_TAP_MAX_MS;
    this.threeFingerTapMaxMs = options.threeFingerTapMaxMs !== undefined
      ? options.threeFingerTapMaxMs
      : THREE_FINGER_TAP_MAX_MS;

    const cb = this.callbacks;
    this.twoFingerCallbacks = {
      onLocalPinchPan: (centroid: Offset, prevCentroid: Offset, span: number, prevSpan: number, recenterCursor: boolean): void => {
        cb.onLocalPinchPan(centroid, prevCentroid, span, prevSpan, recenterCursor);
      },
      onPinchEnded: (): void => {
        if (cb.onPinchEnded !== undefined) {
          cb.onPinchEnded();
        }
      },
      sendWheel: (delta: number, horizontal: boolean): void => {
        cb.sendWheel(delta, horizontal);
      },
      onTwoFingerScrollFling: (velocity: number, horizontal: boolean, carry: WheelCarry): void => {
        if (cb.onTwoFingerScrollFling !== undefined) {
          cb.onTwoFingerScrollFling(velocity, horizontal, carry);
        }
      },
      onScrollStart: (anchor: Offset | null): void => {
        if (cb.onScrollStart !== undefined) {
          cb.onScrollStart(anchor);
          return;
        }
        if (anchor === null) {
          throw new Error('anchor required for Direct onScrollStart');
        }
        cb.onMouseTo(anchor);
      },
      onTwoFingerTap: (anchor: Offset | null): void => {
        if (cb.onTwoFingerTap !== undefined) {
          cb.onTwoFingerTap(anchor);
          return;
        }
        if (anchor === null) {
          throw new Error('anchor required for Direct onTwoFingerTap');
        }
        cb.onHoldBuzz();
        cb.onRipple(anchor, true);
        cb.onMouseTo(anchor);
        cb.sendMouseButton(1, true);
        cb.sendMouseButton(1, false);
        cb.onReleaseModifiers();
      },
      onThreeFingerHaptic: (): void => {
        cb.onThreeFingerHaptic();
      },
      onToggleKeyboard: (): void => {
        cb.onToggleKeyboard();
      },
    };
  }

  get mode(): DirectGesture {
    return this._mode;
  }

  get leftButtonDown(): boolean {
    return this._leftButtonDown;
  }

  longPressRemainingMs(nowMs: number): number | null {
    if (!this.remoteAllowed || this._mode !== DirectGesture.Pending) {
      return null;
    }
    return Math.max(this.longPressTimeoutMs - (nowMs - this.downMs), 0);
  }

  cancelPendingTap(): void {
    this.lastTapAnchorPos = null;
    this.isMultiTapCandidate = false;
  }

  /** Cancels the active gesture (e.g. TouchType.Cancel) without confirming tap or starting fling/inertia. */
  cancelActiveGesture(): void {
    const aborted = this._mode !== DirectGesture.Done;
    this.clearHoldIfArmed();
    this.releaseDragIfHeld();
    this.multi = null;
    this.isMultiTapCandidate = false;
    this.panVelocity = Offset.Zero;
    if (aborted) {
      this.lastTapAnchorPos = null;
    }
    this._mode = DirectGesture.Done;
  }

  onFirstDown(pos: Offset, nowMs: number, id: number = 0, onVideo: boolean = true): void {
    this.startPos = pos;
    this.prevSinglePos = pos;
    this.downMs = nowMs;
    this.lastDragPos = pos;
    this._leftButtonDown = false;
    this.firstId = id;
    this.firstTravel = 0;
    this.multi = null;
    this.panMotion.reset(pos, nowMs);
    this.panVelocity = Offset.Zero;
    this.remoteAllowed = onVideo;
    const braking = this.callbacks.onCancelScrollFling !== undefined ? this.callbacks.onCancelScrollFling() : false;
    this.suppressTap = braking || !onVideo;
    if (this.suppressTap) {
      this.lastTapAnchorPos = null;
    }

    const anchor = this.lastTapAnchorPos;
    if (
      anchor !== null &&
      nowMs >= this.lastTapUpMs &&
      nowMs - this.lastTapUpMs <= this.doubleTapWindowMs &&
      pos.minus(anchor).getDistance() <= this.doubleTapMaxDistPx
    ) {
      this.tapTargetPos = anchor;
      this.isMultiTapCandidate = true;
    } else {
      this.tapTargetPos = pos;
      this.isMultiTapCandidate = false;
      this.lastTapAnchorPos = null;
    }
    this._mode = DirectGesture.Pending;
  }

  onLongPressTimeout(): void {
    if (!this.remoteAllowed || this._mode !== DirectGesture.Pending) {
      return;
    }
    this._mode = DirectGesture.Hold;
    this.isMultiTapCandidate = false;
    this.lastTapAnchorPos = null;
    this.callbacks.onHoldBuzz();
    if (this.callbacks.onHoldArmed !== undefined) {
      this.callbacks.onHoldArmed(this.startPos);
    }
  }

  onFingerLift(pointOrId: TouchPoint | number, pos?: Offset): void {
    const id = pointOrId instanceof TouchPoint ? pointOrId.id : pointOrId;
    const p = pointOrId instanceof TouchPoint ? pointOrId.pos : (pos !== undefined ? pos : Offset.Zero);
    if (this.multi !== null) {
      this.multi.observe(id, p);
    }
  }

  onTouchPoints(pressed: TouchPointBuffer | ReadonlyArray<TouchPoint>, nowMs: number, onVideo: boolean = true): boolean {
    const buffer = pressed instanceof TouchPointBuffer ? pressed : listToBuffer(pressed);
    if (buffer.size === 0) {
      this.finishOnAllUp(nowMs);
      return true;
    }

    if (!onVideo) {
      this.remoteAllowed = false;
    }
    if (buffer.size > 1 || (this.multi !== null && this._mode !== DirectGesture.Pan)) {
      this.clearHoldIfArmed();
      this.releaseDragIfHeld();
      this.isMultiTapCandidate = false;
      this.lastTapAnchorPos = null;
      const active = this.multi;
      let gesture: TwoFingerArbitrator;
      if (active === null) {
        gesture = new TwoFingerArbitrator(
          TwoFingerPolicy.Direct,
          this.twoFingerCallbacks,
          this.touchSlop,
          this.densityScale,
          this.pinchSlopPx,
          this.twoFingerTapMaxMs,
          this.threeFingerTapMaxMs,
          new TouchPoint(this.firstId, this.startPos, this.downMs),
          this.firstTravel,
          !this.suppressTap && this._mode === DirectGesture.Pending && nowMs - this.downMs <= this.twoFingerTapMaxMs,
          buffer,
          this.remoteAllowed,
        );
        this.multi = gesture;
      } else {
        const zoom = this.callbacks.zoomScale !== undefined ? this.callbacks.zoomScale() : 1;
        active.update(buffer, this.remoteAllowed, zoom);
        gesture = active;
      }
      switch (gesture.visiblePhase) {
        case MultiPhase.Pending:
          this._mode = DirectGesture.TwoPending;
          break;
        case MultiPhase.Scroll:
          this._mode = DirectGesture.TwoScroll;
          break;
        case MultiPhase.Pinch:
          this._mode = DirectGesture.TwoPinch;
          break;
        case MultiPhase.Three:
          this._mode = DirectGesture.Three;
          break;
        case MultiPhase.Pan:
          this.prevSinglePos = buffer.get(0).pos;
          this.panMotion.reset(this.prevSinglePos, nowMs);
          this.panVelocity = Offset.Zero;
          this._mode = DirectGesture.Pan;
          break;
        default:
          this._mode = DirectGesture.Done;
          break;
      }
      return false;
    }

    const pos = buffer.get(0).pos;
    this.firstTravel = Math.max(this.firstTravel, pos.minus(this.startPos).getDistance());
    if (this._mode === DirectGesture.Pending || this._mode === DirectGesture.Pan) {
      this.panVelocity = this.panMotion.sample(pos, nowMs);
      this.lastPanMs = nowMs;
    }
    switch (this._mode) {
      case DirectGesture.Pending: {
        const effectiveSlop = this.isMultiTapCandidate ? this.touchSlop * 1.75 : this.touchSlop;
        if (pos.minus(this.startPos).getDistance() > effectiveSlop) {
          this._mode = DirectGesture.Pan;
          this.isMultiTapCandidate = false;
          this.lastTapAnchorPos = null;
          this.prevSinglePos = pos;
          if (this.callbacks.onLocalPan !== undefined) {
            this.callbacks.onLocalPan(pos.x - this.startPos.x, pos.y - this.startPos.y);
          }
        }
        break;
      }
      case DirectGesture.Pan: {
        const dx = pos.x - this.prevSinglePos.x;
        const dy = pos.y - this.prevSinglePos.y;
        this.prevSinglePos = pos;
        if ((dx !== 0 || dy !== 0) && this.callbacks.onLocalPan !== undefined) {
          this.callbacks.onLocalPan(dx, dy);
        }
        break;
      }
      case DirectGesture.Hold:
        if (pos.minus(this.startPos).getDistance() >= this.holdDragSlopPx) {
          this._mode = DirectGesture.Drag;
          if (this.callbacks.onHoldCleared !== undefined) {
            this.callbacks.onHoldCleared();
          }
          this.callbacks.onMouseTo(this.startPos);
          this.callbacks.sendMouseButton(0, true);
          this._leftButtonDown = true;
          if (this.callbacks.onDragHaptic !== undefined) {
            this.callbacks.onDragHaptic();
          }
          this.lastDragPos = pos;
          this.callbacks.onMouseTo(pos);
          this.callbacks.onDragStarted(pos);
        }
        break;
      case DirectGesture.Drag:
        if (!pos.equals(this.lastDragPos)) {
          this.lastDragPos = pos;
          this.callbacks.onMouseTo(pos);
          this.callbacks.onDragMoved(pos);
        }
        break;
      default:
        break;
    }
    return false;
  }

  private finishOnAllUp(upMs: number): void {
    const fromPinch = this.multi !== null && this.multi.phase === MultiPhase.Pan;
    if (this.multi !== null) {
      this.multi.finish(upMs);
      this.multi = null;
    }
    switch (this._mode) {
      case DirectGesture.Pending:
        if (!this.suppressTap) {
          this.lastTapAnchorPos = this.tapTargetPos;
          this.lastTapUpMs = upMs;
          if (this.callbacks.onTapHaptic !== undefined) {
            this.callbacks.onTapHaptic();
          }
          this.callbacks.onRipple(this.tapTargetPos, false);
          this.callbacks.onMouseTo(this.tapTargetPos);
          this.callbacks.sendMouseButton(0, true);
          this.callbacks.confirmedTapUp(this.tapTargetPos);
          this.callbacks.onReleaseModifiers();
        }
        break;
      case DirectGesture.Pan: {
        this.lastTapAnchorPos = null;
        const zoom = this.callbacks.zoomScale !== undefined ? this.callbacks.zoomScale() : 1;
        if (fromPinch && zoom <= 1.04) {
          if (this.callbacks.onPinchEnded !== undefined) {
            this.callbacks.onPinchEnded();
          }
        } else if (
          zoom > 1.02 &&
          upMs - this.lastPanMs <= 60 &&
          this.panVelocity.getDistance() >= 100 * this.densityScale
        ) {
          if (this.callbacks.onPanFling !== undefined) {
            this.callbacks.onPanFling(this.panVelocity);
          }
        }
        break;
      }
      case DirectGesture.Drag:
        this.lastTapAnchorPos = null;
        if (this._leftButtonDown) {
          this.callbacks.onMouseTo(this.lastDragPos);
          this.callbacks.sendMouseButton(0, false);
          this._leftButtonDown = false;
          this.callbacks.onDragEnded();
          this.callbacks.onReleaseModifiers();
        }
        break;
      case DirectGesture.Hold:
        this.lastTapAnchorPos = null;
        if (this.callbacks.onHoldCleared !== undefined) {
          this.callbacks.onHoldCleared();
        }
        this.callbacks.onRipple(this.startPos, true);
        this.callbacks.onMouseTo(this.startPos);
        this.callbacks.sendMouseButton(1, true);
        this.callbacks.sendMouseButton(1, false);
        this.callbacks.onReleaseModifiers();
        break;
      default:
        break;
    }
    this.isMultiTapCandidate = false;
    this._mode = DirectGesture.Done;
  }

  onGestureFinally(): void {
    this.cancelActiveGesture();
  }

  private clearHoldIfArmed(): void {
    if (this._mode === DirectGesture.Hold && this.callbacks.onHoldCleared !== undefined) {
      this.callbacks.onHoldCleared();
    }
  }

  private releaseDragIfHeld(): void {
    if (this._leftButtonDown) {
      this.callbacks.sendMouseButton(0, false);
      this._leftButtonDown = false;
      this.callbacks.onDragEnded();
      this.callbacks.onReleaseModifiers();
    }
  }
}
