import {
  baseDiameterDp,
  clampControlPercent,
  KBM_BUILTIN_FPS_ID,
  KBM_BUILTIN_MMO_ID,
  KBM_MAX_COMBO_KEYS,
  KBM_MAX_CONTROLS,
  KBM_MAX_SCALE,
  KBM_MAX_TURBO_RATE_HZ,
  KBM_MAX_X,
  KBM_MAX_Y,
  KBM_MIN_SCALE,
  KBM_MIN_TURBO_RATE_HZ,
  KBM_MIN_X,
  KBM_MIN_Y,
  KbmBinding,
  KbmCameraMode,
  KbmControl,
  KbmControlHaptic,
  KbmControlType,
  KbmKeyCatalog,
  KbmLayouts,
  KbmMouseAction,
  kbmMouseActionMeta,
  KbmProfile,
  KbmStickMode,
  KbmTriggerMode,
  KbmWheelSector,
} from '../input/VirtualKbmModels';
import type { KbmPillPos, KbmStrings } from '../input/VirtualKbmModels';
import { VirtualKbmCodec } from '../input/VirtualKbmStore';

export const KBM_EDITOR_MAX_HISTORY: number = 10;
const SNAP_THRESHOLD_DP: number = 6;
export const PILL_SNAP_MARGIN_DP: number = 12;

export interface KbmSnap {
  readonly x: number;
  readonly y: number;
  readonly guideX: number | null;
  readonly guideY: number | null;
}

export interface KbmEditorHistoryEntry {
  readonly controls: KbmControl[];
  readonly selectedId: string | null;
}

export interface KbmEditorSaver {
  save(state: KbmEditorState): string | null;
  restore(saved: string | null): KbmEditorState | null;
}

interface SerializedEditorDraft {
  v: number;
  profileId: string;
  index: number;
  selectedId: string | null;
  historySelectedIds: Array<string | null>;
  profilesJson: string;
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

function bindingHasWheel(binding: KbmBinding | null): boolean {
  if (binding === null || binding.mouseAction === null) {
    return false;
  }
  return kbmMouseActionMeta(binding.mouseAction).wheelDelta !== null;
}

function withSupportedTrigger(control: KbmControl): KbmControl {
  if (control.triggerMode === KbmTriggerMode.TOGGLE && bindingHasWheel(control.binding)) {
    return control.copy({ triggerMode: KbmTriggerMode.TAP });
  }
  return control;
}

function bindingsEqual(a: KbmBinding | null, b: KbmBinding | null): boolean {
  if (a === b) {
    return true;
  }
  if (a === null || b === null) {
    return false;
  }
  if (a.mouseAction !== b.mouseAction || a.label !== b.label || a.keyIds.length !== b.keyIds.length) {
    return false;
  }
  for (let i = 0; i < a.keyIds.length; i++) {
    if (a.keyIds[i] !== b.keyIds[i]) {
      return false;
    }
  }
  return true;
}

function sectorsEqual(a: ReadonlyArray<KbmWheelSector>, b: ReadonlyArray<KbmWheelSector>): boolean {
  if (a.length !== b.length) {
    return false;
  }
  for (let i = 0; i < a.length; i++) {
    if (a[i].index !== b[i].index || !bindingsEqual(a[i].binding, b[i].binding)) {
      return false;
    }
  }
  return true;
}

function controlEqual(a: KbmControl, b: KbmControl): boolean {
  return (
    a.id === b.id &&
    a.type === b.type &&
    a.x === b.x &&
    a.y === b.y &&
    a.scale === b.scale &&
    a.triggerMode === b.triggerMode &&
    a.stickMode === b.stickMode &&
    a.turboRateHz === b.turboRateHz &&
    a.haptic === b.haptic &&
    bindingsEqual(a.binding, b.binding) &&
    sectorsEqual(a.sectors, b.sectors)
  );
}

function controlsEqual(a: ReadonlyArray<KbmControl>, b: ReadonlyArray<KbmControl>): boolean {
  if (a.length !== b.length) {
    return false;
  }
  for (let i = 0; i < a.length; i++) {
    if (!controlEqual(a[i], b[i])) {
      return false;
    }
  }
  return true;
}

function idPrefixForType(type: KbmControlType): string {
  switch (type) {
    case KbmControlType.KEY:
      return 'key';
    case KbmControlType.FIRE_AIM:
      return 'fire';
    case KbmControlType.LOOK_ORB:
      return 'look';
    case KbmControlType.STICK:
      return 'stick';
    case KbmControlType.WHEEL:
      return 'wheel';
  }
}

function defaultHapticForType(type: KbmControlType): KbmControlHaptic {
  switch (type) {
    case KbmControlType.FIRE_AIM:
      return KbmControlHaptic.STRONG;
    case KbmControlType.STICK:
    case KbmControlType.LOOK_ORB:
      return KbmControlHaptic.LIGHT;
    case KbmControlType.KEY:
    case KbmControlType.WHEEL:
      return KbmControlHaptic.MEDIUM;
  }
}

function nextUniqueId(type: KbmControlType, existing: ReadonlyArray<KbmControl>): string {
  const used: Set<string> = new Set<string>();
  for (let i = 0; i < existing.length; i++) {
    used.add(existing[i].id);
  }
  const prefix = idPrefixForType(type);
  let n = 1;
  while (used.has(`${prefix}${n}`)) {
    n += 1;
  }
  return `${prefix}${n}`;
}

const TRIGGER_CYCLE_ORDER: ReadonlyArray<KbmTriggerMode> = [
  KbmTriggerMode.TAP,
  KbmTriggerMode.HOLD,
  KbmTriggerMode.TOGGLE,
  KbmTriggerMode.TURBO,
];

function nextTriggerMode(current: KbmTriggerMode, binding: KbmBinding | null): KbmTriggerMode {
  const idx = TRIGGER_CYCLE_ORDER.indexOf(current);
  const start = idx >= 0 ? idx : 0;
  for (let offset = 1; offset <= TRIGGER_CYCLE_ORDER.length; offset++) {
    const candidate = TRIGGER_CYCLE_ORDER[(start + offset) % TRIGGER_CYCLE_ORDER.length];
    if (candidate === KbmTriggerMode.TOGGLE && bindingHasWheel(binding)) {
      continue;
    }
    return candidate;
  }
  return KbmTriggerMode.TAP;
}

/**
 * Immutable editor state for a single orientation's KBM control layout.
 * Tracks up to [KBM_EDITOR_MAX_HISTORY] committed undo steps; selections and no-op edits
 * never pollute history.
 */
export class KbmEditorState {
  private readonly history: ReadonlyArray<KbmEditorHistoryEntry>;
  private readonly index: number;
  readonly selectedId: string | null;

  constructor(
    controls: ReadonlyArray<KbmControl>,
    history?: ReadonlyArray<KbmEditorHistoryEntry>,
    index?: number,
    selectedId: string | null = null,
  ) {
    if (history !== undefined && history.length > 0) {
      this.history = history;
      const safeIndex = index !== undefined ? clampNumber(index, 0, history.length - 1) : history.length - 1;
      this.index = safeIndex;
      const active = history[safeIndex].controls;
      this.selectedId =
        selectedId !== null && active.some((c: KbmControl): boolean => c.id === selectedId)
          ? selectedId
          : null;
    } else {
      const normalized = controls.map((c: KbmControl): KbmControl => withSupportedTrigger(c.clamped()));
      this.history = [{ controls: normalized, selectedId }];
      this.index = 0;
      this.selectedId =
        selectedId !== null && normalized.some((c: KbmControl): boolean => c.id === selectedId)
          ? selectedId
          : null;
    }
  }

  get controls(): KbmControl[] {
    return this.history[this.index].controls;
  }

  get selected(): KbmControl | null {
    if (this.selectedId === null) {
      return null;
    }
    const list = this.controls;
    for (let i = 0; i < list.length; i++) {
      if (list[i].id === this.selectedId) {
        return list[i];
      }
    }
    return null;
  }

  get canUndo(): boolean {
    return this.index > 0;
  }

  get canRedo(): boolean {
    return this.index < this.history.length - 1;
  }

  select(id: string | null): KbmEditorState {
    const validId = id !== null && this.controls.some((c: KbmControl): boolean => c.id === id) ? id : null;
    if (validId === this.selectedId) {
      return this;
    }
    return new KbmEditorState(this.controls, this.history, this.index, validId);
  }

  undo(): KbmEditorState {
    if (!this.canUndo) {
      return this;
    }
    const nextIndex = this.index - 1;
    const entry = this.history[nextIndex];
    const resolvedSel =
      entry.selectedId !== null && entry.controls.some((c: KbmControl): boolean => c.id === entry.selectedId)
        ? entry.selectedId
        : this.selectedId !== null && entry.controls.some((c: KbmControl): boolean => c.id === this.selectedId)
          ? this.selectedId
          : null;
    return new KbmEditorState(entry.controls, this.history, nextIndex, resolvedSel);
  }

  redo(): KbmEditorState {
    if (!this.canRedo) {
      return this;
    }
    const nextIndex = this.index + 1;
    const entry = this.history[nextIndex];
    const resolvedSel =
      entry.selectedId !== null && entry.controls.some((c: KbmControl): boolean => c.id === entry.selectedId)
        ? entry.selectedId
        : this.selectedId !== null && entry.controls.some((c: KbmControl): boolean => c.id === this.selectedId)
          ? this.selectedId
          : null;
    return new KbmEditorState(entry.controls, this.history, nextIndex, resolvedSel);
  }

  findEmptySlot(clearancePct: number = 11): [number, number] {
    const existing = this.controls;
    const isClear = (cx: number, cy: number): boolean => {
      if (cx < KBM_MIN_X || cx > KBM_MAX_X || cy < KBM_MIN_Y || cy > KBM_MAX_Y) {
        return false;
      }
      for (let i = 0; i < existing.length; i++) {
        if (Math.hypot(cx - existing[i].x, cy - existing[i].y) < clearancePct) {
          return false;
        }
      }
      return true;
    };

    if (isClear(50, 50)) {
      return [50, 50];
    }

    const step = Math.max(clearancePct + 1, 12);
    for (let ring = 1; ring <= 6; ring++) {
      const radius = ring * step;
      const samples = ring * 8;
      for (let k = 0; k < samples; k++) {
        const angle = (k / samples) * Math.PI * 2;
        const cx = 50 + Math.cos(angle) * radius;
        const cy = 50 + Math.sin(angle) * radius;
        if (isClear(cx, cy)) {
          return [cx, cy];
        }
      }
    }
    return [50, 50];
  }

  addControl(type: KbmControlType): KbmEditorState {
    if (this.controls.length >= KBM_MAX_CONTROLS) {
      return this;
    }
    const slot = this.findEmptySlot();
    const id = nextUniqueId(type, this.controls);
    const haptic = defaultHapticForType(type);
    let created: KbmControl;
    switch (type) {
      case KbmControlType.KEY:
        created = new KbmControl({
          id,
          type,
          x: slot[0],
          y: slot[1],
          binding: new KbmBinding({ keyIds: ['Space'] }),
          triggerMode: KbmTriggerMode.HOLD,
          haptic,
        });
        break;
      case KbmControlType.FIRE_AIM:
        created = new KbmControl({
          id,
          type,
          x: slot[0],
          y: slot[1],
          binding: new KbmBinding({ mouseAction: KbmMouseAction.LMB }),
          triggerMode: KbmTriggerMode.HOLD,
          haptic,
        });
        break;
      case KbmControlType.LOOK_ORB:
        created = new KbmControl({
          id,
          type,
          x: slot[0],
          y: slot[1],
          haptic,
        });
        break;
      case KbmControlType.STICK:
        created = new KbmControl({
          id,
          type,
          x: slot[0],
          y: slot[1],
          stickMode: KbmStickMode.FIXED,
          haptic,
        });
        break;
      case KbmControlType.WHEEL: {
        const sectors: KbmWheelSector[] = [];
        for (let i = 0; i < 6; i++) {
          sectors.push(new KbmWheelSector(i, null));
        }
        created = new KbmControl({
          id,
          type,
          x: slot[0],
          y: slot[1],
          sectors,
          haptic,
        });
        break;
      }
    }
    const next = this.controls.slice();
    next.push(created.clamped());
    return this.commit(next, id);
  }

  cloneSelected(): KbmEditorState {
    const src = this.selected;
    if (src === null || this.controls.length >= KBM_MAX_CONTROLS) {
      return this;
    }
    const id = nextUniqueId(src.type, this.controls);
    const offsetX = src.x > 85 ? src.x - 8 : src.x + 8;
    const cloned = src.copy({ id, x: offsetX }).clamped();
    const next = this.controls.slice();
    next.push(cloned);
    return this.commit(next, id);
  }

  deleteSelected(): KbmEditorState {
    if (this.selectedId === null) {
      return this;
    }
    const next = this.controls.filter((c: KbmControl): boolean => c.id !== this.selectedId);
    if (next.length === this.controls.length) {
      return this;
    }
    return this.commit(next, null);
  }

  moveControl(id: string, x: number, y: number): KbmEditorState {
    return this.updateControl(id, (c: KbmControl): KbmControl => c.copy({ x, y }).clamped());
  }

  setScale(id: string, scale: number, widthDp: number = 0, heightDp: number = 0): KbmEditorState {
    return this.updateControl(id, (c: KbmControl): KbmControl => {
      const clampedScale = clampNumber(Number.isFinite(scale) ? scale : 1, KBM_MIN_SCALE, KBM_MAX_SCALE);
      let updated = c.copy({ scale: clampedScale }).clamped();
      if (widthDp > 0 && heightDp > 0) {
        const radiusDp = (baseDiameterDp(updated) * updated.scale) / 2;
        const clampedPos = clampControlPercent(updated.x, updated.y, radiusDp, widthDp, heightDp);
        updated = updated.copy({ x: clampedPos[0], y: clampedPos[1] }).clamped();
      }
      return updated;
    });
  }

  setTurboRate(id: string, rateHz: number): KbmEditorState {
    return this.updateControl(id, (c: KbmControl): KbmControl => {
      const clampedRate = clampNumber(Math.trunc(rateHz), KBM_MIN_TURBO_RATE_HZ, KBM_MAX_TURBO_RATE_HZ);
      return c.copy({ turboRateHz: clampedRate });
    });
  }

  setHaptic(id: string, haptic: KbmControlHaptic): KbmEditorState {
    return this.updateControl(id, (c: KbmControl): KbmControl => c.copy({ haptic }));
  }

  cycleMode(id: string): KbmEditorState {
    return this.updateControl(id, (c: KbmControl): KbmControl => {
      if (c.type === KbmControlType.STICK) {
        const nextStick = c.stickMode === KbmStickMode.FIXED ? KbmStickMode.FREE : KbmStickMode.FIXED;
        return c.copy({ stickMode: nextStick });
      }
      if (c.type === KbmControlType.KEY || c.type === KbmControlType.FIRE_AIM) {
        return c.copy({ triggerMode: nextTriggerMode(c.triggerMode, c.binding) });
      }
      return c;
    });
  }

  updateBinding(id: string, binding: KbmBinding | null): KbmEditorState {
    return this.updateControl(id, (c: KbmControl): KbmControl => {
      return withSupportedTrigger(c.copy({ binding }));
    });
  }

  updateWheelSector(id: string, sectorIdx: number, binding: KbmBinding | null): KbmEditorState {
    if (sectorIdx < 0 || sectorIdx >= 6) {
      return this;
    }
    return this.updateControl(id, (c: KbmControl): KbmControl => {
      if (c.type !== KbmControlType.WHEEL) {
        return c;
      }
      const normalized = c.normalizedSectors();
      const updated = normalized.map((sector: KbmWheelSector): KbmWheelSector => {
        return sector.index === sectorIdx ? new KbmWheelSector(sectorIdx, binding) : sector;
      });
      return c.copy({ sectors: updated });
    });
  }

  updateWheelSectors(id: string, bindings: ReadonlyArray<KbmBinding | null>): KbmEditorState {
    return this.updateControl(id, (c: KbmControl): KbmControl => {
      if (c.type !== KbmControlType.WHEEL) {
        return c;
      }
      const sectors: KbmWheelSector[] = [];
      for (let i = 0; i < 6; i++) {
        const b = i < bindings.length ? bindings[i] : null;
        sectors.push(new KbmWheelSector(i, b));
      }
      return c.copy({ sectors });
    });
  }

  snap(
    id: string,
    x: number,
    y: number,
    widthDp: number,
    heightDp: number,
    radiusDp: number = 0,
  ): KbmSnap {
    let targetX = clampNumber(Number.isFinite(x) ? x : 50, KBM_MIN_X, KBM_MAX_X);
    let targetY = clampNumber(Number.isFinite(y) ? y : 50, KBM_MIN_Y, KBM_MAX_Y);
    const threshX = widthDp > 0 ? (SNAP_THRESHOLD_DP / widthDp) * 100 : 0;
    const threshY = heightDp > 0 ? (SNAP_THRESHOLD_DP / heightDp) * 100 : 0;

    const xAnchors: number[] = [50];
    const yAnchors: number[] = [50];
    for (let i = 0; i < this.controls.length; i++) {
      const other = this.controls[i];
      if (other.id === id) {
        continue;
      }
      xAnchors.push(other.x);
      yAnchors.push(other.y);
    }

    let guideX: number | null = null;
    let bestDx = Number.POSITIVE_INFINITY;
    for (let i = 0; i < xAnchors.length; i++) {
      const dx = Math.abs(targetX - xAnchors[i]);
      if (dx <= threshX && dx < bestDx) {
        bestDx = dx;
        guideX = xAnchors[i];
      }
    }
    if (guideX !== null) {
      targetX = guideX;
    }

    let guideY: number | null = null;
    let bestDy = Number.POSITIVE_INFINITY;
    for (let i = 0; i < yAnchors.length; i++) {
      const dy = Math.abs(targetY - yAnchors[i]);
      if (dy <= threshY && dy < bestDy) {
        bestDy = dy;
        guideY = yAnchors[i];
      }
    }
    if (guideY !== null) {
      targetY = guideY;
    }

    if (radiusDp > 0 && widthDp > 0 && heightDp > 0) {
      const clamped = clampControlPercent(targetX, targetY, radiusDp, widthDp, heightDp);
      if (Math.abs(clamped[0] - targetX) > 1e-4) {
        targetX = clamped[0];
        guideX = null;
      }
      if (Math.abs(clamped[1] - targetY) > 1e-4) {
        targetY = clamped[1];
        guideY = null;
      }
    }

    return {
      x: targetX,
      y: targetY,
      guideX,
      guideY,
    };
  }

  private updateControl(id: string, transform: (c: KbmControl) => KbmControl): KbmEditorState {
    let found = false;
    const next: KbmControl[] = this.controls.map((c: KbmControl): KbmControl => {
      if (c.id !== id) {
        return c;
      }
      found = true;
      return transform(c);
    });
    if (!found) {
      return this;
    }
    return this.commit(next, this.selectedId);
  }

  private commit(nextControls: KbmControl[], nextSelectedId: string | null): KbmEditorState {
    if (controlsEqual(this.controls, nextControls)) {
      return this;
    }
    const prefix = this.history.slice(0, this.index + 1).map((entry: KbmEditorHistoryEntry, idx: number): KbmEditorHistoryEntry => {
      if (idx === this.index && entry.selectedId === null && this.selectedId !== null) {
        return { controls: entry.controls, selectedId: this.selectedId };
      }
      return entry;
    });
    prefix.push({ controls: nextControls, selectedId: nextSelectedId });
    const maxLen = KBM_EDITOR_MAX_HISTORY + 1;
    const trimmed = prefix.length > maxLen ? prefix.slice(prefix.length - maxLen) : prefix;
    return new KbmEditorState(nextControls, trimmed, trimmed.length - 1, nextSelectedId);
  }

  static saver(profileId: string): KbmEditorSaver {
    return {
      save(state: KbmEditorState): string | null {
        const profiles: KbmProfile[] = state.history.map((entry: KbmEditorHistoryEntry, idx: number): KbmProfile => {
          return new KbmProfile({
            id: `snap_${idx}`,
            name: `snap_${idx}`,
            builtin: false,
            cameraMode: KbmCameraMode.FPS_LOOK,
            layouts: new KbmLayouts({ landscape: entry.controls }),
          });
        });
        const payload: SerializedEditorDraft = {
          v: 1,
          profileId,
          index: state.index,
          selectedId: state.selectedId,
          historySelectedIds: state.history.map((e: KbmEditorHistoryEntry): string | null => e.selectedId),
          profilesJson: VirtualKbmCodec.encodeCustomProfiles(profiles),
        };
        try {
          return JSON.stringify(payload);
        } catch (_err) {
          return null;
        }
      },
      restore(saved: string | null): KbmEditorState | null {
        if (saved === null || saved.length === 0) {
          return null;
        }
        try {
          const parsed: SerializedEditorDraft = JSON.parse(saved) as SerializedEditorDraft;
          if (parsed.v !== 1 || parsed.profileId !== profileId || typeof parsed.profilesJson !== 'string') {
            return null;
          }
          const profiles = VirtualKbmCodec.decodeCustomProfiles(parsed.profilesJson);
          if (profiles.length === 0) {
            return null;
          }
          const entries: KbmEditorHistoryEntry[] = profiles.map((p: KbmProfile, idx: number): KbmEditorHistoryEntry => {
            const selId =
              Array.isArray(parsed.historySelectedIds) && idx < parsed.historySelectedIds.length
                ? parsed.historySelectedIds[idx]
                : null;
            return {
              controls: p.layouts.landscape,
              selectedId: typeof selId === 'string' ? selId : null,
            };
          });
          const safeIndex = clampNumber(
            typeof parsed.index === 'number' ? Math.trunc(parsed.index) : entries.length - 1,
            0,
            entries.length - 1,
          );
          const sel = typeof parsed.selectedId === 'string' ? parsed.selectedId : null;
          return new KbmEditorState(entries[safeIndex].controls, entries, safeIndex, sel);
        } catch (_err) {
          return null;
        }
      },
    };
  }
}

/**
 * Whether look sensitivity has an effect on this profile (non-passthrough camera or any LOOK_ORB).
 */
export function canAdjustLookSensitivity(profile: KbmProfile): boolean {
  if (profile.cameraMode !== KbmCameraMode.PASSTHROUGH) {
    return true;
  }
  const hasLandscapeOrb = profile.layouts.landscape.some(
    (c: KbmControl): boolean => c.type === KbmControlType.LOOK_ORB,
  );
  if (hasLandscapeOrb) {
    return true;
  }
  return profile.layouts.portrait.some(
    (c: KbmControl): boolean => c.type === KbmControlType.LOOK_ORB,
  );
}

/**
 * Localized profile display name for built-in FPS / MMO templates, or custom profile name.
 */
export function kbmProfileDisplayName(profile: KbmProfile, strings: KbmStrings): string {
  if (profile.id === KBM_BUILTIN_FPS_ID) {
    return strings.templateFpsName;
  }
  if (profile.id === KBM_BUILTIN_MMO_ID) {
    return strings.templateMmoName;
  }
  return profile.name;
}

/**
 * Scaled font size (fp) for a KBM key/button label so short keys stay crisp and combos fit.
 */
export function kbmButtonLabelFontSizeSp(label: string, scale: number): number {
  const len = label.length;
  let base: number;
  if (len <= 1) {
    base = 17;
  } else if (len <= 3) {
    base = 12;
  } else if (len <= 5) {
    base = 10;
  } else if (len <= 7) {
    base = 8.5;
  } else {
    base = 7.5;
  }
  return base * scale;
}

/**
 * Resolves the cursor-unlock pill top-left offset inside the safe viewport.
 * Returns default top-right corner when [saved] is null.
 */
export function resolveKbmPillOffsetPx(
  saved: KbmPillPos | null,
  viewportW: number,
  viewportH: number,
  pillW: number,
  pillH: number,
  margin: number = PILL_SNAP_MARGIN_DP,
  defaultTopY: number = margin,
): [number, number] {
  const maxX = Math.max(margin, viewportW - pillW - margin);
  const maxY = Math.max(margin, viewportH - pillH - margin);
  if (saved === null) {
    return [maxX, Math.min(maxY, Math.max(margin, defaultTopY))];
  }
  const rawX = saved.x * Math.max(viewportW - pillW, 0);
  const rawY = saved.y * Math.max(viewportH - pillH, 0);
  return [
    clampNumber(rawX, margin, maxX),
    clampNumber(rawY, margin, maxY),
  ];
}

/**
 * Snaps the cursor-unlock pill horizontally to the nearer screen edge and normalizes to [0, 1].
 */
export function snapAndNormalizeKbmPillPos(
  x: number,
  y: number,
  viewportW: number,
  viewportH: number,
  pillW: number,
  pillH: number,
  margin: number = PILL_SNAP_MARGIN_DP,
): KbmPillPos {
  const availW = Math.max(viewportW - pillW, 1);
  const availH = Math.max(viewportH - pillH, 1);
  const maxX = Math.max(margin, viewportW - pillW - margin);
  const maxY = Math.max(margin, viewportH - pillH - margin);
  const center = x + pillW / 2;
  const snappedX = center < viewportW / 2 ? margin : maxX;
  const clampedY = clampNumber(y, margin, maxY);
  return {
    x: clampNumber(snappedX / availW, 0, 1),
    y: clampNumber(clampedY / availH, 0, 1),
  };
}

/**
 * Pre-populates armed modifiers only when [binding] is already a combo (mouse + modifiers or 2+ keys).
 */
export function initialArmedModifiers(binding: KbmBinding | null): Set<string> {
  const armed: Set<string> = new Set<string>();
  if (binding === null) {
    return armed;
  }
  const isCombo = binding.mouseAction !== null || binding.keyIds.length > 1;
  if (!isCombo) {
    return armed;
  }
  for (let i = 0; i < binding.keyIds.length; i++) {
    const id = binding.keyIds[i];
    if (KbmKeyCatalog.isModifierId(id)) {
      armed.add(id);
    }
  }
  return armed;
}

/**
 * Toggles a modifier in the armed set, ignoring non-modifiers and capping at [KBM_MAX_COMBO_KEYS - 1].
 */
export function toggleArmedModifier(armed: ReadonlySet<string>, modifierId: string): Set<string> {
  const next: Set<string> = new Set<string>(armed);
  if (!KbmKeyCatalog.isModifierId(modifierId)) {
    return next;
  }
  if (next.has(modifierId)) {
    next.delete(modifierId);
    return next;
  }
  if (next.size >= KBM_MAX_COMBO_KEYS - 1) {
    return next;
  }
  next.add(modifierId);
  return next;
}

/**
 * Updates both the armed modifier set and the active binding (if present) when a modifier chip is tapped.
 * When the 3-modifier cap blocks adding a 4th modifier, returns the original [binding] reference unchanged.
 */
export function toggleBindingModifier(
  binding: KbmBinding | null,
  armed: ReadonlySet<string>,
  modifierId: string,
): [KbmBinding | null, Set<string>] {
  const nextArmed = toggleArmedModifier(armed, modifierId);
  if (nextArmed.size === armed.size) {
    return [binding, nextArmed];
  }
  if (binding === null) {
    return [null, nextArmed];
  }
  if (binding.mouseAction !== null) {
    return [buildMouseComboBinding(binding, nextArmed, binding.mouseAction), nextArmed];
  }
  const nonMods = binding.keyIds.filter((id: string): boolean => !KbmKeyCatalog.isModifierId(id));
  if (nonMods.length > 0) {
    const raw: string[] = Array.from(nextArmed).concat(nonMods);
    const normalized = KbmKeyCatalog.normalizeComboKeyIds(raw, false);
    return [binding.copy({ keyIds: normalized, mouseAction: null }), nextArmed];
  }
  return [binding, nextArmed];
}

/**
 * Builds a normalized key-combo binding combining [armedModifiers] and [keyId], preserving label.
 */
export function buildKeyComboBinding(
  current: KbmBinding | null,
  armedModifiers: ReadonlySet<string>,
  keyId: string,
): KbmBinding {
  const raw: string[] = Array.from(armedModifiers);
  raw.push(keyId);
  const normalized = KbmKeyCatalog.normalizeComboKeyIds(raw, false);
  return new KbmBinding({
    keyIds: normalized,
    mouseAction: null,
    label: current !== null ? current.label : '',
  });
}

/**
 * Builds a normalized mouse-combo binding combining [armedModifiers] and [mouse], preserving label.
 */
export function buildMouseComboBinding(
  current: KbmBinding | null,
  armedModifiers: ReadonlySet<string>,
  mouse: KbmMouseAction,
): KbmBinding {
  const normalized = KbmKeyCatalog.normalizeComboKeyIds(Array.from(armedModifiers), true);
  return new KbmBinding({
    keyIds: normalized,
    mouseAction: mouse,
    label: current !== null ? current.label : '',
  });
}

export function formatKbmMultiplier(value: number): string {
  return `${value.toFixed(1)}×`;
}

export function formatKbmPercent(value: number): string {
  return `${Math.round(value * 100)}%`;
}

export function kbmEditorControlLabel(control: KbmControl): string {
  switch (control.type) {
    case KbmControlType.STICK:
      return 'WASD';
    case KbmControlType.LOOK_ORB:
      return 'LOOK';
    case KbmControlType.WHEEL:
      return 'WHEEL';
    case KbmControlType.KEY:
    case KbmControlType.FIRE_AIM: {
      const text = control.binding !== null ? control.binding.compactDisplayText() : '';
      return text.length > 0 ? text : '?';
    }
  }
}

export function kbmControlTypeName(strings: KbmStrings, type: KbmControlType): string {
  switch (type) {
    case KbmControlType.KEY:
      return strings.typeKey;
    case KbmControlType.FIRE_AIM:
      return strings.typeFireAim;
    case KbmControlType.LOOK_ORB:
      return strings.typeLookOrb;
    case KbmControlType.STICK:
      return strings.typeStick;
    case KbmControlType.WHEEL:
      return strings.typeWheel;
  }
}

export function kbmControlModeName(strings: KbmStrings, control: KbmControl): string {
  if (control.type === KbmControlType.STICK) {
    return control.stickMode === KbmStickMode.FIXED ? strings.stickFixed : strings.stickFree;
  }
  switch (control.triggerMode) {
    case KbmTriggerMode.TAP:
      return strings.triggerTap;
    case KbmTriggerMode.HOLD:
      return strings.triggerHold;
    case KbmTriggerMode.TOGGLE:
      return strings.triggerToggle;
    case KbmTriggerMode.TURBO:
      return strings.triggerTurbo;
  }
}

export function kbmControlHapticName(strings: KbmStrings, haptic: KbmControlHaptic): string {
  switch (haptic) {
    case KbmControlHaptic.OFF:
      return strings.hapticOff;
    case KbmControlHaptic.LIGHT:
      return strings.hapticLight;
    case KbmControlHaptic.MEDIUM:
      return strings.hapticMedium;
    case KbmControlHaptic.STRONG:
      return strings.hapticStrong;
  }
}
