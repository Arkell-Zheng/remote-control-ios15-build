import { GamepadState } from '../model/Models';
import {
  GamepadKeyCode,
  GamepadNormalizer,
  GamepadPipeline,
  GamepadSource,
} from './GamepadMap';
import type { GamepadAxesInput } from './GamepadMap';

export interface GamepadControllerCallbacks {
  onSendState: (state: GamepadState) => void;
  onPhysicalCountChanged?: (count: number) => void;
  onVirtualRumble?: (largeMotor: number, smallMotor: number) => void;
  onStopVirtualRumble?: () => void;
}

/**
 * ArkUI / HarmonyOS physical & virtual gamepad controller wrapper around [GamepadPipeline].
 * Schedules 125 Hz analog coalescing flushes and routes slot-0 virtual rumble via injected callbacks.
 */
export class GamepadController {
  private readonly callbacks: GamepadControllerCallbacks;
  private readonly pipeline: GamepadPipeline;
  private listening: boolean = false;
  private flushTimerId: number | null = null;

  constructor(callbacks: GamepadControllerCallbacks, clockMs?: () => number) {
    this.callbacks = callbacks;
    this.pipeline = new GamepadPipeline({
      clockMs,
      onEmit: (state: GamepadState): void => {
        this.callbacks.onSendState(state);
      },
    });
  }

  start(): void {
    if (this.listening) {
      return;
    }
    this.listening = true;
  }

  stop(): void {
    if (!this.listening) {
      return;
    }
    this.listening = false;
    this.cancelFlush();
  }

  physicalCount(): number {
    return this.pipeline.physicalCount();
  }

  activeMask(): number {
    return this.pipeline.activeMask();
  }

  onDeviceAdded(deviceId: number, sources: number): void {
    if (!GamepadNormalizer.isGamepadSource(sources)) {
      return;
    }
    const wasVirtual = this.isVirtualSlotZeroOnly();
    this.pipeline.registerDevice(deviceId);
    this.stopVirtualRumbleIfTakenOver(wasVirtual);
    this.notifyPhysicalCount();
  }

  onDeviceRemoved(deviceId: number): void {
    this.pipeline.unregisterDevice(deviceId);
    this.notifyPhysicalCount();
  }

  onKey(
    deviceId: number,
    sources: number,
    keyCode: number,
    isDown: boolean,
    isRepeat: boolean = false,
  ): boolean {
    if (!GamepadNormalizer.isGamepadSource(sources)) {
      return false;
    }
    if (isDown && isRepeat) {
      return true;
    }
    const wasVirtual = this.isVirtualSlotZeroOnly();
    const consumed = this.pipeline.onKey(deviceId, keyCode, isDown);
    this.stopVirtualRumbleIfTakenOver(wasVirtual);
    if (consumed) {
      this.notifyPhysicalCount();
    }
    return consumed;
  }

  onArkKeyEvent(event: KeyEvent, deviceId: number = 0): boolean {
    if (event.keySource === KeySource.Keyboard && event.keyCode >= 2012 && event.keyCode <= 2015) {
      return false;
    }
    const mapped = this.mapOhosKeyCode(event.keyCode);
    if (mapped === null) {
      return false;
    }
    const isDown = event.type === KeyType.Down;
    return this.onKey(deviceId, GamepadSource.SOURCE_GAMEPAD, mapped, isDown, false);
  }

  onAxes(sources: number, input: GamepadAxesInput): boolean {
    if (!GamepadNormalizer.isGamepadSource(sources)) {
      return false;
    }
    const wasVirtual = this.isVirtualSlotZeroOnly();
    const consumed = this.pipeline.onAxes(input);
    this.stopVirtualRumbleIfTakenOver(wasVirtual);
    this.scheduleFlush();
    if (consumed) {
      this.notifyPhysicalCount();
    }
    return consumed;
  }

  setVirtualActive(active: boolean): void {
    this.pipeline.setVirtualActive(active);
    if (!active && this.callbacks.onStopVirtualRumble !== undefined) {
      this.callbacks.onStopVirtualRumble();
    }
  }

  updateVirtualState(
    buttons: number,
    lt: number,
    rt: number,
    lx: number,
    ly: number,
    rx: number,
    ry: number,
  ): void {
    this.pipeline.updateVirtualState(buttons, lt, rt, lx, ly, rx, ry);
    this.scheduleFlush();
  }

  disconnectAll(): void {
    this.cancelFlush();
    this.pipeline.disconnectAll();
    if (this.callbacks.onStopVirtualRumble !== undefined) {
      this.callbacks.onStopVirtualRumble();
    }
    this.notifyPhysicalCount();
  }

  onRumble(slot: number, largeMotor: number, smallMotor: number): void {
    const deviceId = this.pipeline.deviceIdForSlot(slot);
    if (
      deviceId === GamepadPipeline.NO_DEVICE &&
      slot === 0 &&
      this.pipeline.isVirtualActive() &&
      this.callbacks.onVirtualRumble !== undefined
    ) {
      this.callbacks.onVirtualRumble(largeMotor, smallMotor);
    }
  }

  private isVirtualSlotZeroOnly(): boolean {
    return this.pipeline.isVirtualActive() && this.pipeline.deviceIdForSlot(0) === GamepadPipeline.NO_DEVICE;
  }

  private stopVirtualRumbleIfTakenOver(wasVirtual: boolean): void {
    if (
      wasVirtual &&
      this.pipeline.deviceIdForSlot(0) !== GamepadPipeline.NO_DEVICE &&
      this.callbacks.onStopVirtualRumble !== undefined
    ) {
      this.callbacks.onStopVirtualRumble();
    }
  }

  private notifyPhysicalCount(): void {
    if (this.callbacks.onPhysicalCountChanged !== undefined) {
      this.callbacks.onPhysicalCountChanged(this.pipeline.physicalCount());
    }
  }

  private scheduleFlush(): void {
    if (this.flushTimerId === null && this.pipeline.hasPendingAnalog()) {
      this.flushTimerId = setTimeout((): void => {
        this.flushTimerId = null;
        this.pipeline.flushPending();
        if (this.pipeline.hasPendingAnalog()) {
          this.scheduleFlush();
        }
      }, GamepadNormalizer.COALESCE_INTERVAL_MS);
    }
  }

  private cancelFlush(): void {
    if (this.flushTimerId !== null) {
      clearTimeout(this.flushTimerId);
      this.flushTimerId = null;
    }
  }

  /** Maps HarmonyOS KeyCode values (2012..2015 D-pad, 2301..2315 gamepad buttons) to canonical GamepadKeyCode. */
  private mapOhosKeyCode(keyCode: number): number | null {
    switch (keyCode) {
      case 2012:
        return GamepadKeyCode.KEYCODE_DPAD_UP;
      case 2013:
        return GamepadKeyCode.KEYCODE_DPAD_DOWN;
      case 2014:
        return GamepadKeyCode.KEYCODE_DPAD_LEFT;
      case 2015:
        return GamepadKeyCode.KEYCODE_DPAD_RIGHT;
      case 2301:
        return GamepadKeyCode.KEYCODE_BUTTON_A;
      case 2302:
        return GamepadKeyCode.KEYCODE_BUTTON_B;
      case 2304:
        return GamepadKeyCode.KEYCODE_BUTTON_X;
      case 2305:
        return GamepadKeyCode.KEYCODE_BUTTON_Y;
      case 2307:
        return GamepadKeyCode.KEYCODE_BUTTON_L1;
      case 2308:
        return GamepadKeyCode.KEYCODE_BUTTON_R1;
      case 2309:
        return GamepadKeyCode.KEYCODE_BUTTON_L2;
      case 2310:
        return GamepadKeyCode.KEYCODE_BUTTON_R2;
      case 2311:
        return GamepadKeyCode.KEYCODE_BUTTON_THUMBL;
      case 2312:
        return GamepadKeyCode.KEYCODE_BUTTON_THUMBR;
      case 2313:
        return GamepadKeyCode.KEYCODE_BUTTON_START;
      case 2314:
        return GamepadKeyCode.KEYCODE_BUTTON_SELECT;
      case 2315:
        return GamepadKeyCode.KEYCODE_BUTTON_MODE;
      default:
        return null;
    }
  }
}
