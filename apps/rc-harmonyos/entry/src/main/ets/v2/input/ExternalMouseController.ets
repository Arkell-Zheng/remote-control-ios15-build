import { ExternalMouseButtons, ExternalMouseState } from './MouseMath';

export interface ExternalMouseCallbacks {
  sendMouseButton: (button: number, down: boolean) => void;
  sendMouseMove?: (x: number, y: number) => void;
  sendWheel?: (delta: number, horizontal: boolean) => void;
}

export interface ExternalMouseButtonFlags {
  primary: boolean;
  secondary: boolean;
  tertiary: boolean;
  back?: boolean;
  forward?: boolean;
}

/**
 * ArkUI adapter around [ExternalMouseState] for external Bluetooth / USB mice.
 * All host transport actions are injected via [ExternalMouseCallbacks].
 */
export class ExternalMouseController {
  private readonly callbacks: ExternalMouseCallbacks;
  private readonly state: ExternalMouseState;

  constructor(callbacks: ExternalMouseCallbacks, backKeyDedupWindowMs: number = 300) {
    this.callbacks = callbacks;
    this.state = new ExternalMouseState(backKeyDedupWindowMs);
  }

  getState(): ExternalMouseState {
    return this.state;
  }

  currentHeldButtons(): ReadonlySet<number> {
    return this.state.currentHeldButtons();
  }

  onMouseEvent(event: MouseEvent, nowMs: number = Date.now()): boolean {
    const buttons = this.extractButtons(event);
    if (event.action === MouseAction.Press) {
      this.state.onPress(buttons, nowMs, this.callbacks.sendMouseButton);
      return true;
    }
    if (event.action === MouseAction.Move) {
      if (this.callbacks.sendMouseMove !== undefined) {
        this.callbacks.sendMouseMove(event.x, event.y);
      }
      const pressed = buttons.size > 0;
      this.state.onMove(pressed, buttons, nowMs, this.callbacks.sendMouseButton);
      return true;
    }
    if (event.action === MouseAction.Release) {
      const remaining = this.remainingAfterRelease(event.button);
      this.state.onRelease(remaining.size > 0, remaining, nowMs, this.callbacks.sendMouseButton);
      return true;
    }
    return false;
  }

  onPressFlags(flags: ExternalMouseButtonFlags, nowMs: number = Date.now()): void {
    const buttons = ExternalMouseButtons.fromFlags(
      flags.primary,
      flags.secondary,
      flags.tertiary,
      flags.back === true,
      flags.forward === true,
    );
    this.state.onPress(buttons, nowMs, this.callbacks.sendMouseButton);
  }

  onMoveFlags(pressed: boolean, flags: ExternalMouseButtonFlags, nowMs: number = Date.now()): void {
    const buttons = ExternalMouseButtons.fromFlags(
      flags.primary,
      flags.secondary,
      flags.tertiary,
      flags.back === true,
      flags.forward === true,
    );
    this.state.onMove(pressed, buttons, nowMs, this.callbacks.sendMouseButton);
  }

  onReleaseFlags(stillPressed: boolean, flags: ExternalMouseButtonFlags, nowMs: number = Date.now()): void {
    const buttons = ExternalMouseButtons.fromFlags(
      flags.primary,
      flags.secondary,
      flags.tertiary,
      flags.back === true,
      flags.forward === true,
    );
    this.state.onRelease(stillPressed, buttons, nowMs, this.callbacks.sendMouseButton);
  }

  handleMouseBackKey(isDown: boolean, isRepeat: boolean, nowMs: number = Date.now()): boolean {
    return this.state.handleMouseBackKey(isDown, isRepeat, nowMs, this.callbacks.sendMouseButton);
  }

  handleMouseForwardKey(isDown: boolean, isRepeat: boolean, nowMs: number = Date.now()): boolean {
    return this.state.handleMouseForwardKey(isDown, isRepeat, nowMs, this.callbacks.sendMouseButton);
  }

  releaseAll(): void {
    this.state.releaseAll(this.callbacks.sendMouseButton);
  }

  private mapButton(button: MouseButton): number | null {
    switch (button) {
      case MouseButton.Left:
        return ExternalMouseButtons.HOST_LEFT;
      case MouseButton.Right:
        return ExternalMouseButtons.HOST_RIGHT;
      case MouseButton.Middle:
        return ExternalMouseButtons.HOST_MIDDLE;
      case MouseButton.Back:
        return ExternalMouseButtons.HOST_X1;
      case MouseButton.Forward:
        return ExternalMouseButtons.HOST_X2;
      default:
        return null;
    }
  }

  private extractButtons(event: MouseEvent): ReadonlySet<number> {
    const mapped = this.mapButton(event.button);
    if (event.action === MouseAction.Press) {
      const next: Set<number> = new Set<number>(this.state.currentHeldButtons());
      if (mapped !== null) {
        next.add(mapped);
      }
      return next;
    }
    if (event.action === MouseAction.Move) {
      return this.state.currentHeldButtons();
    }
    return ExternalMouseButtons.EMPTY_SET;
  }

  private remainingAfterRelease(releasedButton: MouseButton): ReadonlySet<number> {
    const mapped = this.mapButton(releasedButton);
    if (mapped === null) {
      return ExternalMouseButtons.EMPTY_SET;
    }
    const next: Set<number> = new Set<number>(this.state.currentHeldButtons());
    next.delete(mapped);
    return next;
  }
}
