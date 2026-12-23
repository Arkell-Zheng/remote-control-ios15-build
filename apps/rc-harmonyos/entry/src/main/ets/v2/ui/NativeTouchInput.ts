function clampUnit(value: number): number {
  if (value < 0) {
    return 0;
  }
  if (value > 1) {
    return 1;
  }
  return value;
}

export const NATIVE_TOUCH_DOWN: number = 1;
export const NATIVE_TOUCH_MOVE: number = 2;
export const NATIVE_TOUCH_UP: number = 3;
export const NATIVE_TOUCH_CANCEL: number = 4;

// ~0.27% of screen (~5-7px on 1440p/2560p): absorbs finger micro-jitter during Windows press-and-hold.
const HOLD_DEADZONE: number = 180;
// Aligns with Windows 10/11 default press-and-hold right-click square completion (~550-600ms).
const HOLD_HAPTIC_MS: number = 580;

/** Original pointer IDs can be sparse and their event indices change as fingers lift. */
export class NativeTouchInput {
  private readonly schedule: (run: () => void) => void;
  private readonly send: (packet: Int32Array) => void;
  private readonly scheduleDelayed: (run: () => void, delayMs: number) => void;
  private readonly cancelDelayed: (run: () => void) => void;
  private readonly onHoldHaptic: () => void;

  private readonly slots: Int32Array = new Int32Array(10).fill(-1);
  private readonly lastPosition: Int32Array = new Int32Array(10);
  private words: Int32Array = new Int32Array(40);
  private pendingWords: Int32Array = new Int32Array(40);
  private pendingSize: number = 0;
  private scheduled: boolean = false;
  private holdAnchorSlot: number = -1;
  private holdAnchorX: number = 0;
  private holdAnchorY: number = 0;

  private readonly holdHaptic: () => void = (): void => {
    if (this.holdAnchorSlot >= 0) {
      this.onHoldHaptic();
    }
  };

  private readonly flush: () => void = (): void => {
    this.scheduled = false;
    this.sendPending();
  };

  constructor(
    schedule: (run: () => void) => void,
    send: (packet: Int32Array) => void,
    scheduleDelayed: (run: () => void, delayMs: number) => void = (): void => {},
    cancelDelayed: (run: () => void) => void = (): void => {},
    onHoldHaptic: () => void = (): void => {},
  ) {
    this.schedule = schedule;
    this.send = send;
    this.scheduleDelayed = scheduleDelayed;
    this.cancelDelayed = cancelDelayed;
    this.onHoldHaptic = onHoldHaptic;
  }

  private sendPending(): void {
    if (this.pendingSize === 0) {
      return;
    }
    const packet = this.pendingWords.slice(0, this.pendingSize);
    this.pendingSize = 0;
    this.send(packet);
  }

  private clearHoldAnchor(): void {
    if (this.holdAnchorSlot >= 0) {
      this.holdAnchorSlot = -1;
      this.cancelDelayed(this.holdHaptic);
    }
  }

  cancel(): void {
    this.pendingSize = 0;
    this.clearHoldAnchor();
    let hasActive = false;
    for (let i = 0; i < this.slots.length; i++) {
      if (this.slots[i] >= 0) {
        hasActive = true;
        break;
      }
    }
    if (hasActive) {
      this.send(new Int32Array(0));
    }
    this.slots.fill(-1);
  }

  frame(
    count: number,
    changed: number,
    phase: number,
    idAt: (index: number) => number,
    isFinger: (index: number) => boolean = (): boolean => true,
    map: (index: number, clamp: boolean) => [number, number] | null = (): [number, number] | null => null,
  ): void {
    let n = 0;
    let release = -1;
    let transition = false;
    for (let i = 0; i < count; i++) {
      const id = idAt(i);
      if (id < 0) {
        continue;
      }
      const step = i === changed ? phase : NATIVE_TOUCH_MOVE;
      let slot = this.slots.indexOf(id);
      // Once tracked, only the pointer ID identifies this contact until it lifts or cancels.
      if (slot < 0 && (step !== NATIVE_TOUCH_DOWN || !isFinger(i))) {
        continue;
      }
      const xy = map(i, step !== NATIVE_TOUCH_DOWN);
      if (xy === null) {
        // A touch that starts on letterboxing is local, not an edge click.
        if (step === NATIVE_TOUCH_DOWN) {
          continue;
        }
        if (slot >= 0) {
          this.cancel();
          return;
        }
        continue;
      }
      if (step === NATIVE_TOUCH_DOWN && slot < 0) {
        slot = this.slots.indexOf(-1);
        if (slot >= 0) {
          this.slots[slot] = id;
        }
      }
      if (slot < 0) {
        continue;
      }
      this.words[n++] = slot;
      this.words[n++] = step;
      this.words[n++] = Math.trunc(clampUnit(xy[0]) * 65535);
      this.words[n++] = Math.trunc(clampUnit(xy[1]) * 65535);
      if (step !== NATIVE_TOUCH_MOVE) {
        transition = true;
      }
      if (step === NATIVE_TOUCH_UP || step === NATIVE_TOUCH_CANCEL) {
        release = slot;
      }
    }
    if (n === 0) {
      return;
    }
    // Count only contacts sent to the host, after filtering tools and black bars.
    if (n !== 4) {
      this.clearHoldAnchor();
    } else if (this.words[1] === NATIVE_TOUCH_DOWN) {
      this.clearHoldAnchor();
      this.holdAnchorSlot = this.words[0];
      this.holdAnchorX = this.words[2];
      this.holdAnchorY = this.words[3];
      this.scheduleDelayed(this.holdHaptic, HOLD_HAPTIC_MS);
    } else if (
      this.words[0] === this.holdAnchorSlot &&
      (this.words[1] === NATIVE_TOUCH_MOVE || this.words[1] === NATIVE_TOUCH_UP)
    ) {
      if (
        Math.abs(this.words[2] - this.holdAnchorX) <= HOLD_DEADZONE &&
        Math.abs(this.words[3] - this.holdAnchorY) <= HOLD_DEADZONE
      ) {
        this.words[2] = this.holdAnchorX;
        this.words[3] = this.holdAnchorY;
      } else {
        this.clearHoldAnchor();
      }
    }
    let finalMove = -1;
    for (let i = 0; i < n; i += 4) {
      const slot = this.words[i];
      const position = (this.words[i + 2] << 16) | this.words[i + 3];
      if (this.words[i + 1] === NATIVE_TOUCH_UP && this.lastPosition[slot] !== position) {
        finalMove = i + 1;
      }
      this.lastPosition[slot] = position;
    }
    if (transition) {
      // The host lifts at the last injected point. Touch drivers may put the final movement in UP itself.
      const packet = this.words.slice(0, n);
      this.sendPending();
      if (finalMove >= 0) {
        const movePacket = packet.slice();
        movePacket[finalMove] = NATIVE_TOUCH_MOVE;
        this.send(movePacket);
      }
      this.send(packet);
    } else {
      const spare = this.pendingWords;
      this.pendingWords = this.words;
      this.words = spare;
      this.pendingSize = n;
      if (!this.scheduled) {
        this.scheduled = true;
        this.schedule(this.flush);
      }
    }
    if (release >= 0) {
      if (release === this.holdAnchorSlot) {
        this.clearHoldAnchor();
      }
      this.slots[release] = -1;
    }
  }
}
