import { HapticLevel } from '../model/Models';

function clampNumber(value: number, min: number, max: number): number {
  if (value < min) {
    return min;
  }
  if (value > max) {
    return max;
  }
  return value;
}

function parseFiniteFloat(raw: string | null | undefined): number | null {
  if (raw === null || raw === undefined) {
    return null;
  }
  const trimmed = raw.trim();
  if (trimmed.length === 0) {
    return null;
  }
  const parsed = Number(trimmed);
  return Number.isFinite(parsed) ? parsed : null;
}

function parseDirectHapticLevel(token: string): HapticLevel | null {
  switch (token.trim().toLowerCase()) {
    case 'off':
      return HapticLevel.OFF;
    case 'light':
      return HapticLevel.LIGHT;
    case 'medium':
      return HapticLevel.MEDIUM;
    case 'strong':
      return HapticLevel.STRONG;
    default:
      return null;
  }
}

function mapLegacyStyleAndStrength(styleToken: string | null, strength: number | null): HapticLevel {
  const normalizedStyle = styleToken !== null ? styleToken.trim().toLowerCase() : null;
  if (normalizedStyle === 'off') {
    return HapticLevel.OFF;
  }
  if (strength !== null && strength <= 0.01) {
    return HapticLevel.OFF;
  }
  if (normalizedStyle === 'soft') {
    return HapticLevel.LIGHT;
  }
  if (normalizedStyle === 'heavy') {
    return HapticLevel.STRONG;
  }
  return strength !== null && strength <= 0.35 ? HapticLevel.LIGHT : HapticLevel.MEDIUM;
}

/**
 * Editable control groups in the virtual gamepad overlay.
 * Each group can be dragged, scaled, or toggled visible independently, with
 * separate saved profiles for portrait and landscape orientations.
 */
export enum GamepadControlId {
  LEFT_STICK = 'left_stick',
  RIGHT_STICK = 'right_stick',
  DPAD = 'dpad',
  ABXY = 'abxy',
  LEFT_SHOULDERS = 'left_shoulders',
  RIGHT_SHOULDERS = 'right_shoulders',
  MENU_KEYS = 'menu_keys',
  L3 = 'l3',
  R3 = 'r3',
}

export const GAMEPAD_CONTROL_IDS: ReadonlyArray<GamepadControlId> = [
  GamepadControlId.LEFT_STICK,
  GamepadControlId.RIGHT_STICK,
  GamepadControlId.DPAD,
  GamepadControlId.ABXY,
  GamepadControlId.LEFT_SHOULDERS,
  GamepadControlId.RIGHT_SHOULDERS,
  GamepadControlId.MENU_KEYS,
  GamepadControlId.L3,
  GamepadControlId.R3,
];

export const HAPTIC_LEVEL_ENTRIES: ReadonlyArray<HapticLevel> = [
  HapticLevel.OFF,
  HapticLevel.LIGHT,
  HapticLevel.MEDIUM,
  HapticLevel.STRONG,
];

export function gamepadControlLabel(id: GamepadControlId, isZh: boolean): string {
  switch (id) {
    case GamepadControlId.LEFT_STICK:
      return isZh ? '左摇杆' : 'Left Stick';
    case GamepadControlId.RIGHT_STICK:
      return isZh ? '右摇杆' : 'Right Stick';
    case GamepadControlId.DPAD:
      return isZh ? '十字键' : 'D-Pad';
    case GamepadControlId.ABXY:
      return 'ABXY';
    case GamepadControlId.LEFT_SHOULDERS:
      return 'LT / LB';
    case GamepadControlId.RIGHT_SHOULDERS:
      return 'RB / RT';
    case GamepadControlId.MENU_KEYS:
      return 'BACK / START';
    case GamepadControlId.L3:
      return 'L3';
    case GamepadControlId.R3:
      return 'R3';
  }
}

export function isGamepadControlStick(id: GamepadControlId): boolean {
  return id === GamepadControlId.LEFT_STICK || id === GamepadControlId.RIGHT_STICK;
}

export function gamepadControlIdFromKey(key: string): GamepadControlId | null {
  for (let i = 0; i < GAMEPAD_CONTROL_IDS.length; i++) {
    const id = GAMEPAD_CONTROL_IDS[i];
    if (id === key) {
      return id;
    }
  }
  return null;
}

export interface ControlPlacementPatch {
  x?: number;
  y?: number;
  scale?: number;
  visible?: boolean;
  hapticLevel?: HapticLevel;
}

/**
 * Normalized placement and per-control haptic level inside the overlay canvas.
 * `x` and `y` represent the control center in `[0, 1]` of available width/height.
 */
export class ControlPlacement {
  static readonly MIN_SCALE: number = 0.6;
  static readonly MAX_SCALE: number = 1.6;

  readonly x: number;
  readonly y: number;
  readonly scale: number;
  readonly visible: boolean;
  readonly hapticLevel: HapticLevel;

  constructor(
    x: number,
    y: number,
    scale: number = 1.0,
    visible: boolean = true,
    hapticLevel: HapticLevel = HapticLevel.MEDIUM,
  ) {
    this.x = x;
    this.y = y;
    this.scale = scale;
    this.visible = visible;
    this.hapticLevel = hapticLevel;
  }

  copy(patch?: ControlPlacementPatch): ControlPlacement {
    return new ControlPlacement(
      patch !== undefined && patch.x !== undefined ? patch.x : this.x,
      patch !== undefined && patch.y !== undefined ? patch.y : this.y,
      patch !== undefined && patch.scale !== undefined ? patch.scale : this.scale,
      patch !== undefined && patch.visible !== undefined ? patch.visible : this.visible,
      patch !== undefined && patch.hapticLevel !== undefined ? patch.hapticLevel : this.hapticLevel,
    );
  }

  clamped(): ControlPlacement {
    return this.copy({
      x: clampNumber(this.x, 0.04, 0.96),
      y: clampNumber(this.y, 0.06, 0.94),
      scale: clampNumber(this.scale, ControlPlacement.MIN_SCALE, ControlPlacement.MAX_SCALE),
    });
  }
}

export interface VirtualGamepadLayoutConfigInit {
  alpha?: number;
  rumbleStrength?: number;
  lockTouch?: boolean;
  pureGamepadMode?: boolean;
  controls: ReadonlyMap<GamepadControlId, ControlPlacement>;
}

export interface VirtualGamepadLayoutConfigPatch {
  alpha?: number;
  rumbleStrength?: number;
  lockTouch?: boolean;
  pureGamepadMode?: boolean;
  controls?: ReadonlyMap<GamepadControlId, ControlPlacement>;
}

export class VirtualGamepadLayoutConfig {
  static readonly MIN_ALPHA: number = 0.0;
  static readonly MAX_ALPHA: number = 1.0;
  static readonly DEFAULT_ALPHA: number = 0.85;
  static readonly DEFAULT_RUMBLE_STRENGTH: number = 0.80;

  readonly alpha: number;
  readonly rumbleStrength: number;
  readonly lockTouch: boolean;
  readonly pureGamepadMode: boolean;
  readonly controls: Map<GamepadControlId, ControlPlacement>;

  constructor(init: VirtualGamepadLayoutConfigInit) {
    this.alpha = init.alpha !== undefined ? init.alpha : VirtualGamepadLayoutConfig.DEFAULT_ALPHA;
    this.rumbleStrength = init.rumbleStrength !== undefined
      ? init.rumbleStrength
      : VirtualGamepadLayoutConfig.DEFAULT_RUMBLE_STRENGTH;
    this.lockTouch = init.lockTouch !== undefined ? init.lockTouch : false;
    this.pureGamepadMode = init.pureGamepadMode !== undefined ? init.pureGamepadMode : false;
    this.controls = new Map<GamepadControlId, ControlPlacement>(init.controls);
  }

  get effectiveLockTouch(): boolean {
    return this.lockTouch || this.pureGamepadMode;
  }

  copy(patch?: VirtualGamepadLayoutConfigPatch): VirtualGamepadLayoutConfig {
    return new VirtualGamepadLayoutConfig({
      alpha: patch !== undefined && patch.alpha !== undefined ? patch.alpha : this.alpha,
      rumbleStrength: patch !== undefined && patch.rumbleStrength !== undefined ? patch.rumbleStrength : this.rumbleStrength,
      lockTouch: patch !== undefined && patch.lockTouch !== undefined ? patch.lockTouch : this.lockTouch,
      pureGamepadMode: patch !== undefined && patch.pureGamepadMode !== undefined ? patch.pureGamepadMode : this.pureGamepadMode,
      controls: patch !== undefined && patch.controls !== undefined ? patch.controls : this.controls,
    });
  }

  placement(id: GamepadControlId): ControlPlacement {
    const found = this.controls.get(id);
    if (found !== undefined) {
      return found;
    }
    const fallback = VirtualGamepadLayoutConfig.defaultLandscape().controls.get(id);
    if (fallback !== undefined) {
      return fallback;
    }
    return new ControlPlacement(0.5, 0.5);
  }

  withControl(id: GamepadControlId, placement: ControlPlacement): VirtualGamepadLayoutConfig {
    const next: Map<GamepadControlId, ControlPlacement> = new Map<GamepadControlId, ControlPlacement>(this.controls);
    next.set(id, placement.clamped());
    return this.copy({ controls: next });
  }

  /** Applies `level` uniformly to all 9 control groups (buttons, sticks, and hidden L3/R3). */
  withAllHaptics(level: HapticLevel): VirtualGamepadLayoutConfig {
    const next: Map<GamepadControlId, ControlPlacement> = new Map<GamepadControlId, ControlPlacement>();
    this.controls.forEach((p: ControlPlacement, id: GamepadControlId): void => {
      next.set(id, p.copy({ hapticLevel: level }));
    });
    return this.copy({ controls: next });
  }

  withAlpha(next: number): VirtualGamepadLayoutConfig {
    return this.copy({
      alpha: clampNumber(next, VirtualGamepadLayoutConfig.MIN_ALPHA, VirtualGamepadLayoutConfig.MAX_ALPHA),
    });
  }

  withRumbleStrength(next: number): VirtualGamepadLayoutConfig {
    return this.copy({
      rumbleStrength: clampNumber(next, 0, 1),
    });
  }

  toJson(): string {
    const parts: string[] = [
      `alpha=${this.alpha.toFixed(4)}`,
      `rumble_str=${this.rumbleStrength.toFixed(4)}`,
      `lock_touch=${this.lockTouch ? 1 : 0}`,
      `pure_gp=${this.pureGamepadMode ? 1 : 0}`,
    ];
    this.controls.forEach((p: ControlPlacement, id: GamepadControlId): void => {
      parts.push(
        `${id}=${p.x.toFixed(4)},${p.y.toFixed(4)},${p.scale.toFixed(4)},${p.visible ? 1 : 0},${p.hapticLevel}`,
      );
    });
    return parts.join(';');
  }

  /** Ergonomic thumb-arc layout for landscape / wide screens. */
  static defaultLandscape(): VirtualGamepadLayoutConfig {
    const controls: Map<GamepadControlId, ControlPlacement> = new Map<GamepadControlId, ControlPlacement>([
      [GamepadControlId.LEFT_SHOULDERS, new ControlPlacement(0.11, 0.24, 1.0, true, HapticLevel.STRONG)],
      [GamepadControlId.RIGHT_SHOULDERS, new ControlPlacement(0.89, 0.24, 1.0, true, HapticLevel.STRONG)],
      [GamepadControlId.LEFT_STICK, new ControlPlacement(0.11, 0.74, 1.0, true, HapticLevel.MEDIUM)],
      [GamepadControlId.DPAD, new ControlPlacement(0.27, 0.78, 0.95, true, HapticLevel.MEDIUM)],
      [GamepadControlId.RIGHT_STICK, new ControlPlacement(0.73, 0.78, 0.95, true, HapticLevel.MEDIUM)],
      [GamepadControlId.ABXY, new ControlPlacement(0.89, 0.74, 1.0, true, HapticLevel.MEDIUM)],
      [GamepadControlId.MENU_KEYS, new ControlPlacement(0.50, 0.90, 1.0, true, HapticLevel.LIGHT)],
      [GamepadControlId.L3, new ControlPlacement(0.08, 0.48, 0.95, false, HapticLevel.STRONG)],
      [GamepadControlId.R3, new ControlPlacement(0.92, 0.48, 0.95, false, HapticLevel.STRONG)],
    ]);
    return new VirtualGamepadLayoutConfig({
      alpha: VirtualGamepadLayoutConfig.DEFAULT_ALPHA,
      rumbleStrength: VirtualGamepadLayoutConfig.DEFAULT_RUMBLE_STRENGTH,
      lockTouch: false,
      pureGamepadMode: false,
      controls,
    });
  }

  /** Compact non-overlapping layout for portrait / narrow phones. */
  static defaultPortrait(): VirtualGamepadLayoutConfig {
    const controls: Map<GamepadControlId, ControlPlacement> = new Map<GamepadControlId, ControlPlacement>([
      [GamepadControlId.LEFT_SHOULDERS, new ControlPlacement(0.22, 0.14, 0.95, true, HapticLevel.STRONG)],
      [GamepadControlId.RIGHT_SHOULDERS, new ControlPlacement(0.78, 0.14, 0.95, true, HapticLevel.STRONG)],
      [GamepadControlId.MENU_KEYS, new ControlPlacement(0.50, 0.20, 0.95, true, HapticLevel.LIGHT)],
      [GamepadControlId.DPAD, new ControlPlacement(0.20, 0.71, 0.92, true, HapticLevel.MEDIUM)],
      [GamepadControlId.LEFT_STICK, new ControlPlacement(0.20, 0.88, 1.0, true, HapticLevel.MEDIUM)],
      [GamepadControlId.RIGHT_STICK, new ControlPlacement(0.80, 0.71, 0.90, true, HapticLevel.MEDIUM)],
      [GamepadControlId.ABXY, new ControlPlacement(0.80, 0.88, 1.0, true, HapticLevel.MEDIUM)],
      [GamepadControlId.L3, new ControlPlacement(0.45, 0.74, 0.90, false, HapticLevel.STRONG)],
      [GamepadControlId.R3, new ControlPlacement(0.55, 0.74, 0.90, false, HapticLevel.STRONG)],
    ]);
    return new VirtualGamepadLayoutConfig({
      alpha: VirtualGamepadLayoutConfig.DEFAULT_ALPHA,
      rumbleStrength: VirtualGamepadLayoutConfig.DEFAULT_RUMBLE_STRENGTH,
      lockTouch: false,
      pureGamepadMode: false,
      controls,
    });
  }

  static defaultFor(compact: boolean): VirtualGamepadLayoutConfig {
    return compact ? VirtualGamepadLayoutConfig.defaultPortrait() : VirtualGamepadLayoutConfig.defaultLandscape();
  }

  static fromJson(raw: string | null | undefined, compact: boolean): VirtualGamepadLayoutConfig {
    const base = VirtualGamepadLayoutConfig.defaultFor(compact);
    if (raw === null || raw === undefined || raw.trim().length === 0) {
      return base;
    }

    let alpha = base.alpha;
    let rumbleStrength = base.rumbleStrength;
    let lockTouch = base.lockTouch;
    let pureGamepadMode = base.pureGamepadMode;

    // Collect legacy global fields first so KV ordering never breaks migration.
    let legacyHaptic: boolean | null = null;
    let legacyHapticStrength: number | null = null;
    let legacyHapticStyle: string | null = null;
    let legacyStickEdge: boolean | null = null;
    const rawControls: Map<GamepadControlId, string[]> = new Map<GamepadControlId, string[]>();

    const entries = raw.split(';');
    for (let i = 0; i < entries.length; i++) {
      const entry = entries[i];
      const eq = entry.indexOf('=');
      if (eq <= 0) {
        continue;
      }
      const key = entry.substring(0, eq).trim();
      const value = entry.substring(eq + 1).trim();
      if (key === 'alpha') {
        const parsed = parseFiniteFloat(value);
        if (parsed !== null) {
          alpha = clampNumber(parsed, VirtualGamepadLayoutConfig.MIN_ALPHA, VirtualGamepadLayoutConfig.MAX_ALPHA);
        }
      } else if (key === 'haptic') {
        legacyHaptic = value === '1' || value.toLowerCase() === 'true';
      } else if (key === 'haptic_str') {
        const parsed = parseFiniteFloat(value);
        if (parsed !== null) {
          legacyHapticStrength = clampNumber(parsed, 0, 1);
        }
      } else if (key === 'rumble_str') {
        const parsed = parseFiniteFloat(value);
        if (parsed !== null) {
          rumbleStrength = clampNumber(parsed, 0, 1);
        }
      } else if (key === 'haptic_style') {
        legacyHapticStyle = value;
      } else if (key === 'stick_edge') {
        legacyStickEdge = value === '1' || value.toLowerCase() === 'true';
      } else if (key === 'lock_touch') {
        lockTouch = value === '1' || value.toLowerCase() === 'true';
      } else if (key === 'pure_gp') {
        pureGamepadMode = value === '1' || value.toLowerCase() === 'true';
      } else {
        const id = gamepadControlIdFromKey(key);
        if (id === null) {
          continue;
        }
        const parts = value.split(',');
        if (parts.length >= 4) {
          rawControls.set(id, parts);
        }
      }
    }

    const hasLegacyGlobal =
      legacyHaptic !== null ||
      legacyHapticStrength !== null ||
      legacyHapticStyle !== null ||
      legacyStickEdge !== null;

    const resolveLegacyGlobalLevel = (id: GamepadControlId, fallback: HapticLevel): HapticLevel => {
      if (!hasLegacyGlobal) {
        return fallback;
      }
      if (isGamepadControlStick(id) && legacyStickEdge === false) {
        return HapticLevel.OFF;
      }
      if (legacyHaptic === false) {
        return HapticLevel.OFF;
      }
      if (legacyHapticStrength !== null && legacyHapticStrength <= 0.01) {
        return HapticLevel.OFF;
      }
      if (legacyHapticStyle !== null && legacyHapticStyle.trim().toLowerCase() === 'off') {
        return HapticLevel.OFF;
      }
      if (legacyHapticStyle !== null || legacyHapticStrength !== null) {
        return mapLegacyStyleAndStrength(legacyHapticStyle, legacyHapticStrength);
      }
      return fallback;
    };

    const merged: Map<GamepadControlId, ControlPlacement> = new Map<GamepadControlId, ControlPlacement>(base.controls);
    for (let i = 0; i < GAMEPAD_CONTROL_IDS.length; i++) {
      const id = GAMEPAD_CONTROL_IDS[i];
      const fallback = merged.get(id)!;
      const parts = rawControls.get(id);
      if (parts === undefined) {
        if (hasLegacyGlobal) {
          merged.set(id, fallback.copy({ hapticLevel: resolveLegacyGlobalLevel(id, fallback.hapticLevel) }));
        }
        continue;
      }
      let resolvedLevel: HapticLevel;
      if (parts.length >= 5) {
        const direct = parseDirectHapticLevel(parts[4]);
        let strength: number | null = null;
        if (parts.length >= 6) {
          const parsedStrength = parseFiniteFloat(parts[5]);
          if (parsedStrength !== null) {
            strength = clampNumber(parsedStrength, 0, 1);
          }
        }
        if (direct !== null) {
          resolvedLevel = strength !== null && strength <= 0.01 ? HapticLevel.OFF : direct;
        } else {
          resolvedLevel = mapLegacyStyleAndStrength(parts[4], strength);
        }
      } else {
        resolvedLevel = resolveLegacyGlobalLevel(id, fallback.hapticLevel);
      }

      const xParsed = parseFiniteFloat(parts[0]);
      const yParsed = parseFiniteFloat(parts[1]);
      const scaleParsed = parseFiniteFloat(parts[2]);
      const visible = parts[3] === '1' || parts[3].toLowerCase() === 'true';
      merged.set(
        id,
        new ControlPlacement(
          xParsed !== null ? xParsed : fallback.x,
          yParsed !== null ? yParsed : fallback.y,
          scaleParsed !== null ? scaleParsed : fallback.scale,
          visible,
          resolvedLevel,
        ).clamped(),
      );
    }

    return new VirtualGamepadLayoutConfig({
      alpha,
      rumbleStrength,
      lockTouch,
      pureGamepadMode,
      controls: merged,
    });
  }
}

export interface VirtualGamepadPrefsStorage {
  getString(key: string, defaultValue: string | null): string | null;
  getFloat(key: string, defaultValue: number): number;
  putString?(key: string, value: string): void;
  putFloat?(key: string, value: number): void;
}

export class VirtualGamepadLayoutStore {
  static readonly PREFS_NAME: string = 'rc_virtual_gamepad_layout';
  static readonly KEY_PORTRAIT: string = 'layout_portrait_v1';
  static readonly KEY_LANDSCAPE: string = 'layout_landscape_v1';
  static readonly KEY_RUMBLE_STRENGTH: string = 'rumble_strength_v1';

  private static normalizedRumbleStrength(value: number): number {
    return Number.isFinite(value)
      ? clampNumber(value, 0, 1)
      : VirtualGamepadLayoutConfig.DEFAULT_RUMBLE_STRENGTH;
  }

  static load(storage: VirtualGamepadPrefsStorage, compact: boolean): VirtualGamepadLayoutConfig {
    const key = compact ? VirtualGamepadLayoutStore.KEY_PORTRAIT : VirtualGamepadLayoutStore.KEY_LANDSCAPE;
    const parsed = VirtualGamepadLayoutConfig.fromJson(storage.getString(key, null), compact);
    const sharedRumble = VirtualGamepadLayoutStore.normalizedRumbleStrength(
      storage.getFloat(VirtualGamepadLayoutStore.KEY_RUMBLE_STRENGTH, parsed.rumbleStrength),
    );
    return parsed.copy({ rumbleStrength: sharedRumble });
  }

  static save(
    storage: VirtualGamepadPrefsStorage,
    compact: boolean,
    config: VirtualGamepadLayoutConfig,
  ): number {
    const key = compact ? VirtualGamepadLayoutStore.KEY_PORTRAIT : VirtualGamepadLayoutStore.KEY_LANDSCAPE;
    const clamped = VirtualGamepadLayoutStore.normalizedRumbleStrength(config.rumbleStrength);
    if (storage.putString !== undefined) {
      storage.putString(key, config.copy({ rumbleStrength: clamped }).toJson());
    }
    if (storage.putFloat !== undefined) {
      storage.putFloat(VirtualGamepadLayoutStore.KEY_RUMBLE_STRENGTH, clamped);
    }
    return clamped;
  }

  static loadRumbleStrength(storage: VirtualGamepadPrefsStorage): number {
    return VirtualGamepadLayoutStore.normalizedRumbleStrength(
      storage.getFloat(
        VirtualGamepadLayoutStore.KEY_RUMBLE_STRENGTH,
        VirtualGamepadLayoutConfig.DEFAULT_RUMBLE_STRENGTH,
      ),
    );
  }
}

export interface UnifiedHapticSpec {
  readonly primitiveScale: number;
  readonly oneShotMs: number;
  readonly oneShotAmp: number;
  readonly basicFallbackMs: number;
}

export const UNIFIED_ONE_SHOT_MS: number = 15;

export function resolveUnifiedHapticSpec(
  level: HapticLevel,
  fixedOneShotMs: number = UNIFIED_ONE_SHOT_MS,
): UnifiedHapticSpec | null {
  switch (level) {
    case HapticLevel.OFF:
      return null;
    case HapticLevel.LIGHT:
      return {
        primitiveScale: 0.30,
        oneShotMs: fixedOneShotMs,
        oneShotAmp: 85,
        basicFallbackMs: 10,
      };
    case HapticLevel.MEDIUM:
      return {
        primitiveScale: 0.62,
        oneShotMs: fixedOneShotMs,
        oneShotAmp: 170,
        basicFallbackMs: 20,
      };
    case HapticLevel.STRONG:
      return {
        primitiveScale: 1.00,
        oneShotMs: fixedOneShotMs,
        oneShotAmp: 255,
        basicFallbackMs: 30,
      };
  }
}
