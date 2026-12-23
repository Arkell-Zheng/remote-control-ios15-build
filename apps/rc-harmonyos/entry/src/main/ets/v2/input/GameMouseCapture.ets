import { AppLayer, SessionPhase } from '../model/Models';
import {
  AutoGameMouseAction,
  AutoGameMousePolicy,
  CaptureNotice,
  captureNotice,
  ExternalMouseState,
  GameMouseCursor,
  gameMouseCursor,
  MouseDeltas,
} from './MouseMath';

export interface GameMouseCaptureCallbacks {
  getLayer: () => AppLayer;
  getSessionPhase: () => SessionPhase;
  isRemoteRelativeMouse: () => boolean;
  sendMouseDelta: (dx: number, dy: number) => void;
  sendMouseButton: (button: number, down: boolean) => void;
  sendWheel: (delta: number, horizontal: boolean) => void;
  hideHostCursor: () => void;
  onStateChanged?: (armed: boolean, granted: boolean, manual: boolean, absoluteFallback: boolean) => void;
}

/**
 * Window-scoped relative game-mouse capture state machine.
 *
 * Native cursor-lock N-API binding is not yet exported in `libentry.so`, so
 * [requestCapture] cleanly reports unavailable and remains uncaptured while
 * preserving the full capture policy, fallback cursor, and delta pipeline.
 */
export class GameMouseCapture {
  private readonly callbacks: GameMouseCaptureCallbacks;
  private readonly externalMouseState: ExternalMouseState;
  private readonly motion: MouseDeltas;
  private readonly autoPolicy: AutoGameMousePolicy = new AutoGameMousePolicy();

  private _armed: boolean = false;
  private _granted: boolean = false;
  private onDenied: (() => void) | null = null;

  constructor(callbacks: GameMouseCaptureCallbacks, externalMouseState?: ExternalMouseState) {
    this.callbacks = callbacks;
    this.externalMouseState = externalMouseState !== undefined ? externalMouseState : new ExternalMouseState();
    this.motion = new MouseDeltas((dx: number, dy: number): void => {
      this.callbacks.sendMouseDelta(dx, dy);
    });
  }

  /** Native cursor-lock N-API binding is not yet exported in `libentry.so`. */
  readonly supported: boolean = false;

  get armed(): boolean {
    return this._armed;
  }

  get granted(): boolean {
    return this._granted;
  }

  get isManualCapture(): boolean {
    return this._armed && this.autoPolicy.manual;
  }

  get absoluteFallback(): boolean {
    return this.autoPolicy.suppressed;
  }

  /**
   * Requests pointer capture. Returns false while native cursor-lock N-API is
   * unavailable in `libentry.so`, invoking `unavailable` and keeping state uncaptured.
   */
  requestCapture(manual: boolean = true, unavailable?: () => void): boolean {
    if (
      this.callbacks.getLayer() !== AppLayer.Fullscreen ||
      this.callbacks.getSessionPhase() !== SessionPhase.Connected
    ) {
      if (unavailable !== undefined) {
        unavailable();
      }
      return false;
    }
    if (this._armed) {
      return true;
    }
    if (manual) {
      this.autoPolicy.onManualRelease(this.callbacks.isRemoteRelativeMouse());
    }
    this._armed = false;
    this._granted = false;
    this.onDenied = null;
    this.notifyState();
    if (unavailable !== undefined) {
      unavailable();
    }
    return false;
  }

  start(unavailable: () => void): void {
    this.requestCapture(true, (): void => {
      this.autoPolicy.onManualRelease(this.callbacks.isRemoteRelativeMouse());
      this.notifyState();
      unavailable();
    });
  }

  syncRemote(
    remoteActive: boolean,
    externalMouseActive: boolean,
    available: boolean,
    cursorVisible: boolean = true,
  ): void {
    const action = this.autoPolicy.sync(
      remoteActive,
      externalMouseActive,
      available,
      this._armed,
      cursorVisible,
    );
    switch (action) {
      case AutoGameMouseAction.START_AUTO:
        this.requestCapture(false, (): void => {
          // Cursor lock unavailable; keep absolute input usable until next host lock.
          this.autoPolicy.onManualRelease(this.callbacks.isRemoteRelativeMouse());
          this.notifyState();
        });
        break;
      case AutoGameMouseAction.STOP_AUTO:
        this.finishCapture(true, false);
        break;
      case AutoGameMouseAction.PAUSE_MANUAL:
        this.finishCapture(true, true);
        break;
      case AutoGameMouseAction.NONE:
        this.notifyState();
        break;
    }
  }

  onCaptureChanged(hasCapture: boolean, validTarget: boolean): void {
    switch (captureNotice(hasCapture, validTarget, this._granted)) {
      case CaptureNotice.GRANT:
        this._granted = true;
        this.notifyState();
        break;
      case CaptureNotice.REJECT:
        this.autoPolicy.onManualRelease(this.callbacks.isRemoteRelativeMouse());
        this.releaseTransient();
        break;
      case CaptureNotice.LOSS:
        this.releaseByUser();
        break;
      case CaptureNotice.IGNORE:
        break;
    }
  }

  onCapturedDelta(dx: number, dy: number): boolean {
    if (!this._armed) {
      return false;
    }
    if (
      this.callbacks.getLayer() !== AppLayer.Fullscreen ||
      this.callbacks.getSessionPhase() !== SessionPhase.Connected
    ) {
      this.releaseTransient();
      return true;
    }
    this.motion.add(dx, dy);
    return true;
  }

  onCapturedScroll(vscroll: number, hscroll: number): boolean {
    if (!this._armed) {
      return false;
    }
    const v = Math.trunc(vscroll * 120);
    const h = Math.trunc(hscroll * 120);
    if (v !== 0) {
      this.callbacks.sendWheel(v, false);
    }
    if (h !== 0) {
      this.callbacks.sendWheel(h, true);
    }
    return true;
  }

  onCapturedButtons(pressed: boolean, buttons: ReadonlySet<number>, nowMs: number = Date.now()): boolean {
    if (!this._armed) {
      return false;
    }
    if (pressed) {
      this.externalMouseState.onPress(buttons, nowMs, this.callbacks.sendMouseButton);
    } else {
      this.externalMouseState.onRelease(buttons.size > 0, buttons, nowMs, this.callbacks.sendMouseButton);
    }
    return true;
  }

  releaseByUser(): void {
    this.autoPolicy.onManualRelease(this.callbacks.isRemoteRelativeMouse());
    this.finishCapture(false, false);
  }

  resetSession(): void {
    this.autoPolicy.reset();
    this.finishCapture(false, false);
  }

  releaseTransient(): void {
    this.finishCapture(false, false);
  }

  resolveCursor(
    relative: boolean,
    shapeVisible: boolean,
    touchTrackpad: boolean = false,
    trackpadMoved: boolean = false,
  ): GameMouseCursor {
    return gameMouseCursor(
      this._armed,
      relative,
      this.absoluteFallback,
      shapeVisible,
      touchTrackpad,
      trackpadMoved,
    );
  }

  private finishCapture(keepButtons: boolean, keepManual: boolean): void {
    if (!keepManual) {
      this.autoPolicy.onSystemRelease();
    }
    const wasArmed = this._armed || this._granted;
    this._armed = false;
    this._granted = false;
    this.onDenied = null;
    if (wasArmed) {
      this.motion.reset();
      this.callbacks.hideHostCursor();
      if (!keepButtons) {
        this.externalMouseState.releaseAll(this.callbacks.sendMouseButton);
      }
    }
    this.notifyState();
  }

  private notifyState(): void {
    if (this.callbacks.onStateChanged !== undefined) {
      this.callbacks.onStateChanged(this._armed, this._granted, this.isManualCapture, this.absoluteFallback);
    }
  }
}
