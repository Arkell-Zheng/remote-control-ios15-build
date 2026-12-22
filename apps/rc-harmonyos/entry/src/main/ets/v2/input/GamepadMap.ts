import {
  GP_A,
  GP_B,
  GP_BACK,
  GP_DPAD_DOWN,
  GP_DPAD_LEFT,
  GP_DPAD_RIGHT,
  GP_DPAD_UP,
  GP_GUIDE,
  GP_LB,
  GP_LTHUMB,
  GP_RB,
  GP_RTHUMB,
  GP_START,
  GP_X,
  GP_Y,
  GamepadState,
  MAX_GAMEPAD_SLOTS,
} from '../model/Models';

function clampNumber(value: number, min: number, max: number): number {
  if (value < min) {
    return min;
  }
  if (value > max) {
    return max;
  }
  return value;
}

function bitCount4(mask: number): number {
  let count = 0;
  for (let i = 0; i < MAX_GAMEPAD_SLOTS; i++) {
    if ((mask & (1 << i)) !== 0) {
      count++;
    }
  }
  return count;
}

/** Standard input source bitmasks matching Android InputDevice source flags. */
export class GamepadSource {
  static readonly SOURCE_KEYBOARD: number = 0x00000101;
  static readonly SOURCE_GAMEPAD: number = 0x00000401;
  static readonly SOURCE_MOUSE: number = 0x00002002;
  static readonly SOURCE_JOYSTICK: number = 0x01000010;
}

/** Standard gamepad key codes (canonical Android KeyEvent values). */
export class GamepadKeyCode {
  static readonly KEYCODE_DPAD_UP: number = 19;
  static readonly KEYCODE_DPAD_DOWN: number = 20;
  static readonly KEYCODE_DPAD_LEFT: number = 21;
  static readonly KEYCODE_DPAD_RIGHT: number = 22;
  static readonly KEYCODE_SPACE: number = 62;
  static readonly KEYCODE_BUTTON_A: number = 96;
  static readonly KEYCODE_BUTTON_B: number = 97;
  static readonly KEYCODE_BUTTON_X: number = 99;
  static readonly KEYCODE_BUTTON_Y: number = 100;
  static readonly KEYCODE_BUTTON_L1: number = 102;
  static readonly KEYCODE_BUTTON_R1: number = 103;
  static readonly KEYCODE_BUTTON_L2: number = 104;
  static readonly KEYCODE_BUTTON_R2: number = 105;
  static readonly KEYCODE_BUTTON_THUMBL: number = 106;
  static readonly KEYCODE_BUTTON_THUMBR: number = 107;
  static readonly KEYCODE_BUTTON_START: number = 108;
  static readonly KEYCODE_BUTTON_SELECT: number = 109;
  static readonly KEYCODE_BUTTON_MODE: number = 110;
}

/**
 * Pure normalization helpers for gamepad events -> XInput wire format.
 */
export class GamepadNormalizer {
  static readonly DEADZONE: number = 0.05;
  static readonly HAT_THRESHOLD: number = 0.5;
  static readonly COALESCE_INTERVAL_MS: number = 8; // 125 Hz

  static isGamepadSource(sources: number): boolean {
    const hasGamepad = (sources & GamepadSource.SOURCE_GAMEPAD) === GamepadSource.SOURCE_GAMEPAD;
    const hasJoystick = (sources & GamepadSource.SOURCE_JOYSTICK) === GamepadSource.SOURCE_JOYSTICK;
    return hasGamepad || hasJoystick;
  }

  /** Maps a gamepad keyCode to an XInput button bitmask (0 if unmapped). */
  static mapKeyCodeToButtonBit(keyCode: number): number {
    switch (keyCode) {
      case GamepadKeyCode.KEYCODE_BUTTON_A:
        return GP_A;
      case GamepadKeyCode.KEYCODE_BUTTON_B:
        return GP_B;
      case GamepadKeyCode.KEYCODE_BUTTON_X:
        return GP_X;
      case GamepadKeyCode.KEYCODE_BUTTON_Y:
        return GP_Y;
      case GamepadKeyCode.KEYCODE_BUTTON_L1:
        return GP_LB;
      case GamepadKeyCode.KEYCODE_BUTTON_R1:
        return GP_RB;
      case GamepadKeyCode.KEYCODE_BUTTON_THUMBL:
        return GP_LTHUMB;
      case GamepadKeyCode.KEYCODE_BUTTON_THUMBR:
        return GP_RTHUMB;
      case GamepadKeyCode.KEYCODE_BUTTON_START:
        return GP_START;
      case GamepadKeyCode.KEYCODE_BUTTON_SELECT:
        return GP_BACK;
      case GamepadKeyCode.KEYCODE_BUTTON_MODE:
        return GP_GUIDE;
      case GamepadKeyCode.KEYCODE_DPAD_UP:
        return GP_DPAD_UP;
      case GamepadKeyCode.KEYCODE_DPAD_DOWN:
        return GP_DPAD_DOWN;
      case GamepadKeyCode.KEYCODE_DPAD_LEFT:
        return GP_DPAD_LEFT;
      case GamepadKeyCode.KEYCODE_DPAD_RIGHT:
        return GP_DPAD_RIGHT;
      default:
        return 0;
    }
  }

  /**
   * Dual-axis trigger normalization (`max(LTRIGGER, BRAKE)` / `max(RTRIGGER, GAS)`)
   * mapped into `[0, 255]`.
   */
  static normalizeTrigger(primary: number, fallback: number): number {
    const raw = clampNumber(Math.max(primary, fallback), 0, 1);
    const rounded = Math.round(raw * 255);
    return clampNumber(rounded === 0 ? 0 : rounded, 0, 255);
  }

  /**
   * Normalizes a stick axis (`[-1, 1]`) into signed 16-bit XInput range (`[-32767, 32767]`),
   * applying a +-5% axial deadzone (rescaled smoothly outside the deadzone) and optional Y-axis
   * inversion (Y-down -> XInput Y-up).
   */
  static normalizeStickAxis(
    raw: number,
    invert: boolean = false,
    deadzone: number = GamepadNormalizer.DEADZONE,
  ): number {
    const clamped = clampNumber(raw, -1, 1);
    const mag = Math.abs(clamped);
    if (mag < deadzone) {
      return 0;
    }
    const rescaled = clampNumber((mag - deadzone) / (1 - deadzone), 0, 1);
    const signed = clamped < 0 ? -rescaled : rescaled;
    const directed = invert ? -signed : signed;
    const rounded = Math.round(directed * 32767);
    const clampedInt = clampNumber(rounded, -32767, 32767);
    return clampedInt === 0 ? 0 : clampedInt;
  }

  /** Picks the active stick axis value between primary (`Z`/`RZ`) and fallback (`RX`/`RY`). */
  static pickAxis(primary: number, fallback: number): number {
    return Math.abs(primary) >= Math.abs(fallback) ? primary : fallback;
  }

  /** Converts hat-switch axes (`HAT_X`, `HAT_Y`) into D-pad bitmask flags. */
  static hatToDpadMask(
    hatX: number,
    hatY: number,
    threshold: number = GamepadNormalizer.HAT_THRESHOLD,
  ): number {
    let mask = 0;
    if (hatX <= -threshold) {
      mask |= GP_DPAD_LEFT;
    }
    if (hatX >= threshold) {
      mask |= GP_DPAD_RIGHT;
    }
    if (hatY <= -threshold) {
      mask |= GP_DPAD_UP;
    }
    if (hatY >= threshold) {
      mask |= GP_DPAD_DOWN;
    }
    return mask;
  }
}

export interface GamepadAxesInput {
  deviceId: number;
  axisX: number;
  axisY: number;
  axisZ: number;
  axisRz: number;
  axisRx?: number;
  axisRy?: number;
  axisLTrigger?: number;
  axisBrake?: number;
  axisRTrigger?: number;
  axisGas?: number;
  axisHatX?: number;
  axisHatY?: number;
}

export interface GamepadPipelineOptions {
  clockMs?: () => number;
  coalesceIntervalMs?: number;
  onEmit: (state: GamepadState) => void;
}

class SlotState {
  deviceId: number = GamepadPipeline.NO_DEVICE;
  keyButtons: number = 0;
  hatButtons: number = 0;
  digitalLt: boolean = false;
  digitalRt: boolean = false;
  analogLt: number = 0;
  analogRt: number = 0;
  lx: number = 0;
  ly: number = 0;
  rx: number = 0;
  ry: number = 0;
  lastEmitted: GamepadState | null = null;
  lastEmitMs: number = -1e15;
  dirtyAnalog: boolean = false;

  reset(): void {
    this.deviceId = GamepadPipeline.NO_DEVICE;
    this.keyButtons = 0;
    this.hatButtons = 0;
    this.digitalLt = false;
    this.digitalRt = false;
    this.analogLt = 0;
    this.analogRt = 0;
    this.lx = 0;
    this.ly = 0;
    this.rx = 0;
    this.ry = 0;
    this.lastEmitted = null;
    this.lastEmitMs = -1e15;
    this.dirtyAnalog = false;
  }

  get buttons(): number {
    return (this.keyButtons | this.hatButtons) & 0xFFFF;
  }

  get lt(): number {
    return this.digitalLt ? 255 : this.analogLt;
  }

  get rt(): number {
    return this.digitalRt ? 255 : this.analogRt;
  }

  matches(prev: GamepadState | null, mask: number): boolean {
    return prev !== null &&
      prev.activeMask === mask &&
      prev.buttons === this.buttons &&
      prev.lt === this.lt &&
      prev.rt === this.rt &&
      prev.lx === this.lx &&
      prev.ly === this.ly &&
      prev.rx === this.rx &&
      prev.ry === this.ry;
  }

  releasedFrom(prev: GamepadState | null): boolean {
    return prev !== null && (
      ((prev.lx !== 0 || prev.ly !== 0) && this.lx === 0 && this.ly === 0) ||
      ((prev.rx !== 0 || prev.ry !== 0) && this.rx === 0 && this.ry === 0) ||
      (prev.lt !== 0 && this.lt === 0) ||
      (prev.rt !== 0 && this.rt === 0)
    );
  }

  snapshot(slot: number, activeMask: number): GamepadState {
    return new GamepadState({
      slot,
      activeMask,
      buttons: this.buttons,
      lt: this.lt,
      rt: this.rt,
      lx: this.lx,
      ly: this.ly,
      rx: this.rx,
      ry: this.ry,
    });
  }
}

/**
 * Pure state tracker, multi-slot device allocator, 125 Hz coalescer, and change detector.
 * Shared by physical Bluetooth/USB-C controllers and the virtual gamepad overlay.
 */
export class GamepadPipeline {
  static readonly NO_DEVICE: number = -1;

  private readonly clockMs: () => number;
  private readonly coalesceIntervalMs: number;
  private readonly onEmit: (state: GamepadState) => void;

  private readonly slots: SlotState[];
  private virtualActive: boolean = false;
  private readonly virtualState: SlotState = new SlotState();
  private lastVirtualEmitted: GamepadState | null = null;
  private lastVirtualEmitMs: number = -1e15;
  private lastReportedActiveMask: number = 0;

  constructor(options: GamepadPipelineOptions) {
    this.clockMs = options.clockMs !== undefined ? options.clockMs : (): number => Date.now();
    this.coalesceIntervalMs = options.coalesceIntervalMs !== undefined
      ? options.coalesceIntervalMs
      : GamepadNormalizer.COALESCE_INTERVAL_MS;
    this.onEmit = options.onEmit;
    this.slots = [];
    for (let i = 0; i < MAX_GAMEPAD_SLOTS; i++) {
      this.slots.push(new SlotState());
    }
  }

  physicalActiveMask(): number {
    let mask = 0;
    for (let i = 0; i < MAX_GAMEPAD_SLOTS; i++) {
      if (this.slots[i].deviceId !== GamepadPipeline.NO_DEVICE) {
        mask |= 1 << i;
      }
    }
    return mask;
  }

  activeMask(): number {
    const phys = this.physicalActiveMask();
    return this.virtualActive ? (phys | 1) : phys;
  }

  physicalCount(): number {
    return bitCount4(this.physicalActiveMask());
  }

  deviceIdForSlot(slot: number): number {
    if (slot >= 0 && slot < MAX_GAMEPAD_SLOTS) {
      return this.slots[slot].deviceId;
    }
    return GamepadPipeline.NO_DEVICE;
  }

  isVirtualActive(): boolean {
    return this.virtualActive;
  }

  /** Registers a physical controller and returns its assigned slot (`0..3`), or `-1` if full. */
  registerDevice(deviceId: number): number {
    if (deviceId === GamepadPipeline.NO_DEVICE) {
      return -1;
    }
    for (let i = 0; i < MAX_GAMEPAD_SLOTS; i++) {
      if (this.slots[i].deviceId === deviceId) {
        return i;
      }
    }
    for (let i = 0; i < MAX_GAMEPAD_SLOTS; i++) {
      if (this.slots[i].deviceId === GamepadPipeline.NO_DEVICE) {
        this.slots[i].reset();
        this.slots[i].deviceId = deviceId;
        return i;
      }
    }
    return -1;
  }

  /** Removes a disconnected physical controller and notifies the host of the updated activeMask. */
  unregisterDevice(deviceId: number): boolean {
    for (let i = 0; i < MAX_GAMEPAD_SLOTS; i++) {
      if (this.slots[i].deviceId === deviceId) {
        this.slots[i].reset();
        const mask = this.activeMask();
        this.lastReportedActiveMask = mask;
        this.onEmit(new GamepadState({ slot: i, activeMask: mask }));
        return true;
      }
    }
    return false;
  }

  /** Handles a physical controller key down/up event. Returns true if consumed. */
  onKey(deviceId: number, keyCode: number, isDown: boolean): boolean {
    const bit = GamepadNormalizer.mapKeyCodeToButtonBit(keyCode);
    const isL2 = keyCode === GamepadKeyCode.KEYCODE_BUTTON_L2;
    const isR2 = keyCode === GamepadKeyCode.KEYCODE_BUTTON_R2;
    if (bit === 0 && !isL2 && !isR2) {
      return false;
    }

    const slot = this.registerDevice(deviceId);
    if (slot < 0) {
      return false;
    }
    const st = this.slots[slot];

    if (bit !== 0) {
      st.keyButtons = isDown ? (st.keyButtons | bit) : (st.keyButtons & ~bit);
    } else if (isL2) {
      st.digitalLt = isDown;
    } else if (isR2) {
      st.digitalRt = isDown;
    }

    this.emitPhysical(slot, true);
    return true;
  }

  /** Handles a physical controller motion event with pre-extracted raw axis values. */
  onAxes(input: GamepadAxesInput): boolean {
    const slot = this.registerDevice(input.deviceId);
    if (slot < 0) {
      return false;
    }
    const st = this.slots[slot];

    const axisRx = input.axisRx !== undefined ? input.axisRx : 0;
    const axisRy = input.axisRy !== undefined ? input.axisRy : 0;
    const axisLTrigger = input.axisLTrigger !== undefined ? input.axisLTrigger : 0;
    const axisBrake = input.axisBrake !== undefined ? input.axisBrake : 0;
    const axisRTrigger = input.axisRTrigger !== undefined ? input.axisRTrigger : 0;
    const axisGas = input.axisGas !== undefined ? input.axisGas : 0;
    const axisHatX = input.axisHatX !== undefined ? input.axisHatX : 0;
    const axisHatY = input.axisHatY !== undefined ? input.axisHatY : 0;

    const prevHat = st.hatButtons;
    st.hatButtons = GamepadNormalizer.hatToDpadMask(axisHatX, axisHatY);
    st.analogLt = GamepadNormalizer.normalizeTrigger(axisLTrigger, axisBrake);
    st.analogRt = GamepadNormalizer.normalizeTrigger(axisRTrigger, axisGas);
    st.lx = GamepadNormalizer.normalizeStickAxis(input.axisX, false);
    st.ly = GamepadNormalizer.normalizeStickAxis(input.axisY, true);
    st.rx = GamepadNormalizer.normalizeStickAxis(
      GamepadNormalizer.pickAxis(input.axisZ, axisRx),
      false,
    );
    st.ry = GamepadNormalizer.normalizeStickAxis(
      GamepadNormalizer.pickAxis(input.axisRz, axisRy),
      true,
    );

    const hatChanged = st.hatButtons !== prevHat;
    this.emitPhysical(slot, hatChanged);
    return true;
  }

  hasPendingAnalog(): boolean {
    for (let i = 0; i < MAX_GAMEPAD_SLOTS; i++) {
      if (this.slots[i].deviceId !== GamepadPipeline.NO_DEVICE && this.slots[i].dirtyAnalog) {
        return true;
      }
    }
    return this.virtualActive && this.virtualState.dirtyAnalog;
  }

  /** Flushes any analog state held back by the 125 Hz coalescer once the interval has elapsed. */
  flushPending(): void {
    const now = this.clockMs();
    for (let i = 0; i < MAX_GAMEPAD_SLOTS; i++) {
      const st = this.slots[i];
      if (st.deviceId !== GamepadPipeline.NO_DEVICE && st.dirtyAnalog && now - st.lastEmitMs >= this.coalesceIntervalMs) {
        this.emitPhysical(i, true);
      }
    }
    if (this.virtualActive && this.virtualState.dirtyAnalog && now - this.lastVirtualEmitMs >= this.coalesceIntervalMs) {
      const mask = this.activeMask();
      const out = this.virtualState.snapshot(0, mask);
      this.virtualState.dirtyAnalog = false;
      this.lastVirtualEmitted = out;
      this.lastVirtualEmitMs = now;
      this.lastReportedActiveMask = mask;
      this.onEmit(out);
    }
  }

  /** Toggles the virtual gamepad overlay on slot 0. Sends `activeMask` update (0 if unplugged). */
  setVirtualActive(active: boolean): void {
    if (this.virtualActive === active) {
      return;
    }
    this.virtualActive = active;
    this.virtualState.reset();
    this.virtualState.dirtyAnalog = active;
    this.lastVirtualEmitted = null;
    const mask = this.activeMask();
    this.lastReportedActiveMask = mask;
    this.onEmit(new GamepadState({ slot: 0, activeMask: mask }));
  }

  /** Updates the virtual gamepad overlay state on slot 0 and emits through the shared pipeline. */
  updateVirtualState(
    buttons: number,
    lt: number,
    rt: number,
    lx: number,
    ly: number,
    rx: number,
    ry: number,
  ): void {
    if (!this.virtualActive) {
      return;
    }
    const mask = this.activeMask();
    this.virtualState.keyButtons = buttons & 0xFFFF;
    this.virtualState.analogLt = clampNumber(Math.trunc(lt), 0, 255);
    this.virtualState.analogRt = clampNumber(Math.trunc(rt), 0, 255);
    this.virtualState.lx = clampNumber(Math.trunc(lx), -32767, 32767);
    this.virtualState.ly = clampNumber(Math.trunc(ly), -32767, 32767);
    this.virtualState.rx = clampNumber(Math.trunc(rx), -32767, 32767);
    this.virtualState.ry = clampNumber(Math.trunc(ry), -32767, 32767);
    const prev = this.lastVirtualEmitted;
    this.virtualState.dirtyAnalog = !this.virtualState.matches(prev, mask);
    if (!this.virtualState.dirtyAnalog) {
      return;
    }
    const buttonsChanged = prev === null || prev.buttons !== this.virtualState.buttons || prev.activeMask !== mask;
    const releasedToZero = this.virtualState.releasedFrom(prev);
    const now = this.clockMs();
    if (buttonsChanged || releasedToZero || now - this.lastVirtualEmitMs >= this.coalesceIntervalMs) {
      const next = this.virtualState.snapshot(0, mask);
      this.virtualState.dirtyAnalog = false;
      this.lastVirtualEmitted = next;
      this.lastVirtualEmitMs = now;
      this.lastReportedActiveMask = mask;
      this.onEmit(next);
    }
  }

  /**
   * Releases all active controllers and emits `activeMask = 0` so the Windows host cleanly
   * unplugs virtual Xbox 360 controllers on disconnect or pause.
   */
  disconnectAll(): void {
    const hadAny = this.activeMask() !== 0 || this.lastReportedActiveMask !== 0;
    for (let i = 0; i < MAX_GAMEPAD_SLOTS; i++) {
      this.slots[i].reset();
    }
    this.virtualActive = false;
    this.virtualState.reset();
    this.lastVirtualEmitted = null;
    this.lastReportedActiveMask = 0;
    if (hadAny) {
      this.onEmit(new GamepadState({ slot: 0, activeMask: 0 }));
    }
  }

  private emitPhysical(slot: number, immediate: boolean): void {
    const st = this.slots[slot];
    const mask = this.activeMask();
    const prev = st.lastEmitted;
    if (st.matches(prev, mask)) {
      st.dirtyAnalog = false;
      return;
    }
    const maskChanged = prev === null || prev.activeMask !== mask;
    const releasedToZero = st.releasedFrom(prev);
    const now = this.clockMs();
    if (immediate || maskChanged || releasedToZero || now - st.lastEmitMs >= this.coalesceIntervalMs) {
      const snap = st.snapshot(slot, mask);
      st.lastEmitted = snap;
      st.lastEmitMs = now;
      st.dirtyAnalog = false;
      this.lastReportedActiveMask = mask;
      this.onEmit(snap);
    } else {
      st.dirtyAnalog = true;
    }
  }
}
