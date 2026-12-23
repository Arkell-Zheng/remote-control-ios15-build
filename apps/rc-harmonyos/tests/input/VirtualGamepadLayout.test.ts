import test from 'node:test';
import assert from 'node:assert/strict';
import { HapticLevel } from '../../entry/src/main/ets/v2/model/Models';
import {
  ControlPlacement,
  GAMEPAD_CONTROL_IDS,
  GamepadControlId,
  HAPTIC_LEVEL_ENTRIES,
  VirtualGamepadLayoutConfig,
  VirtualGamepadLayoutStore,
} from '../../entry/src/main/ets/v2/input/VirtualGamepadLayout';
import type { VirtualGamepadPrefsStorage } from '../../entry/src/main/ets/v2/input/VirtualGamepadLayout';

function assertClose(actual: number, expected: number, eps: number): void {
  assert.ok(
    Math.abs(actual - expected) <= eps,
    `Expected ${actual} to be within ${eps} of ${expected}`,
  );
}

test('input/VirtualGamepadLayoutTest.defaultsCoverAllControlsWithinSafeBoundsAndHapticTiers', () => {
  for (const compact of [true, false]) {
    const cfg = VirtualGamepadLayoutConfig.defaultFor(compact);
    assert.ok(
      cfg.alpha >= VirtualGamepadLayoutConfig.MIN_ALPHA && cfg.alpha <= VirtualGamepadLayoutConfig.MAX_ALPHA,
    );
    assert.equal(cfg.controls.size, GAMEPAD_CONTROL_IDS.length);
    for (const id of GAMEPAD_CONTROL_IDS) {
      const p = cfg.placement(id);
      assert.ok(p.x >= 0.04 && p.x <= 0.96, `${id} x out of bounds: ${p.x}`);
      assert.ok(p.y >= 0.06 && p.y <= 0.94, `${id} y out of bounds: ${p.y}`);
      assert.ok(
        p.scale >= ControlPlacement.MIN_SCALE && p.scale <= ControlPlacement.MAX_SCALE,
        `${id} scale out of bounds: ${p.scale}`,
      );
    }
    assert.equal(cfg.placement(GamepadControlId.LEFT_SHOULDERS).hapticLevel, HapticLevel.STRONG);
    assert.equal(cfg.placement(GamepadControlId.RIGHT_SHOULDERS).hapticLevel, HapticLevel.STRONG);
    assert.equal(cfg.placement(GamepadControlId.L3).hapticLevel, HapticLevel.STRONG);
    assert.equal(cfg.placement(GamepadControlId.R3).hapticLevel, HapticLevel.STRONG);
    assert.equal(cfg.placement(GamepadControlId.LEFT_STICK).hapticLevel, HapticLevel.MEDIUM);
    assert.equal(cfg.placement(GamepadControlId.RIGHT_STICK).hapticLevel, HapticLevel.MEDIUM);
    assert.equal(cfg.placement(GamepadControlId.DPAD).hapticLevel, HapticLevel.MEDIUM);
    assert.equal(cfg.placement(GamepadControlId.ABXY).hapticLevel, HapticLevel.MEDIUM);
    assert.equal(cfg.placement(GamepadControlId.MENU_KEYS).hapticLevel, HapticLevel.LIGHT);
    assert.equal(cfg.placement(GamepadControlId.L3).visible, false);
    assert.equal(cfg.placement(GamepadControlId.R3).visible, false);
  }
});

test('input/VirtualGamepadLayoutTest.withAllHapticsUpdatesAllNineControlGroups', () => {
  const base = VirtualGamepadLayoutConfig.defaultLandscape();
  for (const level of HAPTIC_LEVEL_ENTRIES) {
    const updated = base.withAllHaptics(level);
    assert.equal(updated.controls.size, 9);
    for (const id of GAMEPAD_CONTROL_IDS) {
      const before = base.placement(id);
      const after = updated.placement(id);
      assert.equal(after.hapticLevel, level);
      assertClose(after.x, before.x, 0.0001);
      assertClose(after.y, before.y, 0.0001);
      assertClose(after.scale, before.scale, 0.0001);
      assert.equal(after.visible, before.visible);
    }
  }
});

test('input/VirtualGamepadLayoutTest.fiveColumnJsonRoundTripIsStableAndClampsOutOfRange', () => {
  const original = VirtualGamepadLayoutConfig.defaultLandscape()
    .withAlpha(0.62)
    .withRumbleStrength(0.45)
    .copy({ lockTouch: true, pureGamepadMode: true })
    .withControl(GamepadControlId.ABXY, new ControlPlacement(0.84, 0.66, 1.35, true, HapticLevel.STRONG))
    .withControl(GamepadControlId.RIGHT_STICK, new ControlPlacement(0.70, 0.75, 0.80, false, HapticLevel.OFF))
    .withControl(GamepadControlId.L3, new ControlPlacement(0.10, 0.50, 1.10, true, HapticLevel.LIGHT));

  const json1 = original.toJson();
  const parsed = VirtualGamepadLayoutConfig.fromJson(json1, false);
  assertClose(parsed.alpha, 0.62, 0.001);
  assertClose(parsed.rumbleStrength, 0.45, 0.001);
  assert.equal(parsed.lockTouch, true);
  assert.equal(parsed.pureGamepadMode, true);
  assertClose(parsed.placement(GamepadControlId.ABXY).x, 0.84, 0.001);
  assertClose(parsed.placement(GamepadControlId.ABXY).scale, 1.35, 0.001);
  assert.equal(parsed.placement(GamepadControlId.ABXY).hapticLevel, HapticLevel.STRONG);
  assert.equal(parsed.placement(GamepadControlId.RIGHT_STICK).visible, false);
  assert.equal(parsed.placement(GamepadControlId.RIGHT_STICK).hapticLevel, HapticLevel.OFF);
  assert.equal(parsed.placement(GamepadControlId.L3).visible, true);
  assert.equal(parsed.placement(GamepadControlId.L3).hapticLevel, HapticLevel.LIGHT);

  // Second round-trip produces identical serialized form.
  assert.equal(parsed.toJson(), json1);

  // Out-of-range numeric values clamp safely.
  const clamped = VirtualGamepadLayoutConfig.fromJson(
    'alpha=-0.5;abxy=-2.0,5.0,9.9,1,strong',
    true,
  );
  assertClose(clamped.alpha, VirtualGamepadLayoutConfig.MIN_ALPHA, 0.001);
  assertClose(clamped.placement(GamepadControlId.ABXY).x, 0.04, 0.001);
  assertClose(clamped.placement(GamepadControlId.ABXY).y, 0.94, 0.001);
  assertClose(clamped.placement(GamepadControlId.ABXY).scale, ControlPlacement.MAX_SCALE, 0.001);
  assert.equal(clamped.placement(GamepadControlId.ABXY).hapticLevel, HapticLevel.STRONG);
});

test('input/VirtualGamepadLayoutTest.legacyFourColumnMigrationRespectsGlobalHapticStickEdgeAndStyle', () => {
  const hapticOff = VirtualGamepadLayoutConfig.fromJson(
    'haptic=0;abxy=0.85,0.70,1.0,1;left_stick=0.12,0.74,1.0,1',
    false,
  );
  for (const id of GAMEPAD_CONTROL_IDS) {
    assert.equal(hapticOff.placement(id).hapticLevel, HapticLevel.OFF, `Expected OFF for ${id}`);
  }

  const stickEdgeOff = VirtualGamepadLayoutConfig.fromJson(
    'stick_edge=0;left_stick=0.12,0.74,1.0,1;abxy=0.85,0.70,1.0,1',
    false,
  );
  assert.equal(stickEdgeOff.placement(GamepadControlId.LEFT_STICK).hapticLevel, HapticLevel.OFF);
  assert.equal(stickEdgeOff.placement(GamepadControlId.RIGHT_STICK).hapticLevel, HapticLevel.OFF);
  assert.equal(stickEdgeOff.placement(GamepadControlId.ABXY).hapticLevel, HapticLevel.MEDIUM);

  const softStyle = VirtualGamepadLayoutConfig.fromJson(
    'haptic_style=soft;abxy=0.85,0.70,1.0,1',
    false,
  );
  assert.equal(softStyle.placement(GamepadControlId.ABXY).hapticLevel, HapticLevel.LIGHT);
  assert.equal(softStyle.placement(GamepadControlId.DPAD).hapticLevel, HapticLevel.LIGHT);

  const heavyStyle = VirtualGamepadLayoutConfig.fromJson(
    'haptic_style=heavy;abxy=0.85,0.70,1.0,1',
    false,
  );
  assert.equal(heavyStyle.placement(GamepadControlId.ABXY).hapticLevel, HapticLevel.STRONG);
  assert.equal(heavyStyle.placement(GamepadControlId.DPAD).hapticLevel, HapticLevel.STRONG);
});

test('input/VirtualGamepadLayoutTest.legacySixColumnPerControlOverrideTakesPrecedenceOverLegacyHeader', () => {
  const parsed = VirtualGamepadLayoutConfig.fromJson(
    'haptic=0;abxy=0.85,0.70,1.0,1,heavy,0.8;dpad=0.27,0.78,0.95,1,soft,0.6;l3=0.08,0.48,0.95,1,heavy,0.0;menu_keys=0.50,0.90,1.0,1,crisp,0.30',
    false,
  );
  assert.equal(parsed.placement(GamepadControlId.ABXY).hapticLevel, HapticLevel.STRONG);
  assert.equal(parsed.placement(GamepadControlId.DPAD).hapticLevel, HapticLevel.LIGHT);
  assert.equal(parsed.placement(GamepadControlId.L3).hapticLevel, HapticLevel.OFF);
  assert.equal(parsed.placement(GamepadControlId.MENU_KEYS).hapticLevel, HapticLevel.LIGHT);
  // Unspecified controls still inherit the legacy haptic=0 header.
  assert.equal(parsed.placement(GamepadControlId.LEFT_STICK).hapticLevel, HapticLevel.OFF);
  assert.equal(parsed.placement(GamepadControlId.LEFT_SHOULDERS).hapticLevel, HapticLevel.OFF);
});

test('input/VirtualGamepadLayoutTest.outOfOrderLegacyKvPairsMigrateDeterministically', () => {
  const parsed = VirtualGamepadLayoutConfig.fromJson(
    'abxy=0.85,0.70,1.0,1;left_stick=0.12,0.74,1.0,1;haptic_style=heavy;stick_edge=0',
    false,
  );
  assert.equal(parsed.placement(GamepadControlId.ABXY).hapticLevel, HapticLevel.STRONG);
  assert.equal(parsed.placement(GamepadControlId.LEFT_STICK).hapticLevel, HapticLevel.OFF);
  assert.equal(parsed.placement(GamepadControlId.RIGHT_STICK).hapticLevel, HapticLevel.OFF);
});

test('input/VirtualGamepadLayoutTest.bothRumbleLoadersRejectNonFiniteSharedPreferencesAndPreserveLegacyFallback', () => {
  let stored: number | null = null;
  const prefs: VirtualGamepadPrefsStorage = {
    getString(_key: string, _defaultValue: string | null): string | null {
      return 'rumble_str=0.35';
    },
    getFloat(key: string, defaultValue: number): number {
      assert.equal(key, VirtualGamepadLayoutStore.KEY_RUMBLE_STRENGTH);
      return stored !== null ? stored : defaultValue;
    },
  };
  const def = VirtualGamepadLayoutConfig.DEFAULT_RUMBLE_STRENGTH;
  assert.equal(VirtualGamepadLayoutStore.load(prefs, false).rumbleStrength, 0.35);
  assert.equal(VirtualGamepadLayoutStore.loadRumbleStrength(prefs), def);

  const cases: Array<[number, number]> = [
    [-0.5, 0],
    [1.2, 1],
    [0.6, 0.6],
    [Number.NaN, def],
    [Number.NEGATIVE_INFINITY, def],
    [Number.POSITIVE_INFINITY, def],
  ];
  for (const [raw, expected] of cases) {
    stored = raw;
    assert.equal(VirtualGamepadLayoutStore.load(prefs, true).rumbleStrength, expected);
    assert.equal(VirtualGamepadLayoutStore.loadRumbleStrength(prefs), expected);
  }
});

test('input/VirtualGamepadLayoutTest.nonFiniteFloatsFallBackSafelyWithoutCorruptingLayout', () => {
  const defaults = VirtualGamepadLayoutConfig.defaultLandscape();
  const parsed = VirtualGamepadLayoutConfig.fromJson(
    'alpha=NaN;rumble_str=Infinity;haptic_str=-Infinity;abxy=NaN,Infinity,-Infinity,1,medium',
    false,
  );
  assertClose(parsed.alpha, defaults.alpha, 0.0001);
  assertClose(parsed.rumbleStrength, defaults.rumbleStrength, 0.0001);
  const abxy = parsed.placement(GamepadControlId.ABXY);
  const defaultAbxy = defaults.placement(GamepadControlId.ABXY);
  assertClose(abxy.x, defaultAbxy.x, 0.0001);
  assertClose(abxy.y, defaultAbxy.y, 0.0001);
  assertClose(abxy.scale, defaultAbxy.scale, 0.0001);
  assert.equal(abxy.hapticLevel, HapticLevel.MEDIUM);
});
