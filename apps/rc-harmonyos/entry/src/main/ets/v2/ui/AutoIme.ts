export interface AutoImeOffset {
  readonly x: number;
  readonly y: number;
}

export interface AutoImeOwner {
  readonly field: number;
  readonly anchor: AutoImeOffset;
  readonly openedBar: boolean;
}

interface AutoImeTap {
  readonly seq: number;
  readonly sentMs: number;
  readonly anchor: AutoImeOffset;
}

/** UI-thread state. A receipt can consume exactly one confirmed tap in this interaction. */
export class AutoIme {
  static readonly REPLY_TIMEOUT_MS: number = 1000;

  private _interaction: number = 1;
  private _owner: AutoImeOwner | null = null;
  private pending: AutoImeTap | null = null;
  private dismissedField: number = 0;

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
    anchor: AutoImeOffset,
    nowMs: number,
    sendUp: () => number | null,
  ): boolean {
    if (gesture !== this._interaction) {
      return false;
    }
    const seq = sendUp();
    if (seq === null) {
      return false;
    }
    this.pending = { seq, sentMs: nowMs, anchor };
    return true;
  }

  receive(seq: number, field: number, nowMs: number, barOpen: boolean): boolean {
    const tap = this.pending;
    if (tap === null) {
      return false;
    }
    if (tap.seq !== seq) {
      return false;
    }
    this.pending = null;
    const elapsed = nowMs - tap.sentMs;
    if (elapsed < 0 || elapsed > AutoIme.REPLY_TIMEOUT_MS) {
      return false;
    }
    if (field === 0) {
      this.dismissedField = 0;
      this._owner = null;
    } else if (field !== this.dismissedField) {
      this.dismissedField = 0;
      const openedBar = this._owner !== null ? this._owner.openedBar : !barOpen;
      this._owner = { field, anchor: tap.anchor, openedBar };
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
      this.dismissedField = 0;
    }
    this._owner = null;
  }
}
