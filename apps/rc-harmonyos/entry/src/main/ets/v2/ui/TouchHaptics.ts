import { HapticLevel, TouchMode } from '../model/Models';

export function holdRingRadiusDp(mode: TouchMode): number {
  return mode === TouchMode.Direct ? 36 : 24;
}

export enum HapticCue {
  KEY_CLICK = 'key_click',
  TRIGGER_HEAVY = 'trigger_heavy',
  WHEEL_OPEN = 'wheel_open',
  WHEEL_TICK = 'wheel_tick',
  STICK_EDGE = 'stick_edge',
  TURBO_PULSE = 'turbo_pulse',
  LOOK_TOUCH = 'look_touch',
}

export interface OhosHapticProfile {
  /** HD transient intensity [0..100] (API 18+ VibratorPatternBuilder). */
  readonly intensity: number;
  /** HD transient frequency [0..100] (higher = sharper/crisper, lower = deeper/heavier). */
  readonly frequency: number;
  /** Optional second transient pulse offset in ms (0 = single pulse). */
  readonly secondPulseDelayMs: number;
  readonly secondPulseIntensity: number;
  readonly secondPulseFrequency: number;
  /** Non-HD pulse duration in ms (via addContinuousEvent on API 18+ to bypass the 30ms VibrateTime floor). */
  readonly timeFallbackMs: number;
  /** Estimated motor occupancy duration in ms for rumble arbitration. */
  readonly durationMs: number;
}

interface BaseTierSpec {
  readonly intensity: number;
  readonly frequency: number;
  readonly timeFallbackMs: number;
  readonly durationMs: number;
}

function clampInt(value: number, min: number, max: number): number {
  const rounded: number = Math.round(value);
  if (rounded < min) {
    return min;
  }
  if (rounded > max) {
    return max;
  }
  return rounded;
}

function baseTierSpec(level: HapticLevel): BaseTierSpec | null {
  switch (level) {
    case HapticLevel.OFF:
      return null;
    case HapticLevel.LIGHT:
      return {
        intensity: 30,
        frequency: 82,
        timeFallbackMs: 12,
        durationMs: 12,
      };
    case HapticLevel.MEDIUM:
      return {
        intensity: 62,
        frequency: 56,
        timeFallbackMs: 30,
        durationMs: 30,
      };
    case HapticLevel.STRONG:
      return {
        intensity: 100,
        frequency: 34,
        timeFallbackMs: 68,
        durationMs: 68,
      };
  }
}

/**
 * Resolves a HarmonyOS haptic profile for a (level, cue) pair.
 * Separates LIGHT / MEDIUM / STRONG across intensity & frequency on HD linear motors,
 * and across sub-floor continuous pulse durations (12 / 30 / 68 ms) on non-HD motors.
 */
export function resolveOhosHapticProfile(
  level: HapticLevel,
  cue: HapticCue = HapticCue.KEY_CLICK,
): OhosHapticProfile | null {
  const base: BaseTierSpec | null = baseTierSpec(level);
  if (base === null) {
    return null;
  }

  switch (cue) {
    case HapticCue.TRIGGER_HEAVY: {
      const intensity: number = clampInt(base.intensity * 1.25, 42, 100);
      const frequency: number = clampInt(base.frequency - 18, 20, 90);
      return {
        intensity,
        frequency,
        secondPulseDelayMs: 0,
        secondPulseIntensity: 0,
        secondPulseFrequency: 0,
        timeFallbackMs: base.timeFallbackMs + 12,
        durationMs: base.durationMs + 12,
      };
    }
    case HapticCue.WHEEL_OPEN: {
      const firstIntensity: number = clampInt(base.intensity * 0.72, 22, 90);
      const firstFrequency: number = clampInt(base.frequency + 12, 30, 98);
      return {
        intensity: firstIntensity,
        frequency: firstFrequency,
        secondPulseDelayMs: 28,
        secondPulseIntensity: base.intensity,
        secondPulseFrequency: base.frequency,
        timeFallbackMs: base.timeFallbackMs + 6,
        durationMs: 46,
      };
    }
    case HapticCue.WHEEL_TICK: {
      const intensity: number = clampInt(base.intensity * 0.68, 22, 76);
      const frequency: number = clampInt(base.frequency + 22, 74, 98);
      const ms: number = Math.max(10, Math.round(base.timeFallbackMs * 0.72));
      return {
        intensity,
        frequency,
        secondPulseDelayMs: 0,
        secondPulseIntensity: 0,
        secondPulseFrequency: 0,
        timeFallbackMs: ms,
        durationMs: ms,
      };
    }
    case HapticCue.TURBO_PULSE: {
      const intensity: number = clampInt(base.intensity * 0.60, 20, 68);
      const frequency: number = clampInt(base.frequency + 20, 70, 96);
      const ms: number = Math.max(10, Math.round(base.timeFallbackMs * 0.65));
      return {
        intensity,
        frequency,
        secondPulseDelayMs: 0,
        secondPulseIntensity: 0,
        secondPulseFrequency: 0,
        timeFallbackMs: ms,
        durationMs: ms,
      };
    }
    case HapticCue.STICK_EDGE: {
      const intensity: number = clampInt(base.intensity * 0.94, 30, 96);
      const frequency: number = clampInt(base.frequency + 16, 52, 96);
      const ms: number = Math.max(10, base.timeFallbackMs - 4);
      return {
        intensity,
        frequency,
        secondPulseDelayMs: 0,
        secondPulseIntensity: 0,
        secondPulseFrequency: 0,
        timeFallbackMs: ms,
        durationMs: ms,
      };
    }
    case HapticCue.LOOK_TOUCH: {
      const intensity: number = clampInt(base.intensity * 0.58, 20, 64);
      const frequency: number = clampInt(base.frequency + 10, 52, 94);
      const ms: number = Math.max(10, Math.round(base.timeFallbackMs * 0.75));
      return {
        intensity,
        frequency,
        secondPulseDelayMs: 0,
        secondPulseIntensity: 0,
        secondPulseFrequency: 0,
        timeFallbackMs: ms,
        durationMs: ms,
      };
    }
    case HapticCue.KEY_CLICK:
    default:
      return {
        intensity: base.intensity,
        frequency: base.frequency,
        secondPulseDelayMs: 0,
        secondPulseIntensity: 0,
        secondPulseFrequency: 0,
        timeFallbackMs: base.timeFallbackMs,
        durationMs: base.durationMs,
      };
  }
}

export enum ActiveMotorOwner {
  NONE = 'NONE',
  RUMBLE = 'RUMBLE',
  TOUCH_KEY = 'TOUCH_KEY',
  PREVIEW = 'PREVIEW',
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

/**
 * Shared haptic & rumble arbitration state.
 * Discrete taps and previews coordinate with continuous game rumble through `ActiveMotorOwner`.
 */
export class VirtualGamepadHaptics {
  private static rumbleStrength: number = 0.80;
  private static rumbleActiveUntilMs: number = 0;
  private static activeOwner: ActiveMotorOwner = ActiveMotorOwner.NONE;
  private static activeUntilMs: number = 0;

  static clockMs: () => number = (): number => Date.now();

  static setRumbleStrength(strength: number): void {
    VirtualGamepadHaptics.rumbleStrength = clampNumber(strength, 0, 1);
  }

  static getRumbleStrength(): number {
    return VirtualGamepadHaptics.rumbleStrength;
  }

  static isRumbleActive(): boolean {
    const until = VirtualGamepadHaptics.rumbleActiveUntilMs;
    return until > 0 && VirtualGamepadHaptics.clockMs() < until;
  }

  static resetArbitrationForTest(): void {
    VirtualGamepadHaptics.rumbleActiveUntilMs = 0;
    VirtualGamepadHaptics.activeOwner = ActiveMotorOwner.NONE;
    VirtualGamepadHaptics.activeUntilMs = 0;
  }

  static shouldCancelForRumbleStopLocked(nowMs: number): boolean {
    return VirtualGamepadHaptics.activeOwner === ActiveMotorOwner.RUMBLE && nowMs < VirtualGamepadHaptics.activeUntilMs;
  }

  static noteMotorStartLocked(owner: ActiveMotorOwner, nowMs: number, durationMs: number): void {
    VirtualGamepadHaptics.activeOwner = owner;
    VirtualGamepadHaptics.activeUntilMs = nowMs + Math.max(durationMs, 1);
    if (owner === ActiveMotorOwner.RUMBLE) {
      VirtualGamepadHaptics.rumbleActiveUntilMs = VirtualGamepadHaptics.activeUntilMs;
    }
  }

  static clearRumbleStateLocked(): void {
    VirtualGamepadHaptics.rumbleActiveUntilMs = 0;
    if (VirtualGamepadHaptics.activeOwner === ActiveMotorOwner.RUMBLE) {
      VirtualGamepadHaptics.activeOwner = ActiveMotorOwner.NONE;
      VirtualGamepadHaptics.activeUntilMs = 0;
    }
  }

  static interruptRumbleForPreviewLocked(cancel: () => void): void {
    if (VirtualGamepadHaptics.activeOwner === ActiveMotorOwner.RUMBLE) {
      cancel();
      VirtualGamepadHaptics.clearRumbleStateLocked();
    }
  }
}
