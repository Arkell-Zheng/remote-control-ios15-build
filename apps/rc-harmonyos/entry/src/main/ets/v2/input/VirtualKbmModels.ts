export const KBM_SCHEMA_VERSION: number = 2;
export const KBM_MAX_CONTROLS: number = 24;
export const KBM_MAX_SHARE_BYTES: number = 32 * 1024;
export const KBM_WHEEL_STEP: number = 120;

export const KBM_MIN_X: number = 4;
export const KBM_MAX_X: number = 96;
export const KBM_MIN_Y: number = 6;
export const KBM_MAX_Y: number = 94;
export const KBM_MIN_SCALE: number = 0.65;
export const KBM_MAX_SCALE: number = 1.50;
export const KBM_MIN_SENSITIVITY: number = 0.3;
export const KBM_MAX_SENSITIVITY: number = 3.0;
export const KBM_MIN_GYRO_SENSITIVITY: number = 0.2;
export const KBM_MAX_GYRO_SENSITIVITY: number = 3.0;
export const KBM_DEFAULT_GYRO_SENSITIVITY: number = 1.0;
export const KBM_MIN_OPACITY: number = 0.2;
export const KBM_MAX_OPACITY: number = 1.0;
export const KBM_MAX_PROFILE_NAME_LEN: number = 32;
export const KBM_MAX_LABEL_LEN: number = 12;
export const KBM_MAX_COMBO_KEYS: number = 4;
export const KBM_MIN_TURBO_RATE_HZ: number = 4;
export const KBM_MAX_TURBO_RATE_HZ: number = 12;
export const KBM_DEFAULT_TURBO_RATE_HZ: number = 8;

export const KBM_BUILTIN_FPS_ID: string = 'fps';
export const KBM_BUILTIN_MMO_ID: string = 'mmo';
export const KBM_DEFAULT_PROFILE_ID: string = KBM_BUILTIN_FPS_ID;

export const KBM_BUILTIN_IDS: ReadonlySet<string> = new Set<string>([
  KBM_BUILTIN_FPS_ID,
  KBM_BUILTIN_MMO_ID,
]);

const HOST_MOUSE_LEFT: number = 0;
const HOST_MOUSE_RIGHT: number = 1;
const HOST_MOUSE_MIDDLE: number = 2;

function clampNumber(value: number, min: number, max: number): number {
  if (value < min) {
    return min;
  }
  if (value > max) {
    return max;
  }
  return value;
}

export enum KbmCameraMode {
  FPS_LOOK = 'fps_look',
  MMO_BLANK_RMB = 'mmo_blank_rmb',
  PASSTHROUGH = 'passthrough',
}

export function kbmCameraModeFromWire(value: string | null | undefined): KbmCameraMode | null {
  switch (value) {
    case KbmCameraMode.FPS_LOOK:
      return KbmCameraMode.FPS_LOOK;
    case KbmCameraMode.MMO_BLANK_RMB:
      return KbmCameraMode.MMO_BLANK_RMB;
    case KbmCameraMode.PASSTHROUGH:
      return KbmCameraMode.PASSTHROUGH;
    default:
      return null;
  }
}

export enum KbmBlankTapMode {
  OFF = 'off',
  LEFT = 'left',
}

export function kbmBlankTapModeFromWire(value: string | null | undefined): KbmBlankTapMode | null {
  switch (value) {
    case KbmBlankTapMode.OFF:
      return KbmBlankTapMode.OFF;
    case KbmBlankTapMode.LEFT:
      return KbmBlankTapMode.LEFT;
    default:
      return null;
  }
}

export enum KbmGyroMode {
  OFF = 'off',
  ALWAYS = 'always',
  AIM_OR_FIRE = 'aim_or_fire',
}

export function kbmGyroModeFromWire(value: string | null | undefined): KbmGyroMode | null {
  switch (value) {
    case KbmGyroMode.OFF:
      return KbmGyroMode.OFF;
    case KbmGyroMode.ALWAYS:
      return KbmGyroMode.ALWAYS;
    case KbmGyroMode.AIM_OR_FIRE:
      return KbmGyroMode.AIM_OR_FIRE;
    default:
      return null;
  }
}

export enum KbmControlHaptic {
  OFF = 'off',
  LIGHT = 'light',
  MEDIUM = 'medium',
  STRONG = 'strong',
}

export function kbmControlHapticFromWire(value: string | null | undefined): KbmControlHaptic | null {
  switch (value) {
    case 'follow':
      return KbmControlHaptic.MEDIUM;
    case KbmControlHaptic.OFF:
      return KbmControlHaptic.OFF;
    case KbmControlHaptic.LIGHT:
      return KbmControlHaptic.LIGHT;
    case KbmControlHaptic.MEDIUM:
      return KbmControlHaptic.MEDIUM;
    case KbmControlHaptic.STRONG:
      return KbmControlHaptic.STRONG;
    default:
      return null;
  }
}

export enum KbmControlType {
  KEY = 'key',
  FIRE_AIM = 'fire_aim',
  LOOK_ORB = 'look_orb',
  STICK = 'stick',
  WHEEL = 'wheel',
}

export function kbmControlTypeFromWire(value: string | null | undefined): KbmControlType | null {
  switch (value) {
    case KbmControlType.KEY:
      return KbmControlType.KEY;
    case KbmControlType.FIRE_AIM:
      return KbmControlType.FIRE_AIM;
    case KbmControlType.LOOK_ORB:
      return KbmControlType.LOOK_ORB;
    case KbmControlType.STICK:
      return KbmControlType.STICK;
    case KbmControlType.WHEEL:
      return KbmControlType.WHEEL;
    default:
      return null;
  }
}

export enum KbmTriggerMode {
  TAP = 'tap',
  HOLD = 'hold',
  TOGGLE = 'toggle',
  TURBO = 'turbo',
}

export function kbmTriggerModeFromWire(value: string | null | undefined): KbmTriggerMode | null {
  switch (value) {
    case KbmTriggerMode.TAP:
      return KbmTriggerMode.TAP;
    case KbmTriggerMode.HOLD:
      return KbmTriggerMode.HOLD;
    case KbmTriggerMode.TOGGLE:
      return KbmTriggerMode.TOGGLE;
    case KbmTriggerMode.TURBO:
      return KbmTriggerMode.TURBO;
    default:
      return null;
  }
}

export enum KbmStickMode {
  FIXED = 'fixed',
  FREE = 'free',
}

export function kbmStickModeFromWire(value: string | null | undefined): KbmStickMode | null {
  switch (value) {
    case KbmStickMode.FIXED:
      return KbmStickMode.FIXED;
    case KbmStickMode.FREE:
      return KbmStickMode.FREE;
    default:
      return null;
  }
}

export enum KbmMouseAction {
  LMB = 'LMB',
  RMB = 'RMB',
  MMB = 'MMB',
  WHEEL_UP = 'WheelUp',
  WHEEL_DOWN = 'WheelDown',
}

export interface KbmMouseActionMeta {
  readonly wire: string;
  readonly wireButton: number | null;
  readonly wheelDelta: number | null;
  readonly shortLabel: string;
}

const MOUSE_ACTION_META: Map<KbmMouseAction, KbmMouseActionMeta> = new Map<KbmMouseAction, KbmMouseActionMeta>([
  [KbmMouseAction.LMB, { wire: 'LMB', wireButton: HOST_MOUSE_LEFT, wheelDelta: null, shortLabel: 'LMB' }],
  [KbmMouseAction.RMB, { wire: 'RMB', wireButton: HOST_MOUSE_RIGHT, wheelDelta: null, shortLabel: 'RMB' }],
  [KbmMouseAction.MMB, { wire: 'MMB', wireButton: HOST_MOUSE_MIDDLE, wheelDelta: null, shortLabel: 'MMB' }],
  [KbmMouseAction.WHEEL_UP, { wire: 'WheelUp', wireButton: null, wheelDelta: KBM_WHEEL_STEP, shortLabel: 'Whl+' }],
  [KbmMouseAction.WHEEL_DOWN, { wire: 'WheelDown', wireButton: null, wheelDelta: -KBM_WHEEL_STEP, shortLabel: 'Whl-' }],
]);

export function kbmMouseActionMeta(action: KbmMouseAction): KbmMouseActionMeta {
  const meta = MOUSE_ACTION_META.get(action);
  if (meta !== undefined) {
    return meta;
  }
  return { wire: 'LMB', wireButton: HOST_MOUSE_LEFT, wheelDelta: null, shortLabel: 'LMB' };
}

export function kbmMouseActionFromWire(value: string | null | undefined): KbmMouseAction | null {
  switch (value) {
    case KbmMouseAction.LMB:
      return KbmMouseAction.LMB;
    case KbmMouseAction.RMB:
      return KbmMouseAction.RMB;
    case KbmMouseAction.MMB:
      return KbmMouseAction.MMB;
    case KbmMouseAction.WHEEL_UP:
      return KbmMouseAction.WHEEL_UP;
    case KbmMouseAction.WHEEL_DOWN:
      return KbmMouseAction.WHEEL_DOWN;
    default:
      return null;
  }
}

export interface KbmBindingInit {
  keyIds?: string[];
  mouseAction?: KbmMouseAction | null;
  label?: string;
}

export class KbmBinding {
  readonly keyIds: string[];
  readonly mouseAction: KbmMouseAction | null;
  readonly label: string;

  constructor(init?: KbmBindingInit) {
    this.keyIds = init !== undefined && init.keyIds !== undefined ? init.keyIds.slice() : [];
    this.mouseAction = init !== undefined && init.mouseAction !== undefined ? init.mouseAction : null;
    this.label = init !== undefined && init.label !== undefined ? init.label : '';
  }

  copy(patch?: KbmBindingInit): KbmBinding {
    return new KbmBinding({
      keyIds: patch !== undefined && patch.keyIds !== undefined ? patch.keyIds : this.keyIds,
      mouseAction: patch !== undefined && patch.mouseAction !== undefined ? patch.mouseAction : this.mouseAction,
      label: patch !== undefined && patch.label !== undefined ? patch.label : this.label,
    });
  }

  isEmpty(): boolean {
    return this.keyIds.length === 0 && this.mouseAction === null;
  }

  displayText(): string {
    const trimmed = this.label.trim();
    if (trimmed.length > 0) {
      return trimmed;
    }
    const normalized = KbmKeyCatalog.normalizeComboKeyIds(this.keyIds, this.mouseAction !== null);
    const segments: string[] = normalized.map((id: string): string => KbmKeyCatalog.shortLabel(id));
    if (this.mouseAction !== null) {
      segments.push(kbmMouseActionMeta(this.mouseAction).shortLabel);
    }
    return segments.join('+');
  }

  compactDisplayText(maxLen: number = 8): string {
    const trimmed = this.label.trim();
    if (trimmed.length > 0) {
      return trimmed;
    }
    const full = this.displayText();
    if (full.length <= maxLen) {
      return full;
    }
    const normalized = KbmKeyCatalog.normalizeComboKeyIds(this.keyIds, this.mouseAction !== null);
    const segments: string[] = normalized.map((id: string): string => KbmKeyCatalog.compactModifierLabel(id));
    if (this.mouseAction !== null) {
      segments.push(kbmMouseActionMeta(this.mouseAction).shortLabel);
    }
    return segments.join('+');
  }
}

export class KbmWheelSector {
  readonly index: number;
  readonly binding: KbmBinding | null;

  constructor(index: number, binding: KbmBinding | null = null) {
    this.index = index;
    this.binding = binding;
  }
}

export interface KbmControlInit {
  id: string;
  type: KbmControlType;
  x: number;
  y: number;
  scale?: number;
  binding?: KbmBinding | null;
  triggerMode?: KbmTriggerMode;
  stickMode?: KbmStickMode;
  sectors?: KbmWheelSector[];
  turboRateHz?: number;
  haptic?: KbmControlHaptic;
}

export interface KbmControlPatch {
  id?: string;
  type?: KbmControlType;
  x?: number;
  y?: number;
  scale?: number;
  binding?: KbmBinding | null;
  triggerMode?: KbmTriggerMode;
  stickMode?: KbmStickMode;
  sectors?: KbmWheelSector[];
  turboRateHz?: number;
  haptic?: KbmControlHaptic;
}

export class KbmControl {
  readonly id: string;
  readonly type: KbmControlType;
  readonly x: number;
  readonly y: number;
  readonly scale: number;
  readonly binding: KbmBinding | null;
  readonly triggerMode: KbmTriggerMode;
  readonly stickMode: KbmStickMode;
  readonly sectors: KbmWheelSector[];
  readonly turboRateHz: number;
  readonly haptic: KbmControlHaptic;

  constructor(init: KbmControlInit) {
    this.id = init.id;
    this.type = init.type;
    this.x = init.x;
    this.y = init.y;
    this.scale = init.scale !== undefined ? init.scale : 1;
    this.binding = init.binding !== undefined ? init.binding : null;
    this.triggerMode = init.triggerMode !== undefined ? init.triggerMode : KbmTriggerMode.HOLD;
    this.stickMode = init.stickMode !== undefined ? init.stickMode : KbmStickMode.FIXED;
    this.sectors = init.sectors !== undefined ? init.sectors.slice() : [];
    this.turboRateHz = init.turboRateHz !== undefined ? init.turboRateHz : KBM_DEFAULT_TURBO_RATE_HZ;
    this.haptic = init.haptic !== undefined ? init.haptic : KbmControlHaptic.MEDIUM;
  }

  copy(patch?: KbmControlPatch): KbmControl {
    return new KbmControl({
      id: patch !== undefined && patch.id !== undefined ? patch.id : this.id,
      type: patch !== undefined && patch.type !== undefined ? patch.type : this.type,
      x: patch !== undefined && patch.x !== undefined ? patch.x : this.x,
      y: patch !== undefined && patch.y !== undefined ? patch.y : this.y,
      scale: patch !== undefined && patch.scale !== undefined ? patch.scale : this.scale,
      binding: patch !== undefined && patch.binding !== undefined ? patch.binding : this.binding,
      triggerMode: patch !== undefined && patch.triggerMode !== undefined ? patch.triggerMode : this.triggerMode,
      stickMode: patch !== undefined && patch.stickMode !== undefined ? patch.stickMode : this.stickMode,
      sectors: patch !== undefined && patch.sectors !== undefined ? patch.sectors : this.sectors,
      turboRateHz: patch !== undefined && patch.turboRateHz !== undefined ? patch.turboRateHz : this.turboRateHz,
      haptic: patch !== undefined && patch.haptic !== undefined ? patch.haptic : this.haptic,
    });
  }

  clamped(): KbmControl {
    return this.copy({
      x: clampNumber(Number.isFinite(this.x) ? this.x : 50, KBM_MIN_X, KBM_MAX_X),
      y: clampNumber(Number.isFinite(this.y) ? this.y : 50, KBM_MIN_Y, KBM_MAX_Y),
      scale: clampNumber(Number.isFinite(this.scale) ? this.scale : 1, KBM_MIN_SCALE, KBM_MAX_SCALE),
      turboRateHz: clampNumber(Math.trunc(this.turboRateHz), KBM_MIN_TURBO_RATE_HZ, KBM_MAX_TURBO_RATE_HZ),
    });
  }

  normalizedSectors(): KbmWheelSector[] {
    const byIdx: Map<number, KbmWheelSector> = new Map<number, KbmWheelSector>();
    for (let i = 0; i < this.sectors.length; i++) {
      const sector = this.sectors[i];
      byIdx.set(sector.index, sector);
    }
    const result: KbmWheelSector[] = [];
    for (let idx = 0; idx < 6; idx++) {
      const found = byIdx.get(idx);
      result.push(found !== undefined ? found : new KbmWheelSector(idx, null));
    }
    return result;
  }
}

export function baseDiameterDp(control: KbmControl): number {
  switch (control.type) {
    case KbmControlType.STICK:
      return 118;
    case KbmControlType.FIRE_AIM:
    case KbmControlType.LOOK_ORB:
      return 64;
    case KbmControlType.KEY:
    case KbmControlType.WHEEL:
      return 48;
  }
}

export function clampControlPercent(
  xPct: number,
  yPct: number,
  radiusPx: number,
  widthPx: number,
  heightPx: number,
): [number, number] {
  const safeRadius = Number.isFinite(radiusPx) ? Math.max(radiusPx, 0) : 0;
  let clampedX: number;
  if (!Number.isFinite(widthPx) || widthPx <= 2 * safeRadius) {
    clampedX = 50;
  } else {
    const cx = clampNumber(((Number.isFinite(xPct) ? xPct : 50) / 100) * widthPx, safeRadius, widthPx - safeRadius);
    clampedX = clampNumber((cx / widthPx) * 100, 0, 100);
  }
  let clampedY: number;
  if (!Number.isFinite(heightPx) || heightPx <= 2 * safeRadius) {
    clampedY = 50;
  } else {
    const cy = clampNumber(((Number.isFinite(yPct) ? yPct : 50) / 100) * heightPx, safeRadius, heightPx - safeRadius);
    clampedY = clampNumber((cy / heightPx) * 100, 0, 100);
  }
  return [clampedX, clampedY];
}

export interface KbmLayoutsInit {
  landscape?: KbmControl[];
  portrait?: KbmControl[];
}

export class KbmLayouts {
  readonly landscape: KbmControl[];
  readonly portrait: KbmControl[];

  constructor(init?: KbmLayoutsInit) {
    this.landscape = init !== undefined && init.landscape !== undefined ? init.landscape.slice() : [];
    this.portrait = init !== undefined && init.portrait !== undefined ? init.portrait.slice() : [];
  }

  forOrientation(isPortrait: boolean): KbmControl[] {
    return isPortrait ? this.portrait : this.landscape;
  }

  withOrientation(isPortrait: boolean, controls: KbmControl[]): KbmLayouts {
    return isPortrait
      ? new KbmLayouts({ landscape: this.landscape, portrait: controls })
      : new KbmLayouts({ landscape: controls, portrait: this.portrait });
  }
}

export interface KbmPillPos {
  readonly x: number;
  readonly y: number;
}

export interface KbmPillPositionsInit {
  landscape?: KbmPillPos | null;
  portrait?: KbmPillPos | null;
}

export class KbmPillPositions {
  readonly landscape: KbmPillPos | null;
  readonly portrait: KbmPillPos | null;

  constructor(init?: KbmPillPositionsInit) {
    this.landscape = init !== undefined && init.landscape !== undefined ? init.landscape : null;
    this.portrait = init !== undefined && init.portrait !== undefined ? init.portrait : null;
  }

  forOrientation(isPortrait: boolean): KbmPillPos | null {
    return isPortrait ? this.portrait : this.landscape;
  }

  withOrientation(isPortrait: boolean, pos: KbmPillPos | null): KbmPillPositions {
    return isPortrait
      ? new KbmPillPositions({ landscape: this.landscape, portrait: pos })
      : new KbmPillPositions({ landscape: pos, portrait: this.portrait });
  }
}

export interface KbmProfileInit {
  id: string;
  name: string;
  builtin: boolean;
  cameraMode: KbmCameraMode;
  sensitivity?: number;
  opacity?: number;
  layouts?: KbmLayouts;
  blankTapMode?: KbmBlankTapMode;
  gyroMode?: KbmGyroMode;
  gyroSensitivity?: number;
}

export interface KbmProfilePatch {
  id?: string;
  name?: string;
  builtin?: boolean;
  cameraMode?: KbmCameraMode;
  sensitivity?: number;
  opacity?: number;
  layouts?: KbmLayouts;
  blankTapMode?: KbmBlankTapMode;
  gyroMode?: KbmGyroMode;
  gyroSensitivity?: number;
}

export class KbmProfile {
  readonly id: string;
  readonly name: string;
  readonly builtin: boolean;
  readonly cameraMode: KbmCameraMode;
  readonly sensitivity: number;
  readonly opacity: number;
  readonly layouts: KbmLayouts;
  readonly blankTapMode: KbmBlankTapMode;
  readonly gyroMode: KbmGyroMode;
  readonly gyroSensitivity: number;

  constructor(init: KbmProfileInit) {
    this.id = init.id;
    this.name = init.name;
    this.builtin = init.builtin;
    this.cameraMode = init.cameraMode;
    this.sensitivity = init.sensitivity !== undefined ? init.sensitivity : 1.0;
    this.opacity = init.opacity !== undefined ? init.opacity : 0.75;
    this.layouts = init.layouts !== undefined ? init.layouts : new KbmLayouts();
    this.blankTapMode = init.blankTapMode !== undefined ? init.blankTapMode : KbmBlankTapMode.OFF;
    this.gyroMode = init.gyroMode !== undefined ? init.gyroMode : KbmGyroMode.OFF;
    this.gyroSensitivity = init.gyroSensitivity !== undefined ? init.gyroSensitivity : KBM_DEFAULT_GYRO_SENSITIVITY;
  }

  copy(patch?: KbmProfilePatch): KbmProfile {
    return new KbmProfile({
      id: patch !== undefined && patch.id !== undefined ? patch.id : this.id,
      name: patch !== undefined && patch.name !== undefined ? patch.name : this.name,
      builtin: patch !== undefined && patch.builtin !== undefined ? patch.builtin : this.builtin,
      cameraMode: patch !== undefined && patch.cameraMode !== undefined ? patch.cameraMode : this.cameraMode,
      sensitivity: patch !== undefined && patch.sensitivity !== undefined ? patch.sensitivity : this.sensitivity,
      opacity: patch !== undefined && patch.opacity !== undefined ? patch.opacity : this.opacity,
      layouts: patch !== undefined && patch.layouts !== undefined ? patch.layouts : this.layouts,
      blankTapMode: patch !== undefined && patch.blankTapMode !== undefined ? patch.blankTapMode : this.blankTapMode,
      gyroMode: patch !== undefined && patch.gyroMode !== undefined ? patch.gyroMode : this.gyroMode,
      gyroSensitivity: patch !== undefined && patch.gyroSensitivity !== undefined
        ? patch.gyroSensitivity
        : this.gyroSensitivity,
    });
  }

  clamped(): KbmProfile {
    const landscapeClamped: KbmControl[] = this.layouts.landscape
      .slice(0, KBM_MAX_CONTROLS)
      .map((c: KbmControl): KbmControl => c.clamped());
    const portraitClamped: KbmControl[] = this.layouts.portrait
      .slice(0, KBM_MAX_CONTROLS)
      .map((c: KbmControl): KbmControl => c.clamped());
    return this.copy({
      sensitivity: clampNumber(
        Number.isFinite(this.sensitivity) ? this.sensitivity : 1.0,
        KBM_MIN_SENSITIVITY,
        KBM_MAX_SENSITIVITY,
      ),
      opacity: clampNumber(
        Number.isFinite(this.opacity) ? this.opacity : 0.75,
        KBM_MIN_OPACITY,
        KBM_MAX_OPACITY,
      ),
      layouts: new KbmLayouts({
        landscape: landscapeClamped,
        portrait: portraitClamped,
      }),
      gyroSensitivity: clampNumber(
        Number.isFinite(this.gyroSensitivity) ? this.gyroSensitivity : KBM_DEFAULT_GYRO_SENSITIVITY,
        KBM_MIN_GYRO_SENSITIVITY,
        KBM_MAX_GYRO_SENSITIVITY,
      ),
    });
  }
}

export interface KbmKeySpec {
  readonly id: string;
  readonly scan: number;
  readonly shortLabel: string;
  readonly isModifier: boolean;
}

export interface KbmComboPreset {
  readonly label: string;
  readonly keyIds: string[];
}

function makeKeySpec(id: string, scan: number, shortLabel: string, isModifier: boolean = false): KbmKeySpec {
  return { id, scan, shortLabel, isModifier };
}

/**
 * Single source of truth for Windows Set-1 scan codes and 2-Tab Visual Key Picker groups.
 */
export class KbmKeyCatalog {
  static readonly SCAN_W: number = 0x11;
  static readonly SCAN_A: number = 0x1E;
  static readonly SCAN_S: number = 0x1F;
  static readonly SCAN_D: number = 0x20;

  static readonly allKeys: ReadonlyArray<KbmKeySpec> = [
    // Modifiers
    makeKeySpec('Ctrl', 0x1D, 'Ctrl', true),
    makeKeySpec('Shift', 0x2A, 'Shift', true),
    makeKeySpec('Alt', 0x38, 'Alt', true),
    makeKeySpec('Win', 0xE05B, 'Win', true),
    // Core control & whitespace
    makeKeySpec('Esc', 0x01, 'Esc'),
    makeKeySpec('Tab', 0x0F, 'Tab'),
    makeKeySpec('Caps', 0x3A, 'Caps'),
    makeKeySpec('Space', 0x39, 'Space'),
    makeKeySpec('Enter', 0x1C, 'Enter'),
    makeKeySpec('Bksp', 0x0E, 'Bksp'),
    // Digits
    makeKeySpec('1', 0x02, '1'),
    makeKeySpec('2', 0x03, '2'),
    makeKeySpec('3', 0x04, '3'),
    makeKeySpec('4', 0x05, '4'),
    makeKeySpec('5', 0x06, '5'),
    makeKeySpec('6', 0x07, '6'),
    makeKeySpec('7', 0x08, '7'),
    makeKeySpec('8', 0x09, '8'),
    makeKeySpec('9', 0x0A, '9'),
    makeKeySpec('0', 0x0B, '0'),
    // Letters (QWERTY scan order)
    makeKeySpec('Q', 0x10, 'Q'),
    makeKeySpec('W', 0x11, 'W'),
    makeKeySpec('E', 0x12, 'E'),
    makeKeySpec('R', 0x13, 'R'),
    makeKeySpec('T', 0x14, 'T'),
    makeKeySpec('Y', 0x15, 'Y'),
    makeKeySpec('U', 0x16, 'U'),
    makeKeySpec('I', 0x17, 'I'),
    makeKeySpec('O', 0x18, 'O'),
    makeKeySpec('P', 0x19, 'P'),
    makeKeySpec('A', 0x1E, 'A'),
    makeKeySpec('S', 0x1F, 'S'),
    makeKeySpec('D', 0x20, 'D'),
    makeKeySpec('F', 0x21, 'F'),
    makeKeySpec('G', 0x22, 'G'),
    makeKeySpec('H', 0x23, 'H'),
    makeKeySpec('J', 0x24, 'J'),
    makeKeySpec('K', 0x25, 'K'),
    makeKeySpec('L', 0x26, 'L'),
    makeKeySpec('Z', 0x2C, 'Z'),
    makeKeySpec('X', 0x2D, 'X'),
    makeKeySpec('C', 0x2E, 'C'),
    makeKeySpec('V', 0x2F, 'V'),
    makeKeySpec('B', 0x30, 'B'),
    makeKeySpec('N', 0x31, 'N'),
    makeKeySpec('M', 0x32, 'M'),
    // Punctuation / symbols
    makeKeySpec('Grave', 0x29, '`'),
    makeKeySpec('Minus', 0x0C, '-'),
    makeKeySpec('Equal', 0x0D, '='),
    makeKeySpec('LBracket', 0x1A, '['),
    makeKeySpec('RBracket', 0x1B, ']'),
    makeKeySpec('Backslash', 0x2B, '\\'),
    makeKeySpec('Semicolon', 0x27, ';'),
    makeKeySpec('Quote', 0x28, "'"),
    makeKeySpec('Comma', 0x33, ','),
    makeKeySpec('Period', 0x34, '.'),
    makeKeySpec('Slash', 0x35, '/'),
    // Function keys
    makeKeySpec('F1', 0x3B, 'F1'),
    makeKeySpec('F2', 0x3C, 'F2'),
    makeKeySpec('F3', 0x3D, 'F3'),
    makeKeySpec('F4', 0x3E, 'F4'),
    makeKeySpec('F5', 0x3F, 'F5'),
    makeKeySpec('F6', 0x40, 'F6'),
    makeKeySpec('F7', 0x41, 'F7'),
    makeKeySpec('F8', 0x42, 'F8'),
    makeKeySpec('F9', 0x43, 'F9'),
    makeKeySpec('F10', 0x44, 'F10'),
    makeKeySpec('F11', 0x57, 'F11'),
    makeKeySpec('F12', 0x58, 'F12'),
    // Navigation & editing
    makeKeySpec('Ins', 0xE052, 'Ins'),
    makeKeySpec('Del', 0xE053, 'Del'),
    makeKeySpec('Home', 0xE047, 'Home'),
    makeKeySpec('End', 0xE04F, 'End'),
    makeKeySpec('PgUp', 0xE049, 'PgUp'),
    makeKeySpec('PgDn', 0xE051, 'PgDn'),
    makeKeySpec('Up', 0xE048, '↑'),
    makeKeySpec('Down', 0xE050, '↓'),
    makeKeySpec('Left', 0xE04B, '←'),
    makeKeySpec('Right', 0xE04D, '→'),
  ];

  private static readonly byId: Map<string, KbmKeySpec> = KbmKeyCatalog.buildById();
  private static readonly byScan: Map<number, KbmKeySpec> = KbmKeyCatalog.buildByScan();

  private static buildById(): Map<string, KbmKeySpec> {
    const map: Map<string, KbmKeySpec> = new Map<string, KbmKeySpec>();
    for (let i = 0; i < KbmKeyCatalog.allKeys.length; i++) {
      const k = KbmKeyCatalog.allKeys[i];
      map.set(k.id, k);
    }
    return map;
  }

  private static buildByScan(): Map<number, KbmKeySpec> {
    const map: Map<number, KbmKeySpec> = new Map<number, KbmKeySpec>();
    for (let i = 0; i < KbmKeyCatalog.allKeys.length; i++) {
      const k = KbmKeyCatalog.allKeys[i];
      map.set(k.scan, k);
    }
    return map;
  }

  static readonly modifierIds: ReadonlyArray<string> = ['Ctrl', 'Shift', 'Alt', 'Win'];

  static readonly commonGameKeyIds: ReadonlyArray<string> = [
    'W', 'A', 'S', 'D', 'Space', 'Shift', 'Ctrl', 'Alt',
    'E', 'F', 'R', 'Q', 'Z', 'C', 'V', 'G', 'Tab', 'Esc',
    '1', '2', '3', '4', '5', '6',
  ];

  static readonly commonCombos: ReadonlyArray<KbmComboPreset> = [
    { label: 'Ctrl+C', keyIds: ['Ctrl', 'C'] },
    { label: 'Ctrl+V', keyIds: ['Ctrl', 'V'] },
    { label: 'Ctrl+Z', keyIds: ['Ctrl', 'Z'] },
    { label: 'Ctrl+F', keyIds: ['Ctrl', 'F'] },
    { label: 'Alt+Tab', keyIds: ['Alt', 'Tab'] },
  ];

  static readonly fullKeyboardRows: ReadonlyArray<ReadonlyArray<string>> = [
    ['Esc', 'F1', 'F2', 'F3', 'F4', 'F5', 'F6', 'F7', 'F8', 'F9', 'F10', 'F11', 'F12'],
    ['1', '2', '3', '4', '5', '6', '7', '8', '9', '0', 'Minus', 'Equal', 'Bksp'],
    ['Tab', 'Q', 'W', 'E', 'R', 'T', 'Y', 'U', 'I', 'O', 'P', 'LBracket', 'RBracket'],
    ['Caps', 'A', 'S', 'D', 'F', 'G', 'H', 'J', 'K', 'L', 'Semicolon', 'Quote', 'Enter'],
    ['Shift', 'Z', 'X', 'C', 'V', 'B', 'N', 'M', 'Comma', 'Period', 'Slash', 'Up'],
    ['Ctrl', 'Win', 'Alt', 'Space', 'Ins', 'Del', 'Home', 'End', 'PgUp', 'PgDn', 'Left', 'Down', 'Right'],
  ];

  static idToScan(id: string): number | null {
    const spec = KbmKeyCatalog.byId.get(id);
    return spec !== undefined ? spec.scan : null;
  }

  static scanToId(scan: number): string | null {
    const spec = KbmKeyCatalog.byScan.get(scan);
    return spec !== undefined ? spec.id : null;
  }

  static shortLabel(id: string): string {
    const spec = KbmKeyCatalog.byId.get(id);
    return spec !== undefined ? spec.shortLabel : id;
  }

  static compactModifierLabel(id: string): string {
    switch (id) {
      case 'Ctrl':
        return 'C';
      case 'Shift':
        return 'S';
      case 'Alt':
        return 'A';
      case 'Win':
        return 'W';
      default:
        return KbmKeyCatalog.shortLabel(id);
    }
  }

  static isValidKeyId(id: string): boolean {
    return KbmKeyCatalog.byId.has(id);
  }

  static isModifierId(id: string): boolean {
    const spec = KbmKeyCatalog.byId.get(id);
    return spec !== undefined && spec.isModifier;
  }

  static normalizeComboKeyIds(keyIds: ReadonlyArray<string>, hasMouseAction: boolean = false): string[] {
    const seen: Set<string> = new Set<string>();
    const validUnique: string[] = [];
    for (let i = 0; i < keyIds.length; i++) {
      const id = keyIds[i];
      if (KbmKeyCatalog.isValidKeyId(id) && !seen.has(id)) {
        seen.add(id);
        validUnique.push(id);
      }
    }
    const mods: string[] = [];
    for (let i = 0; i < KbmKeyCatalog.modifierIds.length; i++) {
      const m = KbmKeyCatalog.modifierIds[i];
      if (seen.has(m)) {
        mods.push(m);
      }
    }
    if (hasMouseAction) {
      return mods.slice(0, KBM_MAX_COMBO_KEYS - 1);
    }
    const nonMods: string[] = [];
    for (let i = 0; i < validUnique.length; i++) {
      const id = validUnique[i];
      if (!KbmKeyCatalog.isModifierId(id)) {
        nonMods.push(id);
      }
    }
    return mods.concat(nonMods).slice(0, KBM_MAX_COMBO_KEYS);
  }
}

export interface KbmInputSink {
  sendKey(scan: number, down: boolean): void;
  sendMouseButton(button: number, down: boolean): void;
  sendMouseDelta(dx: number, dy: number): void;
  sendWheel(delta: number, horizontal: boolean): void;
  releaseAll(): void;
}

export interface KbmTimerScheduler {
  scheduleOnce(key: string, delayMs: number, action: () => void): void;
  scheduleRepeat(key: string, initialDelayMs: number, periodMs: number, action: () => void): void;
  cancel(key: string): void;
  cancelAll(): void;
}

export interface KbmViewport {
  readonly widthPx: number;
  readonly heightPx: number;
  readonly density: number;
  readonly isPortrait: boolean;
}

export interface KbmOverlaySnapshotInit {
  pressedControlIds?: ReadonlySet<string>;
  activeToggleIds?: ReadonlySet<string>;
  stickActive?: boolean;
  stickCenterPx?: [number, number] | null;
  stickKnobOffsetPx?: [number, number];
  expandedWheelControlId?: string | null;
  wheelCenterPx?: [number, number] | null;
  wheelHighlightSector?: number | null;
  wheelTapLocked?: boolean;
  effectiveCursorUnlocked?: boolean;
  autoUnlocked?: boolean;
  isAimingOrFiring?: boolean;
}

export class KbmOverlaySnapshot {
  readonly pressedControlIds: ReadonlySet<string>;
  readonly activeToggleIds: ReadonlySet<string>;
  readonly stickActive: boolean;
  readonly stickCenterPx: [number, number] | null;
  readonly stickKnobOffsetPx: [number, number];
  readonly expandedWheelControlId: string | null;
  readonly wheelCenterPx: [number, number] | null;
  readonly wheelHighlightSector: number | null;
  readonly wheelTapLocked: boolean;
  readonly effectiveCursorUnlocked: boolean;
  readonly autoUnlocked: boolean;
  readonly isAimingOrFiring: boolean;

  constructor(init?: KbmOverlaySnapshotInit) {
    this.pressedControlIds = init !== undefined && init.pressedControlIds !== undefined
      ? new Set<string>(init.pressedControlIds)
      : new Set<string>();
    this.activeToggleIds = init !== undefined && init.activeToggleIds !== undefined
      ? new Set<string>(init.activeToggleIds)
      : new Set<string>();
    this.stickActive = init !== undefined && init.stickActive !== undefined ? init.stickActive : false;
    this.stickCenterPx = init !== undefined && init.stickCenterPx !== undefined ? init.stickCenterPx : null;
    this.stickKnobOffsetPx = init !== undefined && init.stickKnobOffsetPx !== undefined
      ? init.stickKnobOffsetPx
      : [0, 0];
    this.expandedWheelControlId = init !== undefined && init.expandedWheelControlId !== undefined
      ? init.expandedWheelControlId
      : null;
    this.wheelCenterPx = init !== undefined && init.wheelCenterPx !== undefined ? init.wheelCenterPx : null;
    this.wheelHighlightSector = init !== undefined && init.wheelHighlightSector !== undefined
      ? init.wheelHighlightSector
      : null;
    this.wheelTapLocked = init !== undefined && init.wheelTapLocked !== undefined ? init.wheelTapLocked : false;
    this.effectiveCursorUnlocked = init !== undefined && init.effectiveCursorUnlocked !== undefined
      ? init.effectiveCursorUnlocked
      : false;
    this.autoUnlocked = init !== undefined && init.autoUnlocked !== undefined ? init.autoUnlocked : false;
    this.isAimingOrFiring = init !== undefined && init.isAimingOrFiring !== undefined
      ? init.isAimingOrFiring
      : false;
  }
}

export interface KbmGestureEngine {
  getSnapshot(): KbmOverlaySnapshot;
  updateConfig(profile: KbmProfile, viewport: KbmViewport, isTesting: boolean): void;
  onRemoteRelativeMouse(relative: boolean): void;
  toggleManualCursorUnlock(): void;
  onPointerDown(pointerId: number, xPx: number, yPx: number, nowMs: number): boolean;
  onPointerMove(pointerId: number, xPx: number, yPx: number, nowMs: number): boolean;
  onPointerUp(pointerId: number, xPx: number, yPx: number, nowMs: number): boolean;
  onPointerCancel(pointerId: number): void;
  onSyncActivePointers(pressedPointerIds: ReadonlySet<number>): void;
  releaseAll(sendWireReleaseAll?: boolean): void;
}

export enum KbmImportErrorCode {
  TOO_LARGE = 'TOO_LARGE',
  INVALID_JSON = 'INVALID_JSON',
  UNSUPPORTED_VERSION = 'UNSUPPORTED_VERSION',
  INVALID_SCHEMA = 'INVALID_SCHEMA',
  TOO_MANY_CONTROLS = 'TOO_MANY_CONTROLS',
  INVALID_KEY_BINDING = 'INVALID_KEY_BINDING',
  INVALID_NUMBER = 'INVALID_NUMBER',
}

export interface KbmImportSuccess {
  readonly ok: true;
  readonly profile: KbmProfile;
}

export interface KbmImportError {
  readonly ok: false;
  readonly code: KbmImportErrorCode;
}

export type KbmImportResult = KbmImportSuccess | KbmImportError;

export interface KbmStrings {
  readonly isEn: boolean;
  readonly title: string;
  readonly subtitle: string;
  readonly back: string;
  readonly showToggleTitle: string;
  readonly showToggleSub: string;
  readonly stateOn: string;
  readonly stateOff: string;
  readonly currentProfile: string;
  readonly manageProfiles: string;
  readonly cameraModeLabel: string;
  readonly cameraFps: string;
  readonly cameraMmoRmb: string;
  readonly cameraPassthrough: string;
  readonly sensitivityLabel: string;
  readonly opacityLabel: string;
  readonly editLayoutTitle: string;
  readonly editLayoutHint: string;
  readonly profilesTitle: string;
  readonly newProfile: string;
  readonly customSection: string;
  readonly templatesSection: string;
  readonly emptyCustomHint: string;
  readonly rename: string;
  readonly duplicate: string;
  readonly delete: string;
  readonly undo: string;
  readonly deletedToast: string;
  readonly copyShareCode: string;
  readonly importShareCode: string;
  readonly importDialogTitle: string;
  readonly importDialogPlaceholder: string;
  readonly confirm: string;
  readonly cancel: string;
  readonly shareCopied: string;
  readonly importSuccess: string;
  readonly importFailed: string;
  readonly unlockCursor: string;
  readonly restoreKbm: string;
  readonly addControl: string;
  readonly testMode: string;
  readonly backToEdit: string;
  readonly done: string;
  readonly typeKey: string;
  readonly typeFireAim: string;
  readonly typeLookOrb: string;
  readonly typeStick: string;
  readonly typeWheel: string;
  readonly propBind: string;
  readonly propSectors: string;
  readonly propMode: string;
  readonly propSize: string;
  readonly propClone: string;
  readonly propFixed: string;
  readonly triggerTap: string;
  readonly triggerHold: string;
  readonly triggerToggle: string;
  readonly stickFixed: string;
  readonly stickFree: string;
  readonly pickerTabCommon: string;
  readonly pickerTabFull: string;
  readonly pickerMouseSection: string;
  readonly pickerGameKeysSection: string;
  readonly pickerCombosSection: string;
  readonly pickerLabelPlaceholder: string;
  readonly pickerClear: string;
  readonly pickerNoKey: string;
  readonly templateFpsName: string;
  readonly templateMmoName: string;
  readonly customSuffix: string;
  readonly blankTapTitle: string;
  readonly blankTapSubtitle: string;
  readonly editorTestingBadge: string;
  readonly editorSizeLabel: string;
  readonly editorResetLabel: string;
  readonly editorDiscardTitle: string;
  readonly editorKeepEditing: string;
  readonly editorDiscardAction: string;
  readonly capsuleKbmDesc: string;
  readonly gyroModeLabel: string;
  readonly gyroOff: string;
  readonly gyroAlways: string;
  readonly gyroAimOrFire: string;
  readonly gyroSensitivityLabel: string;
  readonly gyroUnavailableHint: string;
  readonly pickerModifiersHint: string;
  readonly triggerTurbo: string;
  readonly turboRateLabel: string;
  readonly turboRateUnit: string;
  readonly turboAntiCheatHint: string;
  readonly riskNoticeTitle: string;
  readonly riskNoticeBody: string;
  readonly riskNoticeConfirm: string;
  readonly riskNoticeCancel: string;
  readonly hapticOff: string;
  readonly hapticLight: string;
  readonly hapticMedium: string;
  readonly hapticStrong: string;
  readonly editorHapticLabel: string;
}
