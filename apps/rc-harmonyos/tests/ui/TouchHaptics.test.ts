import test from 'node:test';
import assert from 'node:assert/strict';
import { HapticLevel, TouchMode } from '../../entry/src/main/ets/v2/model/Models';
import {
  ActiveMotorOwner,
  UNIFIED_ONE_SHOT_MS,
  VirtualGamepadHaptics,
  holdRingRadiusDp,
  resolveUnifiedHapticSpec,
  useAmplitudeControl,
} from '../../entry/src/main/ets/v2/ui/TouchHaptics';
import type { UnifiedHapticSpec } from '../../entry/src/main/ets/v2/ui/TouchHaptics';

function near(actual: number, expected: number, tolerance: number): void {
  assert.ok(Math.abs(actual - expected) <= tolerance, `${actual} != ${expected} ± ${tolerance}`);
}

function dispatch(
  sdk: number,
  preview: boolean = false,
  supportsClick: boolean = false,
  enabled: boolean = true,
  level: HapticLevel = HapticLevel.STRONG,
): string[] {
  const events: string[] = [];
  VirtualGamepadHaptics.play(
    level,
    preview,
    sdk,
    (): string[] | null => (enabled ? events : null),
    (ev: string[]): void => {
      ev.push('cancel');
    },
    (ev: string[]): boolean => {
      ev.push('probe');
      return supportsClick;
    },
    (ev: string[], scale: number): void => {
      ev.push(`click:${scale.toFixed(1)}`);
    },
    (ev: string[], spec: UnifiedHapticSpec): number => {
      assert.equal(VirtualGamepadHaptics.isRumbleActive(), false);
      ev.push(`pulse:${spec.oneShotMs}:${spec.oneShotAmp}`);
      return spec.oneShotMs;
    },
  );
  return events;
}

test('ui/TouchHapticsTest.holdRingRadiusMatchesTouchMode', () => {
  assert.equal(holdRingRadiusDp(TouchMode.Direct), 36);
  assert.equal(holdRingRadiusDp(TouchMode.Trackpad), 24);
});

test('ui/TouchHapticsTest.unifiedHapticSpecMatchesExactTiersAndUniversal15msDuration', () => {
  assert.equal(resolveUnifiedHapticSpec(HapticLevel.OFF), null);

  const light = resolveUnifiedHapticSpec(HapticLevel.LIGHT);
  const med = resolveUnifiedHapticSpec(HapticLevel.MEDIUM);
  const strong = resolveUnifiedHapticSpec(HapticLevel.STRONG);
  assert.notEqual(light, null);
  assert.notEqual(med, null);
  assert.notEqual(strong, null);

  near(light!.primitiveScale, 0.30, 0.0001);
  near(med!.primitiveScale, 0.62, 0.0001);
  near(strong!.primitiveScale, 1.00, 0.0001);

  assert.equal(light!.oneShotAmp, 85);
  assert.equal(med!.oneShotAmp, 170);
  assert.equal(strong!.oneShotAmp, 255);

  assert.equal(light!.oneShotMs, UNIFIED_ONE_SHOT_MS);
  assert.equal(med!.oneShotMs, UNIFIED_ONE_SHOT_MS);
  assert.equal(strong!.oneShotMs, UNIFIED_ONE_SHOT_MS);
  assert.equal(UNIFIED_ONE_SHOT_MS, 15);

  assert.equal(light!.basicFallbackMs, 10);
  assert.equal(med!.basicFallbackMs, 20);
  assert.equal(strong!.basicFallbackMs, 30);

  // ColorOS amplitude mapping: amp * 2400 / 255 yields exact 800 / 1600 / 2400 (1:2:3).
  assert.equal(Math.trunc((light!.oneShotAmp * 2400) / 255), 800);
  assert.equal(Math.trunc((med!.oneShotAmp * 2400) / 255), 1600);
  assert.equal(Math.trunc((strong!.oneShotAmp * 2400) / 255), 2400);
});

test('ui/TouchHapticsTest.useAmplitudeControlHonorsCapabilityAndOplusOverride', () => {
  assert.equal(useAmplitudeControl(true, 'Google', 'google'), true);
  assert.equal(useAmplitudeControl(false, 'OPPO', 'OPPO'), true);
  assert.equal(useAmplitudeControl(false, 'OnePlus', 'OnePlus'), true);
  assert.equal(useAmplitudeControl(false, 'realme', 'realme'), true);
  assert.equal(useAmplitudeControl(false, 'other', 'OPPO'), true);
  assert.equal(useAmplitudeControl(false, 'Google', 'google'), false);
  assert.equal(useAmplitudeControl(false, 'samsung', 'samsung'), false);
  assert.equal(useAmplitudeControl(false, '', ''), false);
});

test('ui/TouchHapticsTest.touchDispatchHonorsOptOutAndUsesExactlyOneSupportedEffect', () => {
  const prevClock = VirtualGamepadHaptics.clockMs;
  try {
    VirtualGamepadHaptics.clockMs = (): number => 1000;
    VirtualGamepadHaptics.resetArbitrationForTest();
    assert.deepEqual(dispatch(31, false, false, true, HapticLevel.OFF), []);
    assert.deepEqual(dispatch(31, false, false, false), []);
    for (let sdk = 29; sdk <= 30; sdk++) {
      assert.deepEqual(dispatch(sdk, false, true), ['pulse:15:255']);
    }
    for (let sdk = 31; sdk <= 35; sdk++) {
      assert.deepEqual(dispatch(sdk, false, true), ['probe', 'click:1.0']);
      assert.deepEqual(dispatch(sdk), ['probe', 'pulse:15:255']);
    }
  } finally {
    VirtualGamepadHaptics.resetArbitrationForTest();
    VirtualGamepadHaptics.clockMs = prevClock;
  }
});

test('ui/TouchHapticsTest.onlyEnabledPreviewInterruptsRumbleAndReleasesTouchBeforeOldDeadline', () => {
  const prevClock = VirtualGamepadHaptics.clockMs;
  try {
    let now = 1000;
    VirtualGamepadHaptics.clockMs = (): number => now;
    VirtualGamepadHaptics.resetArbitrationForTest();
    VirtualGamepadHaptics.noteMotorStartLocked(ActiveMotorOwner.RUMBLE, now, 180);
    now += 10;
    assert.deepEqual(dispatch(31, false, true), []);
    assert.deepEqual(dispatch(29, true, false, false), []);
    assert.deepEqual(dispatch(29, true, false, true, HapticLevel.OFF), []);
    assert.equal(VirtualGamepadHaptics.isRumbleActive(), true);

    assert.deepEqual(dispatch(29, true), ['cancel', 'pulse:15:255']);
    assert.equal(VirtualGamepadHaptics.isRumbleActive(), false);
    assert.equal(VirtualGamepadHaptics.shouldCancelForRumbleStopLocked(now + 5), false);
    now += 50;
    assert.deepEqual(dispatch(30), ['pulse:15:255']);
    assert.deepEqual(dispatch(31, true, true), ['probe', 'click:1.0']);
  } finally {
    VirtualGamepadHaptics.resetArbitrationForTest();
    VirtualGamepadHaptics.clockMs = prevClock;
  }
});

test('ui/TouchHapticsTest.motorArbitrationProtectsPreviewAndCancelsActiveRumbleOnly', () => {
  const prevClock = VirtualGamepadHaptics.clockMs;
  try {
    const now = 1000;
    VirtualGamepadHaptics.clockMs = (): number => now;
    VirtualGamepadHaptics.resetArbitrationForTest();

    assert.equal(VirtualGamepadHaptics.shouldCancelForRumbleStopLocked(now), false);

    // RUMBLE -> PREVIEW -> 0/0 stop must NOT cancel the preview.
    VirtualGamepadHaptics.noteMotorStartLocked(ActiveMotorOwner.RUMBLE, now, 180);
    assert.equal(VirtualGamepadHaptics.isRumbleActive(), true);
    let cancellations = 0;
    VirtualGamepadHaptics.interruptRumbleForPreviewLocked((): void => {
      cancellations += 1;
    });
    assert.equal(cancellations, 1);
    assert.equal(VirtualGamepadHaptics.isRumbleActive(), false);
    VirtualGamepadHaptics.noteMotorStartLocked(ActiveMotorOwner.PREVIEW, now + 10, 85);
    VirtualGamepadHaptics.interruptRumbleForPreviewLocked((): void => {
      throw new Error('must not cancel a preview');
    });
    assert.equal(VirtualGamepadHaptics.shouldCancelForRumbleStopLocked(now + 20), false);
    VirtualGamepadHaptics.clearRumbleStateLocked();
    assert.equal(VirtualGamepadHaptics.isRumbleActive(), false);
    assert.equal(VirtualGamepadHaptics.shouldCancelForRumbleStopLocked(now + 20), false);

    // Touch key owns the motor -> rumble 0/0 must NOT cancel it.
    VirtualGamepadHaptics.noteMotorStartLocked(ActiveMotorOwner.TOUCH_KEY, now, 20);
    assert.equal(VirtualGamepadHaptics.shouldCancelForRumbleStopLocked(now + 5), false);

    // RUMBLE -> 0/0 stop MUST cancel active rumble while active, not after expiry.
    VirtualGamepadHaptics.noteMotorStartLocked(ActiveMotorOwner.RUMBLE, now, 180);
    assert.equal(VirtualGamepadHaptics.isRumbleActive(), true);
    assert.equal(VirtualGamepadHaptics.shouldCancelForRumbleStopLocked(now + 50), true);
    assert.equal(VirtualGamepadHaptics.shouldCancelForRumbleStopLocked(now + 180), false);

    VirtualGamepadHaptics.clearRumbleStateLocked();
    assert.equal(VirtualGamepadHaptics.isRumbleActive(), false);
    assert.equal(VirtualGamepadHaptics.shouldCancelForRumbleStopLocked(now + 50), false);
  } finally {
    VirtualGamepadHaptics.resetArbitrationForTest();
    VirtualGamepadHaptics.clockMs = prevClock;
  }
});
