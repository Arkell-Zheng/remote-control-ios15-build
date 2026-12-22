import test from 'node:test';
import assert from 'node:assert/strict';
import {
  GP_A,
  GP_B,
  GP_BACK,
  GP_DPAD_DOWN,
  GP_DPAD_LEFT,
  GP_DPAD_RIGHT,
  GP_DPAD_UP,
  GP_GUIDE,
  GP_LB,
  GP_LTHUMB,
  GP_RB,
  GP_RTHUMB,
  GP_START,
  GP_X,
  GP_Y,
  GamepadState,
} from '../../entry/src/main/ets/v2/model/Models';
import {
  GamepadKeyCode,
  GamepadNormalizer,
  GamepadPipeline,
  GamepadSource,
} from '../../entry/src/main/ets/v2/input/GamepadMap';

test('input/GamepadControllerTest.buttonBitmaskMappingCoversAllXInputButtons', () => {
  const expected: Array<[number, number]> = [
    [GamepadKeyCode.KEYCODE_DPAD_UP, GP_DPAD_UP],
    [GamepadKeyCode.KEYCODE_DPAD_DOWN, GP_DPAD_DOWN],
    [GamepadKeyCode.KEYCODE_DPAD_LEFT, GP_DPAD_LEFT],
    [GamepadKeyCode.KEYCODE_DPAD_RIGHT, GP_DPAD_RIGHT],
    [GamepadKeyCode.KEYCODE_BUTTON_START, GP_START],
    [GamepadKeyCode.KEYCODE_BUTTON_SELECT, GP_BACK],
    [GamepadKeyCode.KEYCODE_BUTTON_THUMBL, GP_LTHUMB],
    [GamepadKeyCode.KEYCODE_BUTTON_THUMBR, GP_RTHUMB],
    [GamepadKeyCode.KEYCODE_BUTTON_L1, GP_LB],
    [GamepadKeyCode.KEYCODE_BUTTON_R1, GP_RB],
    [GamepadKeyCode.KEYCODE_BUTTON_MODE, GP_GUIDE],
    [GamepadKeyCode.KEYCODE_BUTTON_A, GP_A],
    [GamepadKeyCode.KEYCODE_BUTTON_B, GP_B],
    [GamepadKeyCode.KEYCODE_BUTTON_X, GP_X],
    [GamepadKeyCode.KEYCODE_BUTTON_Y, GP_Y],
  ];
  for (const [keyCode, bit] of expected) {
    assert.equal(GamepadNormalizer.mapKeyCodeToButtonBit(keyCode), bit, `keyCode=${keyCode}`);
  }
  assert.equal(GamepadNormalizer.mapKeyCodeToButtonBit(GamepadKeyCode.KEYCODE_SPACE), 0);
});

test('input/GamepadControllerTest.triggerDualAxisFallbackTakesMaxAndClamps', () => {
  assert.equal(GamepadNormalizer.normalizeTrigger(0, 0), 0);
  assert.equal(GamepadNormalizer.normalizeTrigger(1, 0), 255);
  assert.equal(GamepadNormalizer.normalizeTrigger(0, 1), 255);
  assert.equal(GamepadNormalizer.normalizeTrigger(0.2, 0.5), 128);
  assert.equal(GamepadNormalizer.normalizeTrigger(0.8, 0.3), 204);
  assert.equal(GamepadNormalizer.normalizeTrigger(-0.5, -0.1), 0);
  assert.equal(GamepadNormalizer.normalizeTrigger(1.4, 0.9), 255);
});

test('input/GamepadControllerTest.stickDeadzoneAndYAxisInversion', () => {
  // Inside +-5% deadzone -> 0
  assert.equal(GamepadNormalizer.normalizeStickAxis(0, false), 0);
  assert.equal(GamepadNormalizer.normalizeStickAxis(0.049, false), 0);
  assert.equal(GamepadNormalizer.normalizeStickAxis(-0.049, true), 0);

  // Full deflection X (no inversion)
  assert.equal(GamepadNormalizer.normalizeStickAxis(1, false), 32767);
  assert.equal(GamepadNormalizer.normalizeStickAxis(-1, false), -32767);

  // Full deflection Y (Y-down -> XInput Y-up)
  assert.equal(GamepadNormalizer.normalizeStickAxis(-1, true), 32767);
  assert.equal(GamepadNormalizer.normalizeStickAxis(1, true), -32767);

  // Mid-range value preserves direction after inversion
  const upMid = GamepadNormalizer.normalizeStickAxis(-0.525, true);
  assert.ok(upMid >= 16000 && upMid <= 16800, `Expected positive Y-up, got ${upMid}`);
  const downMid = GamepadNormalizer.normalizeStickAxis(0.525, true);
  assert.ok(downMid >= -16800 && downMid <= -16000, `Expected negative Y-down, got ${downMid}`);
});

test('input/GamepadControllerTest.hatSwitchMapsToDpadBits', () => {
  assert.equal(GamepadNormalizer.hatToDpadMask(0, 0), 0);
  assert.equal(GamepadNormalizer.hatToDpadMask(-1, -1), GP_DPAD_LEFT | GP_DPAD_UP);
  assert.equal(GamepadNormalizer.hatToDpadMask(1, 1), GP_DPAD_RIGHT | GP_DPAD_DOWN);
  assert.equal(GamepadNormalizer.hatToDpadMask(0.25, -0.25), 0);
});

test('input/GamepadControllerTest.sourceDetectionMatchesGamepadAndJoystick', () => {
  assert.equal(GamepadNormalizer.isGamepadSource(GamepadSource.SOURCE_GAMEPAD), true);
  assert.equal(GamepadNormalizer.isGamepadSource(GamepadSource.SOURCE_JOYSTICK), true);
  assert.equal(
    GamepadNormalizer.isGamepadSource(GamepadSource.SOURCE_GAMEPAD | GamepadSource.SOURCE_KEYBOARD),
    true,
  );
  assert.equal(GamepadNormalizer.isGamepadSource(GamepadSource.SOURCE_KEYBOARD), false);
  assert.equal(GamepadNormalizer.isGamepadSource(GamepadSource.SOURCE_MOUSE), false);
});

test('input/GamepadControllerTest.pipelineCoalesces125HzAnalogAndEmitsButtonsImmediately', () => {
  let nowMs = 100;
  const emitted: GamepadState[] = [];
  const pipeline = new GamepadPipeline({
    clockMs: (): number => nowMs,
    coalesceIntervalMs: 8,
    onEmit: (s: GamepadState): void => {
      emitted.push(s);
    },
  });

  // First analog move emits immediately
  assert.equal(
    pipeline.onAxes({
      deviceId: 7,
      axisX: 0.5,
      axisY: -1,
      axisZ: 0,
      axisRz: 0,
      axisBrake: 0.5,
      axisGas: 1,
    }),
    true,
  );
  assert.equal(emitted.length, 1);
  assert.equal(emitted[0].slot, 0);
  assert.equal(emitted[0].activeMask, 1);
  assert.equal(emitted[0].ly, 32767);
  assert.equal(emitted[0].lt, 128);
  assert.equal(emitted[0].rt, 255);

  // Duplicate state is suppressed
  nowMs += 10;
  pipeline.onAxes({
    deviceId: 7,
    axisX: 0.5,
    axisY: -1,
    axisZ: 0,
    axisRz: 0,
    axisBrake: 0.5,
    axisGas: 1,
  });
  assert.equal(emitted.length, 1);

  // Rapid analog change within 8ms is coalesced until interval elapses
  nowMs = 103;
  pipeline.onAxes({
    deviceId: 7,
    axisX: 1,
    axisY: -0.8,
    axisZ: 0,
    axisRz: 0,
    axisBrake: 0.5,
    axisGas: 1,
  });
  assert.equal(emitted.length, 1);

  // Button press bypasses analog coalescing and emits immediately with latest axes
  assert.equal(pipeline.onKey(7, GamepadKeyCode.KEYCODE_BUTTON_A, true), true);
  assert.equal(emitted.length, 2);
  assert.equal(emitted[1].buttons, GP_A);
  assert.equal(emitted[1].lx, 32767);

  // Another rapid analog move within 8ms, then flush after 8ms
  nowMs = 106;
  pipeline.onAxes({
    deviceId: 7,
    axisX: -1,
    axisY: -0.8,
    axisZ: 0,
    axisRz: 0,
    axisBrake: 0.5,
    axisGas: 1,
  });
  assert.equal(emitted.length, 2);
  nowMs = 112;
  pipeline.flushPending();
  assert.equal(emitted.length, 3);
  assert.equal(emitted[2].lx, -32767);
});

test('input/GamepadControllerTest.virtualGamepadAndDisconnectEmitActiveMaskZero', () => {
  let nowMs = 50;
  const emitted: GamepadState[] = [];
  const pipeline = new GamepadPipeline({
    clockMs: (): number => nowMs,
    onEmit: (s: GamepadState): void => {
      emitted.push(s);
    },
  });

  pipeline.setVirtualActive(true);
  assert.equal(emitted.length, 1);
  assert.equal(emitted[0].slot, 0);
  assert.equal(emitted[0].activeMask, 1);

  nowMs += 10;
  pipeline.updateVirtualState(GP_X | GP_LB, 255, 0, 16000, 32767, 0, 0);
  assert.equal(emitted.length, 2);
  assert.equal(emitted[1].buttons, GP_X | GP_LB);
  assert.equal(emitted[1].lt, 255);
  assert.equal(emitted[1].activeMask, 1);

  // Toggling virtual gamepad off sends activeMask = 0
  pipeline.setVirtualActive(false);
  assert.equal(emitted.length, 3);
  assert.equal(emitted[2].activeMask, 0);

  // Physical controller disconnectAll sends activeMask = 0
  pipeline.onKey(42, GamepadKeyCode.KEYCODE_BUTTON_B, true);
  assert.equal(emitted[emitted.length - 1].activeMask, 1);
  pipeline.disconnectAll();
  assert.equal(emitted[emitted.length - 1].activeMask, 0);
});

test('input/GamepadControllerTest.virtualStickReturningToSentValueDiscardsPendingMove', () => {
  let now = 100;
  const sent: GamepadState[] = [];
  const p = new GamepadPipeline({
    clockMs: (): number => now,
    onEmit: (s: GamepadState): void => {
      sent.push(s);
    },
  });
  p.setVirtualActive(true);
  const move = (x: number): void => p.updateVirtualState(0, 0, 0, x, 0, 0, 0);
  move(1000);
  const count = sent.length;
  now++;
  move(2000);
  assert.equal(p.hasPendingAnalog(), true);
  now++;
  move(1000);
  assert.equal(p.hasPendingAnalog(), false);
  now += 8;
  p.flushPending();
  assert.equal(sent.length, count);
  assert.equal(sent[sent.length - 1].lx, 1000);
});

test('input/GamepadControllerTest.pendingVirtualMoveUsesNewPhysicalMaskAndStopsRearming', () => {
  let now = 100;
  const sent: GamepadState[] = [];
  const p = new GamepadPipeline({
    clockMs: (): number => now,
    onEmit: (s: GamepadState): void => {
      sent.push(s);
    },
  });
  p.setVirtualActive(true);
  p.registerDevice(10); // Shares bit 0 with the virtual controller.
  const move = (x: number): void => p.updateVirtualState(0, 0, 0, x, 0, 0, 0);
  move(1000);
  for (const mask of [3, 1]) {
    const x = mask === 3 ? 2000 : 3000;
    now++;
    move(x);
    assert.equal(p.hasPendingAnalog(), true);
    if (mask === 3) {
      assert.equal(p.registerDevice(11), 1);
    } else {
      assert.equal(p.unregisterDevice(11), true);
    }
    const count = sent.length;
    now += 6;
    p.flushPending();
    assert.equal(sent.length, count); // Still inside the original eight-millisecond interval.
    now++;
    p.flushPending();
    assert.equal(sent.length, count + 1);
    assert.equal(sent[sent.length - 1].slot, 0);
    assert.equal(sent[sent.length - 1].activeMask, mask);
    assert.equal(sent[sent.length - 1].lx, x);
    assert.equal(p.hasPendingAnalog(), false);
    now += 8;
    p.flushPending();
    assert.equal(sent.length, count + 1);
    // Establish a new last-send timestamp for the next coalesced move.
    move(x + 1);
  }
});

test('input/GamepadControllerTest.stickReleaseWithinCoalesceWindowEmitsZeroImmediately', () => {
  let nowMs = 100;
  const emitted: GamepadState[] = [];
  const pipeline = new GamepadPipeline({
    clockMs: (): number => nowMs,
    coalesceIntervalMs: 8,
    onEmit: (s: GamepadState): void => {
      emitted.push(s);
    },
  });

  pipeline.setVirtualActive(true);
  emitted.length = 0;

  // Flick left stick, then release 1ms later (well inside 8ms coalesce window)
  nowMs = 110;
  pipeline.updateVirtualState(0, 0, 0, -28000, 14000, 0, 0);
  assert.equal(emitted.length, 1);
  assert.equal(emitted[emitted.length - 1].lx, -28000);

  nowMs = 111;
  pipeline.updateVirtualState(0, 0, 0, 0, 0, 0, 0);
  assert.equal(emitted.length, 2);
  assert.equal(emitted[emitted.length - 1].lx, 0);
  assert.equal(emitted[emitted.length - 1].ly, 0);

  // Same for right stick
  nowMs = 120;
  pipeline.updateVirtualState(0, 0, 0, 0, 0, 25000, -18000);
  assert.equal(emitted.length, 3);
  nowMs = 121;
  pipeline.updateVirtualState(0, 0, 0, 0, 0, 0, 0);
  assert.equal(emitted.length, 4);
  assert.equal(emitted[emitted.length - 1].rx, 0);
  assert.equal(emitted[emitted.length - 1].ry, 0);
});
