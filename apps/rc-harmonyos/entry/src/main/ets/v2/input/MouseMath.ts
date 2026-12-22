/**
 * Pure state machines and math for external Bluetooth / USB mouse input and
 * relative game-mouse capture policy.
 *
 * Host mouse button indices match `apps/remote-control/src/inject.rs`:
 * - 0: Left (primary)
 * - 1: Right (secondary)
 * - 2: Middle (tertiary)
 * - 3: X1 (back)
 * - 4: X2 (forward)
 */

function bitCount5(mask: number): number {
  let count = 0;
  for (let b = 0; b <= 4; b++) {
    if ((mask & (1 << b)) !== 0) {
      count++;
    }
  }
  return count;
}

function clampNumber(value: number, min: number, max: number): number {
  if (value < min) {
    return min;
  }
  if (value > max) {
    return max;
  }
  return value;
}

export class ExternalMouseButtons {
  static readonly HOST_LEFT: number = 0;
  static readonly HOST_RIGHT: number = 1;
  static readonly HOST_MIDDLE: number = 2;
  static readonly HOST_X1: number = 3;
  static readonly HOST_X2: number = 4;

  static readonly EMPTY_SET: ReadonlySet<number> = new Set<number>();

  private static readonly byMask: ReadonlyArray<ReadonlySet<number>> = ExternalMouseButtons.buildMaskTable();

  private static buildMaskTable(): ReadonlyArray<ReadonlySet<number>> {
    const table: ReadonlySet<number>[] = [];
    const total = 1 << (ExternalMouseButtons.HOST_X2 + 1);
    for (let mask = 0; mask < total; mask++) {
      if (mask === 0) {
        table.push(ExternalMouseButtons.EMPTY_SET);
      } else {
        const set: Set<number> = new Set<number>();
        for (let b = ExternalMouseButtons.HOST_LEFT; b <= ExternalMouseButtons.HOST_X2; b++) {
          if ((mask & (1 << b)) !== 0) {
            set.add(b);
          }
        }
        table.push(set);
      }
    }
    return table;
  }

  static forMask(mask: number): ReadonlySet<number> {
    return ExternalMouseButtons.byMask[mask];
  }

  static fromFlags(
    primary: boolean,
    secondary: boolean,
    tertiary: boolean,
    back: boolean,
    forward: boolean,
  ): ReadonlySet<number> {
    const mask =
      (primary ? 1 << ExternalMouseButtons.HOST_LEFT : 0) |
      (secondary ? 1 << ExternalMouseButtons.HOST_RIGHT : 0) |
      (tertiary ? 1 << ExternalMouseButtons.HOST_MIDDLE : 0) |
      (back ? 1 << ExternalMouseButtons.HOST_X1 : 0) |
      (forward ? 1 << ExternalMouseButtons.HOST_X2 : 0);
    return ExternalMouseButtons.forMask(mask);
  }
}

export class ExternalMouseState {
  private readonly backKeyDedupWindowMs: number;
  private heldMask: number = 0;
  private lastSecondaryOrBackMotionMs: number = -1e15;
  private lastForwardMotionMs: number = -1e15;
  private syntheticRightKeyDown: boolean = false;
  private syntheticForwardKeyDown: boolean = false;

  constructor(backKeyDedupWindowMs: number = 300) {
    this.backKeyDedupWindowMs = backKeyDedupWindowMs;
  }

  private get heldButtons(): ReadonlySet<number> {
    return ExternalMouseButtons.forMask(this.heldMask);
  }

  currentHeldButtons(): ReadonlySet<number> {
    return this.heldButtons;
  }

  recordSecondaryOrBackMotion(nowMs: number): void {
    this.lastSecondaryOrBackMotionMs = nowMs;
  }

  recordForwardMotion(nowMs: number): void {
    this.lastForwardMotionMs = nowMs;
  }

  private toMask(target: ReadonlySet<number>): number {
    let next = 0;
    for (let b = ExternalMouseButtons.HOST_LEFT; b <= ExternalMouseButtons.HOST_X2; b++) {
      if (target.has(b)) {
        next |= 1 << b;
      }
    }
    if (target.size !== bitCount5(next)) {
      throw new Error(`Unknown host mouse button in set of size ${target.size}`);
    }
    return next;
  }

  private syncButtons(
    target: ReadonlySet<number>,
    sendMouseButton: (button: number, down: boolean) => void,
  ): void {
    const next = this.toMask(target);
    const released = this.heldMask & ~next;
    const pressed = next & ~this.heldMask;
    for (let b = ExternalMouseButtons.HOST_LEFT; b <= ExternalMouseButtons.HOST_X2; b++) {
      if ((released & (1 << b)) !== 0) {
        sendMouseButton(b, false);
      }
    }
    for (let b = ExternalMouseButtons.HOST_LEFT; b <= ExternalMouseButtons.HOST_X2; b++) {
      if ((pressed & (1 << b)) !== 0) {
        sendMouseButton(b, true);
      }
    }
    this.heldMask = next;
  }

  onPress(
    buttons: ReadonlySet<number>,
    nowMs: number,
    sendMouseButton: (button: number, down: boolean) => void,
  ): void {
    if (buttons.has(ExternalMouseButtons.HOST_RIGHT) || buttons.has(ExternalMouseButtons.HOST_X1)) {
      this.lastSecondaryOrBackMotionMs = nowMs;
    }
    if (buttons.has(ExternalMouseButtons.HOST_X2)) {
      this.lastForwardMotionMs = nowMs;
    }
    const effective = buttons.size === 0
      ? ExternalMouseButtons.forMask(1 << ExternalMouseButtons.HOST_LEFT)
      : buttons;
    this.syncButtons(effective, sendMouseButton);
  }

  onMove(
    pressed: boolean,
    buttons: ReadonlySet<number>,
    nowMs: number,
    sendMouseButton: (button: number, down: boolean) => void,
  ): void {
    if (buttons.has(ExternalMouseButtons.HOST_RIGHT) || buttons.has(ExternalMouseButtons.HOST_X1)) {
      this.lastSecondaryOrBackMotionMs = nowMs;
    }
    if (buttons.has(ExternalMouseButtons.HOST_X2)) {
      this.lastForwardMotionMs = nowMs;
    }
    if (pressed) {
      if (buttons.size > 0 && this.toMask(buttons) !== this.heldMask) {
        this.syncButtons(buttons, sendMouseButton);
      }
    } else if (this.heldMask !== 0) {
      this.syncButtons(ExternalMouseButtons.EMPTY_SET, sendMouseButton);
    }
  }

  onRelease(
    stillPressed: boolean,
    buttons: ReadonlySet<number>,
    nowMs: number,
    sendMouseButton: (button: number, down: boolean) => void,
  ): void {
    if (
      this.heldButtons.has(ExternalMouseButtons.HOST_RIGHT) ||
      this.heldButtons.has(ExternalMouseButtons.HOST_X1) ||
      buttons.has(ExternalMouseButtons.HOST_RIGHT) ||
      buttons.has(ExternalMouseButtons.HOST_X1)
    ) {
      this.lastSecondaryOrBackMotionMs = nowMs;
    }
    if (this.heldButtons.has(ExternalMouseButtons.HOST_X2) || buttons.has(ExternalMouseButtons.HOST_X2)) {
      this.lastForwardMotionMs = nowMs;
    }
    const target = !stillPressed ? ExternalMouseButtons.EMPTY_SET : buttons;
    this.syncButtons(target, sendMouseButton);
  }

  handleMouseBackKey(
    isDown: boolean,
    isRepeat: boolean,
    nowMs: number,
    sendMouseButton: (button: number, down: boolean) => void,
  ): boolean {
    if (isDown) {
      if (isRepeat) {
        return true;
      }
      const delta = nowMs - this.lastSecondaryOrBackMotionMs;
      const recentMotion = delta >= 0 && delta <= this.backKeyDedupWindowMs;
      const alreadyHeld =
        this.heldButtons.has(ExternalMouseButtons.HOST_RIGHT) ||
        this.heldButtons.has(ExternalMouseButtons.HOST_X1);
      if (recentMotion || alreadyHeld) {
        return true;
      }
      if (!this.syntheticRightKeyDown) {
        this.syntheticRightKeyDown = true;
        sendMouseButton(ExternalMouseButtons.HOST_RIGHT, true);
      }
      return true;
    } else {
      if (this.syntheticRightKeyDown) {
        this.syntheticRightKeyDown = false;
        sendMouseButton(ExternalMouseButtons.HOST_RIGHT, false);
      }
      return true;
    }
  }

  handleMouseForwardKey(
    isDown: boolean,
    isRepeat: boolean,
    nowMs: number,
    sendMouseButton: (button: number, down: boolean) => void,
  ): boolean {
    if (isDown) {
      if (isRepeat) {
        return true;
      }
      const delta = nowMs - this.lastForwardMotionMs;
      const recentMotion = delta >= 0 && delta <= this.backKeyDedupWindowMs;
      const alreadyHeld = this.heldButtons.has(ExternalMouseButtons.HOST_X2);
      if (recentMotion || alreadyHeld) {
        return true;
      }
      if (!this.syntheticForwardKeyDown) {
        this.syntheticForwardKeyDown = true;
        sendMouseButton(ExternalMouseButtons.HOST_X2, true);
      }
      return true;
    } else {
      if (this.syntheticForwardKeyDown) {
        this.syntheticForwardKeyDown = false;
        sendMouseButton(ExternalMouseButtons.HOST_X2, false);
      }
      return true;
    }
  }

  releaseAll(sendMouseButton: (button: number, down: boolean) => void): void {
    if (this.heldMask !== 0) {
      this.syncButtons(ExternalMouseButtons.EMPTY_SET, sendMouseButton);
    }
    if (this.syntheticRightKeyDown) {
      this.syntheticRightKeyDown = false;
      sendMouseButton(ExternalMouseButtons.HOST_RIGHT, false);
    }
    if (this.syntheticForwardKeyDown) {
      this.syntheticForwardKeyDown = false;
      sendMouseButton(ExternalMouseButtons.HOST_X2, false);
    }
  }
}

/**
 * Accumulates fractional relative mouse counts across batches and splits
 * oversized batches at the wire protocol's signed 16-bit delta limit.
 */
export class MouseDeltas {
  private readonly send: (dx: number, dy: number) => void;
  private x: number = 0;
  private y: number = 0;

  constructor(send: (dx: number, dy: number) => void) {
    this.send = send;
  }

  reset(): void {
    this.x = 0;
    this.y = 0;
  }

  add(dx: number, dy: number): void {
    if (!Number.isFinite(dx) || !Number.isFinite(dy)) {
      return;
    }
    this.x += clampNumber(dx, -131072, 131068);
    this.y += clampNumber(dy, -131072, 131068);
    let ix = Math.trunc(this.x) | 0;
    let iy = Math.trunc(this.y) | 0;
    this.x -= ix;
    this.y -= iy;
    while (ix !== 0 || iy !== 0) {
      const a = clampNumber(ix, -32768, 32767) | 0;
      const b = clampNumber(iy, -32768, 32767) | 0;
      this.send(a, b);
      ix -= a;
      iy -= b;
    }
  }
}

export enum GameMouseCursor {
  SESSION = 'SESSION',
  NATIVE = 'NATIVE',
  HIDDEN = 'HIDDEN',
}

export function gameMouseCursor(
  armed: boolean,
  relative: boolean,
  absoluteFallback: boolean,
  shapeVisible: boolean,
  touchTrackpad: boolean = false,
  trackpadMoved: boolean = false,
): GameMouseCursor {
  if (armed) {
    return GameMouseCursor.HIDDEN;
  }
  if (touchTrackpad) {
    return shapeVisible || trackpadMoved ? GameMouseCursor.SESSION : GameMouseCursor.HIDDEN;
  }
  if (relative && absoluteFallback) {
    return GameMouseCursor.NATIVE;
  }
  if (relative || !shapeVisible) {
    return GameMouseCursor.HIDDEN;
  }
  return GameMouseCursor.SESSION;
}

export enum CaptureNotice {
  GRANT = 'GRANT',
  REJECT = 'REJECT',
  LOSS = 'LOSS',
  IGNORE = 'IGNORE',
}

export function captureNotice(
  hasCapture: boolean,
  validTarget: boolean,
  previouslyGranted: boolean,
): CaptureNotice {
  if (hasCapture && validTarget) {
    return CaptureNotice.GRANT;
  }
  if (hasCapture) {
    return CaptureNotice.REJECT;
  }
  if (previouslyGranted) {
    return CaptureNotice.LOSS;
  }
  return CaptureNotice.IGNORE;
}

export enum AutoGameMouseAction {
  NONE = 'NONE',
  START_AUTO = 'START_AUTO',
  STOP_AUTO = 'STOP_AUTO',
  PAUSE_MANUAL = 'PAUSE_MANUAL',
}

export class AutoGameMousePolicy {
  private _suppressed: boolean = false;
  private _manual: boolean = false;
  private manualSawHidden: boolean = false;

  get suppressed(): boolean {
    return this._suppressed;
  }

  get manual(): boolean {
    return this._manual;
  }

  reset(): void {
    this._suppressed = false;
    this._manual = false;
    this.manualSawHidden = false;
  }

  onManualStart(remoteActive: boolean = false): void {
    this._suppressed = false;
    this._manual = !remoteActive;
    this.manualSawHidden = false;
  }

  onManualRelease(remoteActive: boolean): void {
    if (remoteActive) {
      this._suppressed = true;
    }
    this._manual = false;
    this.manualSawHidden = false;
  }

  onSystemRelease(): void {
    this._manual = false;
    this.manualSawHidden = false;
  }

  sync(
    remoteActive: boolean,
    externalMouseActive: boolean,
    available: boolean,
    armed: boolean,
    cursorVisible: boolean = true,
  ): AutoGameMouseAction {
    if (!remoteActive) {
      this._suppressed = false;
      if (this._manual) {
        if (!cursorVisible) {
          this.manualSawHidden = true;
          return !armed && externalMouseActive && available
            ? AutoGameMouseAction.START_AUTO
            : AutoGameMouseAction.NONE;
        }
        return this.manualSawHidden && armed
          ? AutoGameMouseAction.PAUSE_MANUAL
          : AutoGameMouseAction.NONE;
      }
      return armed ? AutoGameMouseAction.STOP_AUTO : AutoGameMouseAction.NONE;
    }
    if (armed) {
      return AutoGameMouseAction.NONE;
    }
    if (externalMouseActive && available && !this._suppressed) {
      this._manual = false;
      this.manualSawHidden = false;
      return AutoGameMouseAction.START_AUTO;
    }
    return AutoGameMouseAction.NONE;
  }
}
