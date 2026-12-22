import { BusinessError, deviceInfo } from '@kit.BasicServicesKit';
import { vibrator } from '@kit.SensorServiceKit';
import { HapticLevel } from '../model/Models';
import {
  ActiveMotorOwner,
  HapticCue,
  resolveOhosHapticProfile,
  VirtualGamepadHaptics,
} from '../ui/TouchHaptics';
import type { OhosHapticProfile } from '../ui/TouchHaptics';
import { KbmHapticCue, toHapticLevel } from './VirtualKbmEngine';
import type { KbmControlHaptic } from './VirtualKbmModels';

const API_LEVEL_PATTERN_HAPTIC: number = 18;
const ERR_CAPABILITY_UNSUPPORTED: number = 801;

function mapCue(cue?: KbmHapticCue): HapticCue {
  switch (cue) {
    case KbmHapticCue.TRIGGER_HEAVY:
      return HapticCue.TRIGGER_HEAVY;
    case KbmHapticCue.WHEEL_OPEN:
      return HapticCue.WHEEL_OPEN;
    case KbmHapticCue.WHEEL_TICK:
      return HapticCue.WHEEL_TICK;
    case KbmHapticCue.STICK_EDGE:
      return HapticCue.STICK_EDGE;
    case KbmHapticCue.TURBO_PULSE:
      return HapticCue.TURBO_PULSE;
    case KbmHapticCue.LOOK_TOUCH:
      return HapticCue.LOOK_TOUCH;
    case KbmHapticCue.KEY_CLICK:
    default:
      return HapticCue.KEY_CLICK;
  }
}

export class VirtualKbmHapticsPlayer {
  private hdPatternAvailable: boolean | undefined = undefined;
  private continuousPatternSupported: boolean = true;

  play(level: HapticLevel | KbmControlHaptic, cue?: KbmHapticCue): void {
    // Both enum types use the same four serialized levels.
    this.dispatch(level as HapticLevel, mapCue(cue), false);
  }

  playPreview(level: HapticLevel | KbmControlHaptic, cue: KbmHapticCue = KbmHapticCue.KEY_CLICK): void {
    const resolvedLevel: HapticLevel = toHapticLevel(level as KbmControlHaptic);
    this.dispatch(resolvedLevel, mapCue(cue), true);
  }

  private canUseHdPattern(): boolean {
    if (this.hdPatternAvailable !== undefined) {
      return this.hdPatternAvailable;
    }
    if (deviceInfo.sdkApiVersion < API_LEVEL_PATTERN_HAPTIC) {
      this.hdPatternAvailable = false;
      return false;
    }
    try {
      this.hdPatternAvailable = vibrator.isHdHapticSupported();
    } catch {
      this.hdPatternAvailable = false;
    }
    return this.hdPatternAvailable;
  }

  private buildTransientPattern(profile: OhosHapticProfile): vibrator.VibrateFromPattern {
    const builder: vibrator.VibratorPatternBuilder = new vibrator.VibratorPatternBuilder();
    const first: vibrator.TransientParam = {
      intensity: profile.intensity,
      frequency: profile.frequency,
      index: 0,
    };
    builder.addTransientEvent(0, first);
    if (profile.secondPulseDelayMs > 0) {
      const second: vibrator.TransientParam = {
        intensity: profile.secondPulseIntensity,
        frequency: profile.secondPulseFrequency,
        index: 0,
      };
      builder.addTransientEvent(profile.secondPulseDelayMs, second);
    }
    return {
      type: 'pattern',
      pattern: builder.build(),
    };
  }

  private buildContinuousPulsePattern(profile: OhosHapticProfile): vibrator.VibrateFromPattern {
    // On non-HD motors (e.g. MatePad Mini), VibrateTime clamps durations below 30ms up to 30ms
    // and all VibratePreset effects collapse to a fixed 42ms pulse; addContinuousEvent passes
    // exact sub-30ms durations (e.g. 12ms LIGHT) straight to hdf_vibrator_dal VibrateOn.
    const builder: vibrator.VibratorPatternBuilder = new vibrator.VibratorPatternBuilder();
    const param: vibrator.ContinuousParam = {
      intensity: profile.intensity,
      frequency: profile.frequency,
      index: 0,
    };
    builder.addContinuousEvent(0, profile.timeFallbackMs, param);
    return {
      type: 'pattern',
      pattern: builder.build(),
    };
  }

  private async dispatch(level: HapticLevel, cue: HapticCue, preview: boolean): Promise<void> {
    if (level === HapticLevel.OFF || (!preview && VirtualGamepadHaptics.isRumbleActive())) {
      return;
    }
    const profile: OhosHapticProfile | null = resolveOhosHapticProfile(level, cue);
    if (profile === null) {
      return;
    }
    try {
      if (preview) {
        VirtualGamepadHaptics.interruptRumbleForPreviewLocked((): void => vibrator.stopVibrationSync());
      }
      const attr: vibrator.VibrateAttribute = { id: 0, usage: 'touch' };
      let duration: number = profile.durationMs;
      let played: boolean = false;

      if (this.canUseHdPattern()) {
        try {
          await vibrator.startVibration(this.buildTransientPattern(profile), attr);
          played = true;
        } catch (err) {
          const e: BusinessError = err as BusinessError;
          if (e !== undefined && e !== null && e.code === ERR_CAPABILITY_UNSUPPORTED) {
            this.hdPatternAvailable = false;
          }
        }
      }

      if (!played && this.continuousPatternSupported && deviceInfo.sdkApiVersion >= API_LEVEL_PATTERN_HAPTIC) {
        try {
          duration = profile.timeFallbackMs;
          await vibrator.startVibration(this.buildContinuousPulsePattern(profile), attr);
          played = true;
        } catch (err) {
          const e: BusinessError = err as BusinessError;
          if (e !== undefined && e !== null && e.code === ERR_CAPABILITY_UNSUPPORTED) {
            this.continuousPatternSupported = false;
          }
        }
      }

      if (!played) {
        duration = profile.timeFallbackMs;
        const fallback: vibrator.VibrateTime = {
          type: 'time',
          duration,
        };
        await vibrator.startVibration(fallback, attr);
      }

      const started: number = VirtualGamepadHaptics.clockMs();
      // A game rumble may have taken the motor while the platform confirmed this request.
      if (!VirtualGamepadHaptics.isRumbleActive()) {
        VirtualGamepadHaptics.noteMotorStartLocked(
          preview ? ActiveMotorOwner.PREVIEW : ActiveMotorOwner.TOUCH_KEY,
          started,
          duration,
        );
      }
    } catch (e) {
      console.warn('Virtual KBM haptic: ' + (e as Error).message);
    }
  }
}
