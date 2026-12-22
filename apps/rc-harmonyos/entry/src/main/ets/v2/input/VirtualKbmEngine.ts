import { KbmBinding, KbmControlHaptic, KbmBlankTapMode, KbmCameraMode, KbmControlType, KbmKeyCatalog, KbmMouseAction, KbmOverlaySnapshot, KbmStickMode, KbmTriggerMode, baseDiameterDp, clampControlPercent, kbmMouseActionMeta, KBM_MIN_TURBO_RATE_HZ, KBM_MAX_TURBO_RATE_HZ } from './VirtualKbmModels';
import type { KbmControl, KbmGestureEngine, KbmInputSink, KbmProfile, KbmTimerScheduler, KbmViewport } from './VirtualKbmModels';
import { HapticLevel } from '../model/Models';
export enum KbmHapticCue {
  KEY_CLICK,
  TRIGGER_HEAVY,
  WHEEL_OPEN,
  WHEEL_TICK,
  STICK_EDGE,
  TURBO_PULSE,
  LOOK_TOUCH
}
export const KBM_AUTO_UNLOCK_DEBOUNCE_MS: number = 350;
export const KBM_AUTO_RELOCK_DEBOUNCE_MS: number = 200;
const EDGE_TIMER: string = 'kbm:auto_unlock';
const W: number = KbmKeyCatalog.SCAN_W, A: number = KbmKeyCatalog.SCAN_A;
const S: number = KbmKeyCatalog.SCAN_S, D: number = KbmKeyCatalog.SCAN_D;
const DIR: number[][] = [[W], [W, D], [D], [S, D], [S], [S, A], [A], [W, A]];
function clamp(v: number, lo: number, hi: number): number { return Math.max(lo, Math.min(hi, v)); }
function sector(dx: number, dy: number, count: number): number {
  return (Math.round(Math.atan2(dx, -dy) * count / (2 * Math.PI)) + count) % count;
}
class Ledger {
  readonly toggles: Set<string> = new Set<string>();
  private keys: Map<number, number> = new Map<number, number>();
  private buttons: Map<number, number> = new Map<number, number>();
  private cache: Map<KbmBinding, number[]> = new Map<KbmBinding, number[]>();
  private looking: Set<number> = new Set<number>();
  private x: number = 0;
  private y: number = 0;
  readonly sink: KbmInputSink | null;
  constructor(sink: KbmInputSink | null) { this.sink = sink; }
  get held(): boolean { return this.keys.size !== 0 || this.buttons.size !== 0; }
  private edge(counts: Map<number, number>, code: number, down: boolean): boolean {
    const n: number = counts.get(code) ?? 0;
    if (down) {
      counts.set(code, n + 1);
      return n === 0;
    }
    if (n === 0)
      throw new Error('Unbalanced input release');
    if (n === 1)
      counts.delete(code);
    else
      counts.set(code, n - 1);
    return n === 1;
  }
  key(k: number, down: boolean): void { if (this.edge(this.keys, k, down))
    this.sink?.sendKey(k, down); }
  button(b: number, down: boolean): void { if (this.edge(this.buttons, b, down))
    this.sink?.sendMouseButton(b, down); }
  bind(b: KbmBinding, down: boolean): void {
    let seq: number[] | undefined = this.cache.get(b);
    if (seq === undefined) {
      seq = KbmKeyCatalog.normalizeComboKeyIds(b.keyIds, b.mouseAction !== null).map((id: string): number => KbmKeyCatalog.idToScan(id)!);
      this.cache.set(b, seq);
    }
    const meta = b.mouseAction === null ? null : kbmMouseActionMeta(b.mouseAction);
    if (down) {
      for (const k of seq)
        this.key(k, true);
      if (meta !== null && meta.wireButton !== null)
        this.button(meta.wireButton, true);
      if (meta !== null && meta.wheelDelta !== null)
        this.sink?.sendWheel(meta.wheelDelta, false);
    }
    else {
      if (meta !== null && meta.wireButton !== null)
        this.button(meta.wireButton, false);
      for (let i = seq.length - 1; i >= 0; i--)
        this.key(seq[i], false);
    }
  }
  look(id: number): void { this.looking.add(id); }
  stopLook(id: number): void {
    if (this.looking.delete(id) && this.looking.size === 0) {
      this.x = 0;
      this.y = 0;
    }
  }
  move(id: number, dx: number, dy: number): void {
    if (!this.looking.has(id) || !Number.isFinite(dx) || !Number.isFinite(dy))
      return;
    this.x += clamp(dx, -131072, 131068);
    this.y += clamp(dy, -131072, 131068);
    let ix: number = Math.trunc(this.x), iy: number = Math.trunc(this.y);
    this.x -= ix;
    this.y -= iy;
    while (ix !== 0 || iy !== 0) {
      const a: number = clamp(ix, -32768, 32767), b: number = clamp(iy, -32768, 32767);
      this.sink?.sendMouseDelta(a || 0, b || 0);
      ix -= a;
      iy -= b;
    }
  }
}
class Pointer {
  readonly timer: string;
  x: number;
  y: number;
  dragging: boolean = false;
  dir: number | null = null;
  held: KbmBinding | null = null;
  right: boolean = false;
  dismiss: boolean = false;
  blankHeld: boolean = false;
  turbo: KbmBinding | null = null;
  turboDown: boolean = false;
  edge: boolean = false;
  readonly id: number;
  readonly c: KbmControl | null;
  readonly sx: number;
  readonly sy: number;
  readonly at: number;
  constructor(id: number, c: KbmControl | null, sx: number, sy: number, at: number) {
    this.id = id;
    this.c = c;
    this.sx = sx;
    this.sy = sy;
    this.at = at;
    this.x = sx;
    this.y = sy;
    this.timer = 'kbm:' + id;
  }
}
class CursorUnlock {
  seenRelative: boolean = false;
  relative: boolean | null = null;
  manual: boolean = false;
  auto: boolean = false;
  get unlocked(): boolean { return this.manual || this.auto; }
  observe(next: boolean): void {
    if (next === this.relative || (!next && !this.seenRelative))
      return;
    this.relative = next;
    if (next)
      this.seenRelative = true;
    this.manual = false;
    this.auto = !next;
  }
}
function aim(b: KbmBinding | null): boolean {
  return b?.mouseAction === KbmMouseAction.LMB || b?.mouseAction === KbmMouseAction.RMB;
}
export class DefaultKbmGestureEngine implements KbmGestureEngine {
  private profile: KbmProfile | null = null;
  private viewport: KbmViewport = { widthPx: 0, heightPx: 0, density: 1, isPortrait: false };
  private controls: KbmControl[] = [];
  private ledger: Ledger;
  private pointers: Map<number, Pointer> = new Map<number, Pointer>();
  private unlock: CursorUnlock = new CursorUnlock();
  private latest: boolean | null = null;
  private pending: boolean | null = null;
  private tapSeq: number = 0;
  private stick: [
    number,
    number
  ] | null = null;
  private knob: [
    number,
    number
  ] = [0, 0];
  private wheelId: string | null = null;
  private center: [
    number,
    number
  ] | null = null;
  private highlight: number | null = null;
  private locked: boolean = false;
  private readonly sink: KbmInputSink;
  private readonly scheduler: KbmTimerScheduler;
  private readonly jitterFactor: () => number;
  private readonly onHaptic: (cue: KbmHapticCue, level: KbmControlHaptic) => void;
  private readonly onBlankHaptic: (cue: KbmHapticCue) => void;
  onStateChange?: () => void;
  constructor(sink: KbmInputSink, scheduler: KbmTimerScheduler, jitterFactor: () => number = (): number => .85 + Math.random() * .3, onHaptic: (cue: KbmHapticCue, level: KbmControlHaptic) => void = (): void => { }, onBlankHaptic: (cue: KbmHapticCue) => void = (): void => { }) {
    this.sink = sink;
    this.scheduler = scheduler;
    this.jitterFactor = jitterFactor;
    this.onHaptic = onHaptic;
    this.onBlankHaptic = onBlankHaptic;
    this.ledger = new Ledger(sink);
  }
  getSnapshot(): KbmOverlaySnapshot {
    const ids: Set<string> = new Set<string>();
    let aiming: boolean = false;
    this.pointers.forEach((p: Pointer): void => {
      if (p.c !== null)
        ids.add(p.c.id);
      if (p.c?.type === KbmControlType.FIRE_AIM || p.blankHeld ||
        (p.c?.type === KbmControlType.KEY && (aim(p.held) || aim(p.turbo))))
        aiming = true;
    });
    if (!aiming && this.ledger.toggles.size > 0)
      aiming = this.controls.some((c: KbmControl): boolean => this.ledger.toggles.has(c.id) && (c.type === KbmControlType.KEY || c.type === KbmControlType.FIRE_AIM) && aim(c.binding));
    return new KbmOverlaySnapshot({ pressedControlIds: ids, activeToggleIds: this.ledger.toggles,
      stickActive: this.stick !== null, stickCenterPx: this.stick, stickKnobOffsetPx: this.knob,
      expandedWheelControlId: this.wheelId, wheelCenterPx: this.center, wheelHighlightSector: this.highlight,
      wheelTapLocked: this.locked, effectiveCursorUnlocked: this.unlock.unlocked, autoUnlocked: this.unlock.auto,
      isAimingOrFiring: aiming });
  }
  private get active(): boolean { return this.pointers.size !== 0 || this.ledger.toggles.size !== 0 || this.ledger.held; }
  updateConfig(profile: KbmProfile, viewport: KbmViewport, isTesting: boolean): void {
    const out: KbmInputSink | null = isTesting ? null : this.sink;
    if (this.profile !== null) {
      const old: KbmViewport = this.viewport;
      if (out === this.ledger.sink && old.widthPx === viewport.widthPx && old.heightPx === viewport.heightPx &&
        old.density === viewport.density && old.isPortrait === viewport.isPortrait &&
        (this.profile === profile || JSON.stringify(profile) === JSON.stringify(this.profile)))
        return;
      this.clear(this.active);
      if (this.profile.id !== profile.id || this.profile.cameraMode !== profile.cameraMode || out !== this.ledger.sink)
        this.unlock = new CursorUnlock();
    }
    this.profile = profile;
    this.viewport = viewport;
    this.controls = profile.layouts.forOrientation(viewport.isPortrait).map((c: KbmControl): KbmControl => {
      const pos = clampControlPercent(c.x, c.y, this.radius(c), viewport.widthPx, viewport.heightPx);
      return c.copy({ x: pos[0], y: pos[1] });
    });
    this.ledger = new Ledger(out);
    this.sync();
  }
  onRemoteRelativeMouse(relative: boolean): void { this.latest = relative; this.sync(); }
  private sync(): void {
    const next = this.latest, policy = this.unlock;
    if (next === null || this.profile === null || this.profile.cameraMode === KbmCameraMode.PASSTHROUGH)
      return;
    if (next === policy.relative || (!next && !policy.seenRelative)) {
      this.pending = null;
      this.scheduler.cancel(EDGE_TIMER);
      return;
    }
    if (this.pending === next)
      return;
    this.pending = next;
    this.scheduler.scheduleOnce(EDGE_TIMER, next ? KBM_AUTO_RELOCK_DEBOUNCE_MS : KBM_AUTO_UNLOCK_DEBOUNCE_MS, (): void => {
      if (this.unlock !== policy || this.pending !== next)
        return;
      this.pending = null;
      policy.observe(next);
      if (policy.auto)
        this.clear(this.active);
      this.onStateChange?.();
    });
  }
  toggleManualCursorUnlock(): void {
    this.pending = null;
    this.scheduler.cancel(EDGE_TIMER);
    const enable: boolean = !this.unlock.unlocked;
    if (this.latest !== null)
      this.unlock.observe(this.latest);
    this.unlock.manual = enable;
    this.unlock.auto = false;
    if (enable)
      this.releaseAll(true);
  }
  private cx(c: KbmControl): number { return c.x * this.viewport.widthPx / 100; }
  private cy(c: KbmControl): number { return c.y * this.viewport.heightPx / 100; }
  private radius(c: KbmControl): number { return baseDiameterDp(c) * c.scale * this.viewport.density / 2; }
  private hit(x: number, y: number): KbmControl | null {
    for (let i = this.controls.length - 1; i >= 0; i--) {
      const c = this.controls[i];
      if (Math.hypot(x - this.cx(c), y - this.cy(c)) <= Math.max(this.radius(c), 22 * this.viewport.density))
        return c;
    }
    if (this.stick === null && x < this.viewport.widthPx * .45 && y > this.viewport.heightPx * .4) {
      for (let i = this.controls.length - 1; i >= 0; i--) {
        const c = this.controls[i];
        if (c.type === KbmControlType.STICK && c.stickMode === KbmStickMode.FREE)
          return c;
      }
    }
    return null;
  }
  onPointerDown(id: number, x: number, y: number, ms: number): boolean {
    const prof = this.profile;
    if (prof === null || this.unlock.unlocked || this.viewport.widthPx <= 0 || this.viewport.heightPx <= 0)
      return false;
    if (this.pointers.has(id))
      this.onPointerCancel(id);
    if (this.locked) {
      const wheel = this.controls.find((c: KbmControl): boolean => c.id === this.wheelId)!;
      const center = this.center!, dx = x - center[0], dy = y - center[1];
      if (Math.hypot(dx, dy) <= wheel.scale * this.viewport.density * 90) {
        const binding = this.pick(wheel, this.wheelSector(dx, dy));
        if (binding !== null) {
          this.onHaptic(KbmHapticCue.KEY_CLICK, wheel.haptic);
          this.tap(binding);
        }
      }
      this.closeWheel();
      const dismissed = new Pointer(id, null, x, y, ms);
      dismissed.dismiss = true;
      this.pointers.set(id, dismissed);
      return true;
    }
    const c = this.hit(x, y), p = new Pointer(id, c, x, y, ms);
    switch (c?.type) {
      case KbmControlType.STICK:
        if (this.stick !== null)
          return false;
        this.stick = c.stickMode === KbmStickMode.FREE ? [x, y] : [this.cx(c), this.cy(c)];
        this.updateStick(p, x, y);
        break;
      case KbmControlType.WHEEL:
        for (const other of this.pointers.values())
          if (other.c?.type === KbmControlType.WHEEL)
            return false;
        this.scheduler.scheduleOnce(p.timer, 140, (): void => { this.expand(p, false); this.track(p, true); this.onStateChange?.(); });
        break;
      case KbmControlType.LOOK_ORB:
        this.onHaptic(KbmHapticCue.LOOK_TOUCH, c.haptic);
        this.scheduler.scheduleOnce(p.timer, 80, (): void => {
          this.holdRight(p);
          if (prof.cameraMode !== KbmCameraMode.FPS_LOOK) {
            p.dragging = true;
            this.ledger.look(id);
          }
        });
        break;
      case KbmControlType.FIRE_AIM:
        if (c.triggerMode !== KbmTriggerMode.TURBO || c.binding === null)
          this.onHaptic(KbmHapticCue.TRIGGER_HEAVY, c.haptic);
        if (c.binding !== null)
          this.press(p, c.binding, c.triggerMode);
        break;
      case KbmControlType.KEY:
        if (c.binding !== null) {
          if (c.triggerMode !== KbmTriggerMode.TURBO)
            this.onHaptic(KbmHapticCue.KEY_CLICK, c.haptic);
          this.press(p, c.binding, c.triggerMode);
        }
        break;
      default:
        if (prof.cameraMode === KbmCameraMode.PASSTHROUGH)
          return false;
        if (prof.cameraMode === KbmCameraMode.MMO_BLANK_RMB) {
          this.pointers.set(id, p);
          return false;
        }
        this.onBlankHaptic(KbmHapticCue.LOOK_TOUCH);
        this.ledger.look(id);
        if (prof.blankTapMode !== KbmBlankTapMode.OFF) {
          const target = this.ledger;
          this.scheduler.scheduleOnce(p.timer, 220, (): void => {
            if (target !== this.ledger || this.pointers.get(id) !== p || p.dragging || p.blankHeld)
              return;
            p.blankHeld = true;
            this.onBlankHaptic(KbmHapticCue.KEY_CLICK);
            p.held = new KbmBinding({ mouseAction: KbmMouseAction.LMB });
            target.bind(p.held, true);
          });
        }
    }
    this.pointers.set(id, p);
    return true;
  }
  private press(p: Pointer, b: KbmBinding, mode: KbmTriggerMode): void {
    if (mode === KbmTriggerMode.TURBO) {
      this.startTurbo(p, b);
      return;
    }
    const wheel = b.mouseAction === null ? null : kbmMouseActionMeta(b.mouseAction).wheelDelta;
    if (wheel !== null && mode === KbmTriggerMode.HOLD) {
      const mods = KbmKeyCatalog.normalizeComboKeyIds(b.keyIds, true);
      if (mods.length > 0) {
        p.held = b.copy({ keyIds: mods, mouseAction: null });
        this.ledger.bind(p.held, true);
      }
      this.ledger.sink?.sendWheel(wheel, false);
      this.scheduler.scheduleRepeat(p.timer, 220, 110, (): void => { this.ledger.sink?.sendWheel(wheel, false); });
    }
    else if (wheel !== null || mode === KbmTriggerMode.TAP)
      this.tap(b);
    else if (mode === KbmTriggerMode.HOLD) {
      p.held = b;
      this.ledger.bind(b, true);
    }
    else {
      const id = p.c!.id, on = !this.ledger.toggles.delete(id);
      if (on)
        this.ledger.toggles.add(id);
      this.ledger.bind(b, on);
    }
  }
  private startTurbo(p: Pointer, b: KbmBinding): void {
    const c = p.c!, target = this.ledger;
    const period: number = 1000 / clamp(c.turboRateHz, KBM_MIN_TURBO_RATE_HZ, KBM_MAX_TURBO_RATE_HZ);
    const hold: number = clamp(period * .42, 25, 90), gap: number = Math.max(15, period - hold);
    p.turbo = b;
    const pulse = (): void => {
      const h: number = clamp(Math.round(hold * this.jitterFactor()), 25, 90);
      const g: number = Math.max(15, Math.round(gap * this.jitterFactor()));
      p.turboDown = true;
      this.onHaptic(KbmHapticCue.TURBO_PULSE, c.haptic);
      target.bind(b, true);
      this.scheduler.scheduleOnce(p.timer, h, (): void => {
        if (target !== this.ledger || this.pointers.get(p.id) !== p || !p.turboDown)
          return;
        target.bind(b, false);
        p.turboDown = false;
        this.scheduler.scheduleOnce(p.timer, g, (): void => {
          if (target === this.ledger && this.pointers.get(p.id) === p && p.turbo === b)
            pulse();
        });
      });
    };
    pulse();
  }
  private tap(b: KbmBinding): void {
    const target = this.ledger;
    target.bind(b, true);
    if (b.mouseAction !== null && kbmMouseActionMeta(b.mouseAction).wheelDelta !== null &&
      KbmKeyCatalog.normalizeComboKeyIds(b.keyIds, true).length === 0)
      return;
    this.scheduler.scheduleOnce('kbm:tap:' + (++this.tapSeq), 60, (): void => { if (this.ledger === target)
      target.bind(b, false); });
  }
  private holdRight(p: Pointer): void {
    p.right = true;
    this.ledger.button(kbmMouseActionMeta(KbmMouseAction.RMB).wireButton!, true);
  }
  private setDir(p: Pointer, next: number | null): void {
    if (next === p.dir)
      return;
    const oldKeys: number[] = p.dir === null ? [] : DIR[p.dir], keys: number[] = next === null ? [] : DIR[next];
    for (const k of oldKeys)
      if (!keys.includes(k))
        this.ledger.key(k, false);
    for (const k of keys)
      if (!oldKeys.includes(k))
        this.ledger.key(k, true);
    p.dir = next;
  }
  private updateStick(p: Pointer, x: number, y: number): void {
    const center = this.stick!, c = p.c!, dx = x - center[0], dy = y - center[1];
    const len = Math.hypot(dx, dy) / (37 * this.viewport.density * c.scale);
    if (!p.edge && len >= .92) {
      p.edge = true;
      this.onHaptic(KbmHapticCue.STICK_EDGE, c.haptic);
    }
    else if (p.edge && len < .85)
      p.edge = false;
    this.knob = [dx / Math.max(1, len), dy / Math.max(1, len)];
    if (len < (p.dir === null ? .28 : .22)) {
      this.setDir(p, null);
      return;
    }
    const deg: number = Math.atan2(dx, -dy) * 180 / Math.PI;
    if (p.dir !== null && Math.abs((deg - p.dir * 45 + 540) % 360 - 180) <= 28.5)
      return;
    this.setDir(p, sector(dx, dy, 8));
  }
  private wheelSector(dx: number, dy: number): number | null {
    return Math.hypot(dx, dy) < 14 * this.viewport.density ? null : sector(dx, dy, 6);
  }
  private pick(c: KbmControl, index: number | null): KbmBinding | null {
    return c.sectors.find((s): boolean => s.index === index)?.binding ?? null;
  }
  private expand(p: Pointer, tap: boolean): void {
    const c = p.c!;
    if (this.wheelId !== c.id)
      this.onHaptic(KbmHapticCue.WHEEL_OPEN, c.haptic);
    const r = 90 * this.viewport.density * c.scale, w = this.viewport.widthPx, h = this.viewport.heightPx;
    const mx = Math.min(r, w / 2), my = Math.min(r, h / 2);
    this.wheelId = c.id;
    this.locked = tap;
    this.center = [clamp(this.cx(c), mx, w - mx), clamp(this.cy(c), my, h - my)];
  }
  private track(p: Pointer, suppress: boolean): void {
    if (!p.dragging && p.x === p.sx && p.y === p.sy)
      return;
    p.dragging = true;
    const center = this.center!, next = this.wheelSector(p.x - center[0], p.y - center[1]);
    if (!suppress && next !== null && next !== this.highlight)
      this.onHaptic(KbmHapticCue.WHEEL_TICK, p.c!.haptic);
    this.highlight = next;
  }
  private closeWheel(): void { this.wheelId = null; this.center = null; this.highlight = null; this.locked = false; }
  onPointerMove(id: number, x: number, y: number, ms: number): boolean {
    const p = this.pointers.get(id);
    if (p === undefined)
      return false;
    if (p.dismiss)
      return true;
    const dx = x - p.x, dy = y - p.y, dist = Math.hypot(x - p.sx, y - p.sy) / this.viewport.density;
    p.x = x;
    p.y = y;
    const mode = this.profile!.cameraMode;
    switch (p.c?.type) {
      case KbmControlType.KEY: return true;
      case KbmControlType.STICK:
        this.updateStick(p, x, y);
        return true;
      case KbmControlType.WHEEL: {
        const opening: boolean = this.wheelId === null;
        if (opening) {
          if (dist < 14)
            return true;
          this.scheduler.cancel(p.timer);
          this.expand(p, false);
        }
        this.track(p, opening);
        return true;
      }
      case KbmControlType.LOOK_ORB:
      case KbmControlType.FIRE_AIM:
        if (!p.dragging) {
          const orb: boolean = p.c.type === KbmControlType.LOOK_ORB;
          if (dist < (orb && mode !== KbmCameraMode.FPS_LOOK ? 4 : 2))
            return true;
          if (orb && !p.right) {
            this.scheduler.cancel(p.timer);
            this.holdRight(p);
          }
          p.dragging = true;
          this.ledger.look(id);
        }
        break;
      default:
        if (mode === KbmCameraMode.MMO_BLANK_RMB && !p.dragging) {
          if (dist < 6)
            return false;
          p.dragging = true;
          this.onBlankHaptic(KbmHapticCue.LOOK_TOUCH);
          this.ledger.look(id);
          this.holdRight(p);
        }
        else if (mode === KbmCameraMode.FPS_LOOK && !p.dragging && !p.blankHeld && dist >= 6) {
          p.dragging = true;
          this.scheduler.cancel(p.timer);
        }
    }
    this.ledger.move(id, dx * this.profile!.sensitivity, dy * this.profile!.sensitivity);
    return true;
  }
  onPointerUp(id: number, x: number, y: number, ms: number): boolean {
    const p = this.pointers.get(id);
    if (p === undefined)
      return false;
    this.scheduler.cancel(p.timer);
    const prof = this.profile!;
    if (p.c?.type === KbmControlType.WHEEL) {
      this.onPointerMove(id, x, y, ms);
      if (this.wheelId === null && ms - p.at < 140)
        this.expand(p, true);
      else {
        const selected = this.pick(p.c, this.highlight);
        if (selected !== null)
          this.tap(selected);
        this.closeWheel();
      }
    }
    else if (p.c === null && !p.dismiss && prof.cameraMode === KbmCameraMode.FPS_LOOK && !p.dragging && !p.blankHeld &&
      prof.blankTapMode === KbmBlankTapMode.LEFT && Math.hypot(x - p.sx, y - p.sy) / this.viewport.density < 6)
      this.tap(new KbmBinding({ mouseAction: KbmMouseAction.LMB }));
    this.finish(p);
    return p.dismiss || p.c !== null || p.dragging || prof.cameraMode === KbmCameraMode.FPS_LOOK;
  }
  private finish(p: Pointer): void {
    this.pointers.delete(p.id);
    this.ledger.stopLook(p.id);
    if (p.right)
      this.ledger.button(kbmMouseActionMeta(KbmMouseAction.RMB).wireButton!, false);
    if (p.held !== null)
      this.ledger.bind(p.held, false);
    if (p.turboDown)
      this.ledger.bind(p.turbo!, false);
    p.turboDown = false;
    p.turbo = null;
    if (p.c?.type === KbmControlType.STICK) {
      this.setDir(p, null);
      this.stick = null;
      this.knob = [0, 0];
    }
  }
  onPointerCancel(id: number): void {
    const p = this.pointers.get(id);
    if (p === undefined)
      return;
    this.scheduler.cancel(p.timer);
    if (p.c?.type === KbmControlType.WHEEL)
      this.closeWheel();
    this.finish(p);
  }
  onSyncActivePointers(ids: ReadonlySet<number>): void {
    this.pointers.forEach((p: Pointer): void => { if (!ids.has(p.id))
      this.onPointerCancel(p.id); });
  }
  releaseAll(sendWireReleaseAll: boolean = true): void { this.clear(sendWireReleaseAll); this.sync(); }
  private clear(wire: boolean): void {
    this.pending = null;
    this.scheduler.cancelAll();
    this.pointers.clear();
    if (wire)
      this.ledger.sink?.releaseAll();
    this.ledger = new Ledger(this.ledger.sink);
    this.stick = null;
    this.knob = [0, 0];
    this.closeWheel();
  }
}
export function toHapticLevel(level: KbmControlHaptic): HapticLevel {
  switch (level) {
    case KbmControlHaptic.OFF: return HapticLevel.OFF;
    case KbmControlHaptic.LIGHT: return HapticLevel.LIGHT;
    case KbmControlHaptic.MEDIUM: return HapticLevel.MEDIUM;
    case KbmControlHaptic.STRONG: return HapticLevel.STRONG;
  }
}
