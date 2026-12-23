import test from 'node:test';
import assert from 'node:assert/strict';
import {
  NativeTap,
  NativeTapTracker,
  Offset,
} from '../../entry/src/main/ets/v2/ui/CoordinateMapping';
import {
  DIRECT_HOLD_DRAG_SLOP_DP,
  DIRECT_LONG_PRESS_MS,
  DirectGesture,
  DirectGestureController,
  GESTURE_LONG_PRESS_MS,
  PadGesture,
  TRACKPAD_DOUBLE_TAP_WINDOW_MS,
  TouchPoint,
  TrackpadGestureController,
  WheelCarry,
} from '../../entry/src/main/ets/v2/ui/TouchGestureLogic';
import type { DirectCallbacks, TrackpadCallbacks } from '../../entry/src/main/ets/v2/ui/TouchGestureLogic';

function near(actual: number, expected: number, tolerance: number): void {
  assert.ok(Math.abs(actual - expected) <= tolerance, `${actual} != ${expected} ± ${tolerance}`);
}

function at(points: ReadonlyArray<Offset>, ms: number): TouchPoint[] {
  return points.map((p: Offset, i: number): TouchPoint => new TouchPoint(i, p, ms));
}

function padUpdate(ctrl: TrackpadGestureController, pressed: ReadonlyArray<Offset>, nowMs: number): boolean {
  return ctrl.onTouchPoints(at(pressed, nowMs), nowMs);
}

function directUpdate(ctrl: DirectGestureController, pressed: ReadonlyArray<Offset>, nowMs: number): boolean {
  return ctrl.onTouchPoints(at(pressed, nowMs), nowMs);
}

class FakeTrackpadHost {
  cursorX: number = 0.5;
  cursorY: number = 0.5;
  readonly events: string[] = [];
  scheduledToken: number | null = null;
  scheduledDelayMs: number | null = null;
  buzzCount: number = 0;
  longPressArmed: boolean = false;
  tapHapticCount: number = 0;
  tapDragHapticCount: number = 0;
  pinchPanCount: number = 0;
  keyboardToggleCount: number = 0;
  readonly wheels: [number, boolean][] = [];
  readonly flings: [number, number][] = [];
  readonly deltaDts: number[] = [];

  braking: boolean = false;
  probe: boolean = false;

  readonly callbacks: TrackpadCallbacks = {
    confirmedTapUp: (_nx: number, _ny: number): void => {
      if (this.probe) {
        this.events.push('imeUp');
      } else {
        this.callbacks.sendMouseButton(0, false);
      }
    },
    onCancelScrollFling: (): boolean => this.braking,
    currentCursor: (): [number, number] => [this.cursorX, this.cursorY],
    sendMouseMove: (nx: number, ny: number): void => {
      this.events.push(`move(${nx.toFixed(2)},${ny.toFixed(2)})`);
    },
    sendMouseButton: (button: number, down: boolean): void => {
      const b = button === 0 ? 'L' : 'R';
      this.events.push(`${b}:${down ? 'down' : 'up'}`);
    },
    applyTrackpadDelta: (dx: number, dy: number, dtMs: number, forceSend: boolean): void => {
      this.cursorX = Math.min(Math.max(this.cursorX + dx / 1000, 0), 1);
      this.cursorY = Math.min(Math.max(this.cursorY + dy / 1000, 0), 1);
      this.deltaDts.push(dtMs);
      this.events.push(`delta(${dx.toFixed(1)},${dy.toFixed(1)},force=${forceSend})`);
    },
    onLocalPinchPan: (_c: Offset, _pc: Offset, _s: number, _ps: number, recenterCursor: boolean): void => {
      assert.equal(recenterCursor, false);
      this.pinchPanCount += 1;
    },
    sendWheel: (delta: number, horizontal: boolean): void => {
      this.wheels.push([delta, horizontal]);
    },
    onTwoFingerScrollFling: (velocity: number, horizontal: boolean, _carry: WheelCarry): void => {
      this.flings.push(horizontal ? [velocity, 0] : [0, velocity]);
    },
    onTapHaptic: (): void => {
      this.tapHapticCount += 1;
    },
    onTapDragArmedHaptic: (): void => {
      this.tapDragHapticCount += 1;
    },
    onLongPressRightBuzz: (): void => {
      this.buzzCount += 1;
    },
    onLongPressArmed: (): void => {
      this.longPressArmed = true;
    },
    onLongPressCleared: (): void => {
      this.longPressArmed = false;
    },
    onRightClickHaptic: (): void => {
      this.events.push('rHaptic');
    },
    onThreeFingerHaptic: (): void => {},
    onRippleAtCursor: (isRight: boolean): void => {
      this.events.push(isRight ? 'rippleR' : 'rippleL');
    },
    onReleaseModifiers: (): void => {
      this.events.push('relMod');
    },
    onToggleKeyboard: (): void => {
      this.keyboardToggleCount += 1;
    },
    schedulePendingTapFlush: (token: number, delayMs: number): void => {
      this.scheduledToken = token;
      this.scheduledDelayMs = delayMs;
    },
    cancelPendingTapFlush: (): void => {
      this.scheduledToken = null;
      this.scheduledDelayMs = null;
    },
  };

  newController(
    touchSlop: number = 24,
    densityScale: number = 1,
    pinchSlopPx: number = 0,
  ): TrackpadGestureController {
    return new TrackpadGestureController({
      touchSlop,
      dragMicroSlopPx: 18,
      doubleTapMaxDistPx: 120,
      pinchSlopPx,
      callbacks: this.callbacks,
      densityScale,
    });
  }
}

class FakeDirectHost {
  readonly events: string[] = [];
  holdArmed: boolean = false;
  dragActive: boolean = false;
  tapHapticCount: number = 0;
  dragHapticCount: number = 0;
  buzzCount: number = 0;
  pinchPanCount: number = 0;
  keyboardToggleCount: number = 0;
  readonly panDeltas: [number, number][] = [];
  readonly wheels: [number, boolean][] = [];
  readonly flings: [number, number][] = [];

  braking: boolean = false;
  probe: boolean = false;
  zoom: number = 1;
  pinchEnds: number = 0;
  readonly pinchSpans: [number, number][] = [];
  readonly panFlings: Offset[] = [];
  flingCarry: WheelCarry | null = null;

  readonly callbacks: DirectCallbacks = {
    confirmedTapUp: (_pos: Offset): void => {
      if (this.probe) {
        this.events.push('imeUp');
      } else {
        this.callbacks.sendMouseButton(0, false);
      }
    },
    onCancelScrollFling: (): boolean => this.braking,
    zoomScale: (): number => this.zoom,
    onPanFling: (velocity: Offset): void => {
      this.panFlings.push(velocity);
    },
    onPinchEnded: (): void => {
      this.pinchEnds += 1;
    },
    onMouseTo: (pos: Offset): void => {
      this.events.push(`to(${Math.trunc(pos.x)},${Math.trunc(pos.y)})`);
    },
    sendMouseButton: (button: number, down: boolean): void => {
      const b = button === 0 ? 'L' : 'R';
      this.events.push(`${b}:${down ? 'down' : 'up'}`);
    },
    onLocalPan: (dx: number, dy: number): void => {
      this.panDeltas.push([dx, dy]);
    },
    onLocalPinchPan: (_c: Offset, _pc: Offset, span: number, prevSpan: number, recenterCursor: boolean): void => {
      assert.equal(recenterCursor, false);
      this.pinchPanCount += 1;
      this.pinchSpans.push([prevSpan, span]);
    },
    sendWheel: (delta: number, horizontal: boolean): void => {
      this.wheels.push([delta, horizontal]);
      this.events.push(`wheel(${delta},${horizontal ? 'H' : 'V'})`);
    },
    onTwoFingerScrollFling: (velocity: number, horizontal: boolean, carry: WheelCarry): void => {
      this.flingCarry = carry;
      this.flings.push(horizontal ? [velocity, 0] : [0, velocity]);
    },
    onHoldArmed: (_pos: Offset): void => {
      this.holdArmed = true;
    },
    onHoldCleared: (): void => {
      this.holdArmed = false;
    },
    onTapHaptic: (): void => {
      this.tapHapticCount += 1;
    },
    onDragHaptic: (): void => {
      this.dragHapticCount += 1;
    },
    onDragStarted: (_pos: Offset): void => {
      this.dragActive = true;
      this.events.push('dragStart');
    },
    onDragMoved: (_pos: Offset): void => {
      this.events.push('dragMove');
    },
    onDragEnded: (): void => {
      this.dragActive = false;
      this.events.push('dragEnd');
    },
    onHoldBuzz: (): void => {
      this.buzzCount += 1;
    },
    onThreeFingerHaptic: (): void => {},
    onRipple: (_pos: Offset, isRight: boolean): void => {
      this.events.push(isRight ? 'rippleR' : 'rippleL');
    },
    onReleaseModifiers: (): void => {
      this.events.push('relMod');
    },
    onToggleKeyboard: (): void => {
      this.keyboardToggleCount += 1;
    },
  };

  newController(
    touchSlop: number = 24,
    densityScale: number = 1,
    pinchSlopPx: number = 0,
  ): DirectGestureController {
    return new DirectGestureController({
      touchSlop,
      pinchSlopPx,
      callbacks: this.callbacks,
      densityScale,
    });
  }
}

test('ui/TouchGestureLogicTest.threeFingerTapTogglesKeyboardOnceInBothModes', () => {
  const points = [new Offset(50, 40), new Offset(90, 50), new Offset(140, 40)];
  const pad = new FakeTrackpadHost();
  const direct = new FakeDirectHost();
  const trackpad = pad.newController();
  const touch = direct.newController();
  trackpad.onFirstDown(points[0], 10);
  touch.onFirstDown(points[0], 10);
  padUpdate(trackpad, points, 40);
  directUpdate(touch, points, 40);
  padUpdate(trackpad, [], 90);
  directUpdate(touch, [], 90);
  assert.equal(pad.keyboardToggleCount, 1);
  assert.equal(direct.keyboardToggleCount, 1);
  assert.ok(pad.wheels.length === 0 && direct.wheels.length === 0);
});

test('ui/TouchGestureLogicTest.confirmedSinglesReplaceOnlyTheirOwnLeftUp', () => {
  const pad = new FakeTrackpadHost();
  pad.probe = true;
  const p = pad.newController();
  p.onFirstDown(Offset.Zero, 100);
  padUpdate(p, [], 130);
  assert.equal(pad.events.length, 0);
  p.onPendingTapTimeout(pad.scheduledToken!);
  assert.deepEqual(pad.events, ['rippleL', 'move(0.50,0.50)', 'L:down', 'imeUp', 'relMod']);

  const direct = new FakeDirectHost();
  direct.probe = true;
  const d = direct.newController();
  d.onFirstDown(Offset.Zero, 100);
  directUpdate(d, [], 130);
  assert.equal(direct.events.filter((e: string): boolean => e === 'imeUp').length, 1);
  assert.equal(direct.events.includes('L:up'), false);
  d.onFirstDown(new Offset(120, 120), 1000);
  d.onLongPressTimeout();
  directUpdate(d, [], 1600);
  assert.equal(direct.events.includes('R:up'), true);
  d.onFirstDown(Offset.Zero, 2000);
  d.onLongPressTimeout();
  directUpdate(d, [new Offset(50, 0)], 2500);
  directUpdate(d, [], 2600);
  assert.equal(direct.events.includes('L:up'), true);
  assert.equal(direct.events.filter((e: string): boolean => e === 'imeUp').length, 1);
});

test('ui/TouchGestureLogicTest.trackpadSingleTapFlushesAfter180msWithDeferredRipple', () => {
  const host = new FakeTrackpadHost();
  const ctrl = host.newController();

  ctrl.onFirstDown(new Offset(500, 500), 100);
  assert.equal(padUpdate(ctrl, [], 140), true);
  assert.equal(host.events.length, 0);
  assert.equal(ctrl.hasPendingTap(), true);
  assert.equal(TRACKPAD_DOUBLE_TAP_WINDOW_MS, 180);
  assert.equal(host.scheduledDelayMs, TRACKPAD_DOUBLE_TAP_WINDOW_MS);

  ctrl.onPendingTapTimeout(host.scheduledToken!);
  assert.equal(ctrl.hasPendingTap(), false);
  assert.deepEqual(host.events, ['rippleL', 'move(0.50,0.50)', 'L:down', 'L:up', 'relMod']);
});

test('ui/TouchGestureLogicTest.trackpadCancelPendingTapSuppressesClickAndRipple', () => {
  const host = new FakeTrackpadHost();
  const ctrl = host.newController();

  ctrl.onFirstDown(new Offset(500, 500), 100);
  assert.equal(padUpdate(ctrl, [], 140), true);
  const token = host.scheduledToken!;
  assert.equal(ctrl.hasPendingTap(), true);

  ctrl.cancelPendingTap();
  assert.equal(ctrl.hasPendingTap(), false);
  assert.equal(host.scheduledToken, null);
  ctrl.onPendingTapTimeout(token);
  assert.equal(host.events.length, 0);
  assert.equal(host.tapHapticCount, 0);
});

test('ui/TouchGestureLogicTest.trackpadFarTouchImmediatelyFlushesPendingTap', () => {
  const host = new FakeTrackpadHost();
  const ctrl = host.newController();

  ctrl.onFirstDown(new Offset(500, 500), 100);
  padUpdate(ctrl, [], 140);
  assert.equal(ctrl.hasPendingTap(), true);
  assert.equal(host.events.length, 0);

  ctrl.onFirstDown(new Offset(800, 500), 200);
  assert.equal(ctrl.hasPendingTap(), false);
  assert.equal(ctrl.mode, PadGesture.Pending);
  assert.equal(ctrl.leftButtonDown, false);
  assert.deepEqual(host.events, ['rippleL', 'move(0.50,0.50)', 'L:down', 'L:up', 'relMod']);
});

test('ui/TouchGestureLogicTest.trackpadDoubleTapLiftFiresCleanDoubleClickOnLift', () => {
  const host = new FakeTrackpadHost();
  const ctrl = host.newController();

  ctrl.onFirstDown(new Offset(500, 500), 100);
  padUpdate(ctrl, [], 140);
  assert.equal(host.events.length, 0);

  ctrl.onFirstDown(new Offset(506, 502), 240);
  assert.equal(ctrl.mode, PadGesture.TapDragArmed);
  assert.equal(ctrl.leftButtonDown, true);
  assert.equal(ctrl.longPressRemainingMs(240), null);
  assert.equal(host.tapDragHapticCount, 1);
  assert.deepEqual(host.events, ['move(0.50,0.50)', 'L:down']);

  assert.equal(padUpdate(ctrl, [], 310), true);
  assert.equal(ctrl.leftButtonDown, false);
  assert.deepEqual(host.events, [
    'move(0.50,0.50)',
    'L:down',
    'L:up',
    'rippleL',
    'move(0.50,0.50)',
    'L:down',
    'L:up',
    'relMod',
  ]);
});

test('ui/TouchGestureLogicTest.doubleClickLiftIncludesLiftDisplacement', () => {
  function run(lift: Offset): FakeTrackpadHost {
    const host = new FakeTrackpadHost();
    const ctrl = host.newController();
    ctrl.onFirstDown(Offset.Zero, 100, 7);
    padUpdate(ctrl, [], 140);
    ctrl.onFirstDown(Offset.Zero, 200, 7);
    ctrl.onFingerLift(7, lift);
    padUpdate(ctrl, [], 230);
    return host;
  }
  const stationary = run(Offset.Zero);
  assert.deepEqual(stationary.events.filter((e: string): boolean => e.startsWith('L:')), ['L:down', 'L:up', 'L:down', 'L:up']);
  const moved = run(new Offset(90, 0));
  assert.deepEqual(moved.events.filter((e: string): boolean => e.startsWith('L:')), ['L:down', 'L:up']);
});

test('ui/TouchGestureLogicTest.trackpadDoubleTapAndHoldDragNeverSendsDoubleClick', () => {
  const host = new FakeTrackpadHost();
  const ctrl = host.newController();

  ctrl.onFirstDown(new Offset(500, 500), 100);
  padUpdate(ctrl, [], 140);

  ctrl.onFirstDown(new Offset(504, 502), 250);
  assert.equal(ctrl.mode, PadGesture.TapDragArmed);
  assert.equal(ctrl.leftButtonDown, true);

  padUpdate(ctrl, [new Offset(510, 502)], 270);
  assert.equal(ctrl.mode, PadGesture.TapDragArmed);

  padUpdate(ctrl, [new Offset(540, 502)], 300);
  assert.equal(ctrl.mode, PadGesture.Dragging);
  padUpdate(ctrl, [new Offset(620, 520)], 350);

  assert.equal(padUpdate(ctrl, [], 420), true);
  assert.equal(ctrl.leftButtonDown, false);
  assert.equal(host.events.filter((e: string): boolean => e === 'L:down').length, 1);
  assert.equal(host.events.filter((e: string): boolean => e === 'L:up').length, 1);
  assert.equal(host.events.filter((e: string): boolean => e.startsWith('R:')).length, 0);
});

test('ui/TouchGestureLogicTest.trackpadDoubleTapLongStationaryHoldReleasesSinglePress', () => {
  const host = new FakeTrackpadHost();
  const ctrl = host.newController();

  ctrl.onFirstDown(new Offset(500, 500), 100);
  padUpdate(ctrl, [], 140);
  ctrl.onFirstDown(new Offset(500, 500), 240);

  assert.equal(padUpdate(ctrl, [], 640), true);
  assert.equal(host.events.filter((e: string): boolean => e === 'L:down').length, 1);
  assert.equal(host.events.filter((e: string): boolean => e === 'L:up').length, 1);
});

test('ui/TouchGestureLogicTest.trackpadLongPressArmsOnTimeoutAndFiresRightClickOnLift', () => {
  const host = new FakeTrackpadHost();
  const ctrl = host.newController();

  assert.equal(GESTURE_LONG_PRESS_MS, 380);
  ctrl.onFirstDown(new Offset(500, 500), 100);
  assert.equal(ctrl.longPressRemainingMs(100), GESTURE_LONG_PRESS_MS);
  assert.equal(ctrl.longPressRemainingMs(100 + GESTURE_LONG_PRESS_MS), 0);
  ctrl.onLongPressTimeout();

  assert.equal(ctrl.mode, PadGesture.LongPressed);
  assert.equal(ctrl.leftButtonDown, false);
  assert.equal(host.buzzCount, 1);
  assert.equal(host.longPressArmed, true);
  assert.equal(host.events.length, 0);

  padUpdate(ctrl, [new Offset(510, 505)], 500);
  assert.equal(ctrl.mode, PadGesture.LongPressed);
  assert.equal(host.longPressArmed, true);
  assert.equal(host.events.length, 0);

  assert.equal(padUpdate(ctrl, [], 550), true);
  assert.equal(host.longPressArmed, false);
  assert.deepEqual(host.events, ['rippleR', 'move(0.50,0.50)', 'R:down', 'R:up', 'relMod']);
});

test('ui/TouchGestureLogicTest.trackpadLongPressMovePastSlopCancelsRightClickAndEntersMove', () => {
  const host = new FakeTrackpadHost();
  const ctrl = host.newController();

  ctrl.onFirstDown(new Offset(500, 500), 100);
  ctrl.onLongPressTimeout();
  assert.equal(ctrl.mode, PadGesture.LongPressed);
  assert.equal(host.longPressArmed, true);

  padUpdate(ctrl, [new Offset(560, 500)], 520);
  assert.equal(ctrl.mode, PadGesture.TrackpadMove);
  assert.equal(host.longPressArmed, false);
  assert.equal(ctrl.leftButtonDown, false);
  assert.ok(host.deltaDts[0] >= 4 && host.deltaDts[0] <= 32);

  assert.equal(padUpdate(ctrl, [], 560), true);
  assert.equal(host.events.filter((e: string): boolean => e.startsWith('R:')).length, 0);
  assert.equal(host.events.filter((e: string): boolean => e.startsWith('L:')).length, 0);
});

test('ui/TouchGestureLogicTest.trackpadFirstMoveAfterPauseUsesClampedFrameDt', () => {
  const host = new FakeTrackpadHost();
  const ctrl = host.newController();

  ctrl.onFirstDown(new Offset(500, 500), 100);
  padUpdate(ctrl, [new Offset(540, 500)], 300);
  assert.equal(ctrl.mode, PadGesture.TrackpadMove);
  assert.equal(host.deltaDts.length, 1);
  near(host.deltaDts[0], 32, 1e-4);
});

test('ui/TouchGestureLogicTest.trackpadLongPressCancelledBySecondFinger', () => {
  const host = new FakeTrackpadHost();
  const ctrl = host.newController();

  ctrl.onFirstDown(new Offset(500, 500), 100);
  padUpdate(ctrl, [new Offset(500, 500), new Offset(600, 500)], 200);
  assert.equal(ctrl.mode, PadGesture.TwoPending);
  assert.equal(ctrl.longPressRemainingMs(200), null);
  padUpdate(ctrl, [new Offset(500, 600), new Offset(600, 600)], 260);
  assert.equal(ctrl.mode, PadGesture.TwoScroll);
  assert.equal(padUpdate(ctrl, [], 320), true);
  assert.equal(host.events.filter((e: string): boolean => e.startsWith('R:')).length, 0);
  assert.ok(host.wheels.length > 0);
  assert.equal(host.pinchPanCount, 0);
});

test('ui/TouchGestureLogicTest.trackpadTwoFingerTapFiresRightClick', () => {
  const host = new FakeTrackpadHost();
  const ctrl = host.newController();

  ctrl.onFirstDown(new Offset(500, 500), 100);
  padUpdate(ctrl, [new Offset(500, 500), new Offset(600, 500)], 110);
  assert.equal(padUpdate(ctrl, [], 180), true);

  assert.deepEqual(host.events, ['rHaptic', 'rippleR', 'move(0.50,0.50)', 'R:down', 'R:up', 'relMod']);
  assert.equal(host.wheels.length, 0);
});

test('ui/TouchGestureLogicTest.trackpadTwoFingerParallelSwipeUpScrollsDown', () => {
  const host = new FakeTrackpadHost();
  const ctrl = host.newController(24, 3);

  ctrl.onFirstDown(new Offset(400, 500), 100);
  padUpdate(ctrl, [new Offset(400, 500), new Offset(520, 500)], 110);
  assert.equal(ctrl.mode, PadGesture.TwoPending);

  padUpdate(ctrl, [new Offset(400, 440), new Offset(520, 440)], 140);
  assert.equal(ctrl.mode, PadGesture.TwoScroll);
  assert.equal(host.pinchPanCount, 0);
  assert.ok(host.wheels.length > 0);
  assert.ok(host.wheels.every(([delta, horizontal]: [number, boolean]): boolean => delta < 0 && !horizontal));

  const prevCount = host.wheels.length;
  padUpdate(ctrl, [new Offset(400, 380), new Offset(520, 380)], 170);
  assert.ok(host.wheels.length > prevCount);
  assert.ok(host.wheels.every(([delta, horizontal]: [number, boolean]): boolean => delta < 0 && !horizontal));

  assert.equal(padUpdate(ctrl, [new Offset(400, 380)], 190), false);
  assert.equal(ctrl.mode, PadGesture.Done);
  assert.equal(padUpdate(ctrl, [], 210), true);
  assert.equal(host.pinchPanCount, 0);
});

test('ui/TouchGestureLogicTest.trackpadTwoFingerParallelSwipeLeftScrollsRight', () => {
  const host = new FakeTrackpadHost();
  const ctrl = host.newController(24, 3);

  ctrl.onFirstDown(new Offset(500, 400), 100);
  padUpdate(ctrl, [new Offset(500, 400), new Offset(500, 520)], 110);
  padUpdate(ctrl, [new Offset(440, 400), new Offset(440, 520)], 140);

  assert.equal(ctrl.mode, PadGesture.TwoScroll);
  assert.equal(host.pinchPanCount, 0);
  assert.ok(host.wheels.length > 0);
  assert.ok(host.wheels.every(([delta, horizontal]: [number, boolean]): boolean => delta > 0 && horizontal));
  assert.equal(padUpdate(ctrl, [], 180), true);
});

test('ui/TouchGestureLogicTest.trackpadTwoFingerPinchSpreadEntersPinchWithoutWheel', () => {
  const host = new FakeTrackpadHost();
  const ctrl = host.newController(24, 3);

  ctrl.onFirstDown(new Offset(400, 500), 100);
  padUpdate(ctrl, [new Offset(400, 500), new Offset(520, 500)], 110);
  padUpdate(ctrl, [new Offset(350, 500), new Offset(570, 500)], 150);

  assert.equal(ctrl.mode, PadGesture.TwoPinchLocal);
  assert.ok(host.pinchPanCount > 0);
  assert.equal(host.wheels.length, 0);
  assert.equal(padUpdate(ctrl, [], 200), true);
});

test('ui/TouchGestureLogicTest.trackpadThumbAnchoredPinchEntersPinchWithoutWheel', () => {
  const host = new FakeTrackpadHost();
  const ctrl = host.newController(8, 1);

  ctrl.onFirstDown(new Offset(100, 100), 100);
  padUpdate(ctrl, [new Offset(100, 100), new Offset(160, 100)], 110);
  assert.equal(ctrl.mode, PadGesture.TwoPending);

  padUpdate(ctrl, [new Offset(100, 100), new Offset(180, 100)], 150);
  assert.equal(ctrl.mode, PadGesture.TwoPinchLocal);
  assert.ok(host.pinchPanCount > 0);
  assert.equal(host.wheels.length, 0);

  padUpdate(ctrl, [new Offset(100, 140), new Offset(180, 140)], 190);
  assert.equal(ctrl.mode, PadGesture.TwoPinchLocal);
  assert.equal(host.wheels.length, 0);
  assert.equal(padUpdate(ctrl, [], 220), true);
});

test('ui/TouchGestureLogicTest.trackpadSloppyParallelScrollEntersScrollWithoutPinch', () => {
  const host = new FakeTrackpadHost();
  const ctrl = host.newController(8, 1);

  ctrl.onFirstDown(new Offset(100, 100), 100);
  padUpdate(ctrl, [new Offset(100, 100), new Offset(100, 160)], 110);
  assert.equal(ctrl.mode, PadGesture.TwoPending);

  padUpdate(ctrl, [new Offset(100, 114), new Offset(100, 177)], 150);
  assert.equal(ctrl.mode, PadGesture.TwoScroll);
  assert.equal(host.pinchPanCount, 0);
  assert.ok(host.wheels.length > 0);
  assert.ok(host.wheels.every(([delta, horizontal]: [number, boolean]): boolean => delta > 0 && !horizontal));

  padUpdate(ctrl, [new Offset(100, 100), new Offset(100, 220)], 190);
  assert.equal(ctrl.mode, PadGesture.TwoScroll);
  assert.equal(host.pinchPanCount, 0);
  assert.equal(padUpdate(ctrl, [], 220), true);
});

test('ui/TouchGestureLogicTest.directTapFiresLeftClickAtPosition', () => {
  const host = new FakeDirectHost();
  const ctrl = host.newController();

  ctrl.onFirstDown(new Offset(320, 440), 100);
  assert.equal(directUpdate(ctrl, [], 160), true);
  assert.deepEqual(host.events, ['rippleL', 'to(320,440)', 'L:down', 'L:up', 'relMod']);
});

test('ui/TouchGestureLogicTest.directSingleFingerSwipeAlwaysPansCanvasWithoutClicking', () => {
  const host = new FakeDirectHost();
  const ctrl = host.newController();

  ctrl.onFirstDown(new Offset(300, 400), 100);
  directUpdate(ctrl, [new Offset(340, 410)], 120);
  assert.equal(ctrl.mode, DirectGesture.Pan);
  assert.equal(ctrl.leftButtonDown, false);
  assert.equal(host.events.length, 0);
  assert.deepEqual(host.panDeltas, [[40, 10]]);

  directUpdate(ctrl, [new Offset(390, 430)], 150);
  assert.deepEqual(host.panDeltas, [[40, 10], [50, 20]]);

  assert.equal(directUpdate(ctrl, [], 180), true);
  assert.equal(host.events.length, 0);
});

test('ui/TouchGestureLogicTest.directLongPressLiftInside10dpDeadzoneFiresRightClick', () => {
  const host = new FakeDirectHost();
  const ctrl = host.newController(24, 1);

  assert.equal(DIRECT_LONG_PRESS_MS, 300);
  near(DIRECT_HOLD_DRAG_SLOP_DP, 10, 1e-4);
  ctrl.onFirstDown(new Offset(300, 400), 100);
  assert.equal(ctrl.longPressRemainingMs(100), DIRECT_LONG_PRESS_MS);
  ctrl.onLongPressTimeout();
  assert.equal(ctrl.mode, DirectGesture.Hold);
  assert.equal(host.buzzCount, 1);
  assert.equal(host.holdArmed, true);
  assert.equal(ctrl.leftButtonDown, false);

  directUpdate(ctrl, [new Offset(306, 404)], 430);
  assert.equal(ctrl.mode, DirectGesture.Hold);
  assert.equal(ctrl.leftButtonDown, false);

  assert.equal(directUpdate(ctrl, [], 450), true);
  assert.equal(host.holdArmed, false);
  assert.deepEqual(host.events, ['rippleR', 'to(300,400)', 'R:down', 'R:up', 'relMod']);
});

test('ui/TouchGestureLogicTest.directLongPressThenDragPast10dpSelectsTextWithLeftButton', () => {
  const host = new FakeDirectHost();
  const ctrl = host.newController(24, 1);

  ctrl.onFirstDown(new Offset(300, 400), 100);
  ctrl.onLongPressTimeout();
  assert.equal(ctrl.mode, DirectGesture.Hold);
  assert.equal(host.holdArmed, true);

  directUpdate(ctrl, [new Offset(312, 400)], 430);
  assert.equal(ctrl.mode, DirectGesture.Drag);
  assert.equal(host.holdArmed, false);
  assert.equal(ctrl.leftButtonDown, true);
  assert.equal(host.dragActive, true);
  assert.equal(host.dragHapticCount, 1);

  directUpdate(ctrl, [new Offset(460, 405)], 480);
  assert.equal(directUpdate(ctrl, [], 520), true);
  assert.equal(ctrl.leftButtonDown, false);
  assert.equal(host.dragActive, false);
  assert.deepEqual(host.events, [
    'to(300,400)',
    'L:down',
    'to(312,400)',
    'dragStart',
    'to(460,405)',
    'dragMove',
    'to(460,405)',
    'L:up',
    'dragEnd',
    'relMod',
  ]);
});

test('ui/TouchGestureLogicTest.directTwoFingerTapFiresRightClickAtMidpoint', () => {
  const host = new FakeDirectHost();
  const ctrl = host.newController();

  ctrl.onFirstDown(new Offset(200, 400), 100);
  directUpdate(ctrl, [new Offset(200, 400), new Offset(400, 400)], 110);
  assert.equal(directUpdate(ctrl, [], 190), true);
  assert.equal(host.buzzCount, 1);
  assert.deepEqual(host.events, ['rippleR', 'to(300,400)', 'R:down', 'R:up', 'relMod']);
  assert.equal(host.wheels.length, 0);
});

test('ui/TouchGestureLogicTest.directTwoFingerPinchPansCanvasWithoutClicking', () => {
  const host = new FakeDirectHost();
  const ctrl = host.newController();

  ctrl.onFirstDown(new Offset(200, 400), 100);
  directUpdate(ctrl, [new Offset(200, 400), new Offset(400, 400)], 110);
  directUpdate(ctrl, [new Offset(150, 400), new Offset(450, 400)], 150);
  assert.equal(ctrl.mode, DirectGesture.TwoPinch);
  assert.equal(directUpdate(ctrl, [], 200), true);
  assert.ok(host.pinchPanCount > 0);
  assert.equal(host.wheels.length, 0);
  assert.equal(host.events.length, 0);
});

test('ui/TouchGestureLogicTest.directTwoFingerParallelSwipeUpScrollsDownAndMovesCursorFirst', () => {
  const host = new FakeDirectHost();
  const ctrl = host.newController(24, 3);

  ctrl.onFirstDown(new Offset(200, 400), 100);
  directUpdate(ctrl, [new Offset(200, 400), new Offset(400, 400)], 110);
  assert.equal(ctrl.mode, DirectGesture.TwoPending);

  directUpdate(ctrl, [new Offset(200, 340), new Offset(400, 340)], 140);
  assert.equal(ctrl.mode, DirectGesture.TwoScroll);
  assert.equal(host.pinchPanCount, 0);
  assert.ok(host.wheels.length > 0);
  assert.ok(host.wheels.every(([delta, horizontal]: [number, boolean]): boolean => delta < 0 && !horizontal));
  assert.equal(host.events[0], 'to(300,400)');
  assert.ok(host.events[1].startsWith('wheel(-'));
  assert.equal(host.events.filter((e: string): boolean => e.startsWith('to(')).length, 1);
  assert.equal(host.events.filter((e: string): boolean => e.startsWith('L:') || e.startsWith('R:')).length, 0);

  assert.equal(directUpdate(ctrl, [new Offset(200, 340)], 170), false);
  assert.equal(ctrl.mode, DirectGesture.Done);
  assert.equal(directUpdate(ctrl, [], 190), true);
});

test('ui/TouchGestureLogicTest.directTwoFingerParallelSwipeLeftScrollsRight', () => {
  const host = new FakeDirectHost();
  const ctrl = host.newController(24, 3);

  ctrl.onFirstDown(new Offset(400, 300), 100);
  directUpdate(ctrl, [new Offset(400, 300), new Offset(400, 420)], 110);
  directUpdate(ctrl, [new Offset(340, 300), new Offset(340, 420)], 140);

  assert.equal(ctrl.mode, DirectGesture.TwoScroll);
  assert.equal(host.pinchPanCount, 0);
  assert.ok(host.wheels.length > 0);
  assert.ok(host.wheels.every(([delta, horizontal]: [number, boolean]): boolean => delta > 0 && horizontal));
  assert.equal(host.events[0], 'to(400,360)');
  assert.equal(directUpdate(ctrl, [], 180), true);
});

test('ui/TouchGestureLogicTest.directThumbAnchoredPinchEntersPinchWithoutWheel', () => {
  const host = new FakeDirectHost();
  const ctrl = host.newController(8, 1);

  ctrl.onFirstDown(new Offset(100, 100), 100);
  directUpdate(ctrl, [new Offset(100, 100), new Offset(160, 100)], 110);
  assert.equal(ctrl.mode, DirectGesture.TwoPending);

  directUpdate(ctrl, [new Offset(100, 100), new Offset(180, 100)], 150);
  assert.equal(ctrl.mode, DirectGesture.TwoPinch);
  assert.ok(host.pinchPanCount > 0);
  assert.equal(host.wheels.length, 0);
  assert.equal(host.events.length, 0);

  directUpdate(ctrl, [new Offset(100, 140), new Offset(180, 140)], 190);
  assert.equal(ctrl.mode, DirectGesture.TwoPinch);
  assert.equal(host.wheels.length, 0);
  assert.equal(directUpdate(ctrl, [], 220), true);
});

test('ui/TouchGestureLogicTest.directSloppyParallelScrollEntersScrollWithoutPinch', () => {
  const host = new FakeDirectHost();
  const ctrl = host.newController(8, 1);

  ctrl.onFirstDown(new Offset(100, 100), 100);
  directUpdate(ctrl, [new Offset(100, 100), new Offset(100, 160)], 110);
  assert.equal(ctrl.mode, DirectGesture.TwoPending);

  directUpdate(ctrl, [new Offset(100, 114), new Offset(100, 177)], 150);
  assert.equal(ctrl.mode, DirectGesture.TwoScroll);
  assert.equal(host.pinchPanCount, 0);
  assert.ok(host.wheels.length > 0);
  assert.ok(host.wheels.every(([delta, horizontal]: [number, boolean]): boolean => delta > 0 && !horizontal));

  directUpdate(ctrl, [new Offset(100, 100), new Offset(100, 220)], 190);
  assert.equal(ctrl.mode, DirectGesture.TwoScroll);
  assert.equal(host.pinchPanCount, 0);
  assert.equal(directUpdate(ctrl, [], 220), true);
});

test('ui/TouchGestureLogicTest.directTwoFingerFastScrollEmitsFlingInertia', () => {
  const host = new FakeDirectHost();
  const ctrl = host.newController(24, 3);

  ctrl.onFirstDown(new Offset(200, 500), 100);
  directUpdate(ctrl, [new Offset(200, 500), new Offset(400, 500)], 110);
  directUpdate(ctrl, [new Offset(200, 430), new Offset(400, 430)], 130);
  directUpdate(ctrl, [new Offset(200, 340), new Offset(400, 340)], 150);
  assert.equal(directUpdate(ctrl, [], 165), true);

  assert.equal(host.flings.length, 1);
  assert.ok(host.flings[0][1] < -160);
});

test('ui/TouchGestureLogicTest.directTwoFingerPausedScrollDoesNotEmitFling', () => {
  const host = new FakeDirectHost();
  const ctrl = host.newController(24, 3);

  ctrl.onFirstDown(new Offset(200, 500), 100);
  directUpdate(ctrl, [new Offset(200, 500), new Offset(400, 500)], 110);
  directUpdate(ctrl, [new Offset(200, 430), new Offset(400, 430)], 130);
  assert.equal(directUpdate(ctrl, [], 280), true);

  assert.equal(host.flings.length, 0);
});

test('ui/TouchGestureLogicTest.directDoubleTapAnchorsCoordinateAndSuppressesMicroJitter', () => {
  const host = new FakeDirectHost();
  const ctrl = host.newController(8, 1);

  ctrl.onFirstDown(new Offset(300, 400), 100);
  assert.equal(directUpdate(ctrl, [], 150), true);
  ctrl.onGestureFinally();
  assert.deepEqual(host.events, ['rippleL', 'to(300,400)', 'L:down', 'L:up', 'relMod']);
  host.events.length = 0;

  ctrl.onFirstDown(new Offset(318, 405), 300);
  directUpdate(ctrl, [new Offset(328, 411)], 320);
  assert.equal(ctrl.mode, DirectGesture.Pending);
  assert.equal(host.panDeltas.length, 0);
  assert.equal(directUpdate(ctrl, [], 350), true);
  ctrl.onGestureFinally();
  assert.deepEqual(host.events, ['rippleL', 'to(300,400)', 'L:down', 'L:up', 'relMod']);
});

test('ui/TouchGestureLogicTest.directTripleTapKeepsSameAnchorAndOutsideWindowResetsAnchor', () => {
  const host = new FakeDirectHost();
  const ctrl = host.newController(8, 1);

  ctrl.onFirstDown(new Offset(300, 400), 100);
  assert.equal(directUpdate(ctrl, [], 140), true);
  ctrl.onGestureFinally();
  host.events.length = 0;

  ctrl.onFirstDown(new Offset(315, 408), 490);
  assert.equal(directUpdate(ctrl, [], 530), true);
  ctrl.onGestureFinally();
  assert.deepEqual(host.events, ['rippleL', 'to(300,400)', 'L:down', 'L:up', 'relMod']);
  host.events.length = 0;

  ctrl.onFirstDown(new Offset(320, 412), 730);
  assert.equal(directUpdate(ctrl, [], 770), true);
  ctrl.onGestureFinally();
  assert.deepEqual(host.events, ['rippleL', 'to(300,400)', 'L:down', 'L:up', 'relMod']);
  host.events.length = 0;

  ctrl.onFirstDown(new Offset(315, 408), 1200);
  assert.equal(directUpdate(ctrl, [], 1240), true);
  ctrl.onGestureFinally();
  assert.deepEqual(host.events, ['rippleL', 'to(315,408)', 'L:down', 'L:up', 'relMod']);
});

test('ui/TouchGestureLogicTest.directAbortedGestureClearsDoubleTapAnchor', () => {
  const host = new FakeDirectHost();
  const ctrl = host.newController(8, 1);

  ctrl.onFirstDown(new Offset(300, 400), 100);
  assert.equal(directUpdate(ctrl, [], 140), true);
  ctrl.onGestureFinally();
  host.events.length = 0;

  ctrl.onFirstDown(new Offset(305, 402), 200);
  ctrl.cancelActiveGesture();

  ctrl.onFirstDown(new Offset(312, 406), 260);
  assert.equal(directUpdate(ctrl, [], 300), true);
  ctrl.onGestureFinally();
  assert.deepEqual(host.events, ['rippleL', 'to(312,406)', 'L:down', 'L:up', 'relMod']);
});

test('ui/TouchGestureLogicTest.pinchSlopPxEnforcedInTrackpadAndDirect', () => {
  for (const continuePinch of [false, true]) {
    const padHost = new FakeTrackpadHost();
    const pad = padHost.newController(8, 1, 30);
    const directHost = new FakeDirectHost();
    const direct = directHost.newController(8, 1, 30);
    const thumb = new Offset(100, 100);
    pad.onFirstDown(thumb, 100);
    direct.onFirstDown(thumb, 100);
    const frame = (span: number, ms: number): void => {
      const pts = [thumb, thumb.plus(new Offset(span, 0))];
      padUpdate(pad, pts, ms);
      directUpdate(direct, pts, ms);
    };
    frame(60, 110);
    frame(80, 140);
    assert.equal(pad.mode, PadGesture.TwoPending);
    assert.equal(direct.mode, DirectGesture.TwoPending);
    assert.equal(padHost.pinchPanCount, 0);
    assert.equal(directHost.pinchPanCount, 0);
    if (continuePinch) {
      frame(91, 160);
      assert.equal(pad.mode, PadGesture.TwoPinchLocal);
      assert.equal(direct.mode, DirectGesture.TwoPinch);
      assert.equal(padHost.pinchPanCount, 1);
      assert.equal(directHost.pinchPanCount, 1);
    }
    assert.equal(padUpdate(pad, [], 190), true);
    assert.equal(directUpdate(direct, [], 190), true);
    assert.ok(padHost.wheels.length === 0 && directHost.wheels.length === 0);
    assert.ok(padHost.events.length === 0 && directHost.events.length === 0);
  }
});

test('ui/TouchGestureLogicTest.anchoredSlowPinchUsesOnlyLastFrameAndStableIds', () => {
  const host = new FakeDirectHost();
  const ctrl = host.newController(8);
  ctrl.onFirstDown(Offset.Zero, 0, 91);
  const frame = (span: number, ms: number, reverse: boolean = false): void => {
    const pair = [new TouchPoint(91, Offset.Zero, ms), new TouchPoint(12, new Offset(span, 0), ms)];
    ctrl.onTouchPoints(reverse ? [pair[1], pair[0]] : pair, ms);
  };
  frame(60, 10);
  frame(74, 30, true);
  assert.equal(ctrl.mode, DirectGesture.TwoPending);
  assert.equal(host.pinchPanCount, 0);
  frame(80, 50);
  assert.equal(ctrl.mode, DirectGesture.TwoPinch);
  assert.deepEqual(host.pinchSpans, [[74, 80]]);
  assert.ok(host.events.length === 0 && host.wheels.length === 0);
  assert.equal(directUpdate(ctrl, [], 60), true);
  assert.equal(host.pinchEnds, 1);
});

test('ui/TouchGestureLogicTest.oneStationaryCandidateRequiresConsecutiveEvidence', () => {
  const host = new FakeTrackpadHost();
  const ctrl = host.newController(8);
  ctrl.onFirstDown(Offset.Zero, 0);
  const frame = (span: number, ms: number): boolean => padUpdate(ctrl, [Offset.Zero, new Offset(span, 0)], ms);
  frame(60, 10);
  frame(71, 20);
  frame(68, 30);
  frame(72, 40);
  assert.equal(ctrl.mode, PadGesture.TwoPending);
  frame(73, 50);
  assert.equal(ctrl.mode, PadGesture.TwoPinchLocal);
  assert.equal(host.pinchPanCount, 1);
  assert.equal(host.wheels.length, 0);
});

test('ui/TouchGestureLogicTest.sameDirectionTenAndTwentyEightScrollsDespiteLargeSpanChange', () => {
  const host = new FakeDirectHost();
  const ctrl = host.newController(8);
  ctrl.onFirstDown(Offset.Zero, 0);
  directUpdate(ctrl, [Offset.Zero, new Offset(0, 60)], 10);
  directUpdate(ctrl, [new Offset(0, 10), new Offset(0, 88)], 60);
  assert.equal(ctrl.mode, DirectGesture.TwoScroll);
  assert.equal(host.events[0], 'to(0,30)');
  assert.equal(host.wheels.length, 1);
  assert.ok(host.wheels[0][0] > 0);
  assert.equal(host.wheels[0][1], false);
  assert.equal(host.pinchPanCount, 0);
});

test('ui/TouchGestureLogicTest.onlyEarlyLowVolumeScrollCanReconsiderAndRebaseWithoutJump', () => {
  for (const [elapsed, offset] of [[180, 9], [181, 9], [30, 60]]) {
    const host = new FakeDirectHost();
    const ctrl = host.newController(8);
    ctrl.onFirstDown(Offset.Zero, 0);
    directUpdate(ctrl, [Offset.Zero, new Offset(60, 0)], 10);
    directUpdate(ctrl, [new Offset(0, offset), new Offset(60, offset)], 40);
    assert.equal(ctrl.mode, DirectGesture.TwoScroll);
    directUpdate(ctrl, [new Offset(-9, 0), new Offset(69, 0)], 40 + elapsed);
    assert.equal(host.pinchPanCount, 0);
    if (elapsed === 180) {
      assert.equal(ctrl.mode, DirectGesture.TwoPinch);
      directUpdate(ctrl, [new Offset(-9, 40), new Offset(69, 40)], 240);
      assert.deepEqual(host.pinchSpans, [[78, 78]]);
      assert.equal(host.wheels.length, 1);
      directUpdate(ctrl, [], 245);
      assert.equal(host.flings.length, 0);
    } else {
      assert.equal(ctrl.mode, DirectGesture.TwoScroll);
    }
  }
});

test('ui/TouchGestureLogicTest.warmStartUsesAccumulatedAxisButOnlyLastDeltaAndHardwareVelocity', () => {
  const host = new FakeTrackpadHost();
  const ctrl = host.newController(24);
  ctrl.onFirstDown(Offset.Zero, 0);
  const frame = (x: number, y: number, ms: number): void => {
    const p = new Offset(x, y);
    padUpdate(ctrl, [p, p.plus(new Offset(60, 0))], ms);
  };
  frame(0, 0, 60);
  frame(0, 7, 117);
  frame(1, 8, 118);
  assert.equal(ctrl.mode, PadGesture.TwoScroll);
  assert.equal(host.wheels.length, 0);
  frame(2, 11, 142);
  assert.deepEqual(host.wheels, [[12, false]]);
  for (let i = 1; i <= 5; i++) {
    frame(2 + i * 5, 11 + i * 6, 142 + 16 * i);
  }
  assert.ok(host.wheels.every((w: [number, boolean]): boolean => !w[1]));
  frame(55, 41, 238);
  assert.equal(host.wheels[host.wheels.length - 1][1], true);
  assert.equal(host.wheels.filter((w: [number, boolean]): boolean => w[1]).length, 1);
});

test('ui/TouchGestureLogicTest.slowScrollKeepsFractionalDebtForFling', () => {
  const carry = new WheelCarry();
  assert.equal(carry.add(-11.5), 0);
  assert.equal(carry.add(-1), -12);
  assert.equal(carry.add(-11.5), -12);
  const host = new FakeDirectHost();
  const ctrl = host.newController(24);
  ctrl.onFirstDown(Offset.Zero, 0);
  directUpdate(ctrl, [Offset.Zero, new Offset(60, 0)], 61);
  directUpdate(ctrl, [new Offset(0, 9), new Offset(60, 9)], 161);
  assert.equal(ctrl.mode, DirectGesture.TwoPending);
  directUpdate(ctrl, [new Offset(0, 10), new Offset(60, 10)], 171);
  assert.equal(ctrl.mode, DirectGesture.TwoScroll);
  assert.equal(host.wheels.length, 0);
  directUpdate(ctrl, [], 181);
  assert.equal(host.flings.length, 1);
  near(host.flings[0][0], 0, 0);
  assert.equal(host.flingCarry!.add(9), 12);
});

test('ui/TouchGestureLogicTest.brakingTapNeverClicksButDragStillWorks', () => {
  const padHost = new FakeTrackpadHost();
  padHost.braking = true;
  const touchHost = new FakeDirectHost();
  touchHost.braking = true;
  touchHost.zoom = 2;
  const pad = padHost.newController(8);
  const touch = touchHost.newController(8);
  for (const move of [false, true]) {
    pad.onFirstDown(Offset.Zero, 0);
    touch.onFirstDown(Offset.Zero, 0);
    if (move) {
      padUpdate(pad, [new Offset(20, 0)], 20);
      directUpdate(touch, [new Offset(20, 0)], 20);
    }
    padUpdate(pad, [], 40);
    directUpdate(touch, [], 40);
    assert.equal(pad.hasPendingTap(), false);
  }
  assert.equal(padHost.deltaDts.length, 1);
  assert.equal(padHost.events.some((e: string): boolean => e.startsWith('L:')), false);
  assert.equal(touchHost.events.length, 0);
  assert.deepEqual(touchHost.panDeltas, [[20, 0]]);
  assert.deepEqual(touchHost.panFlings, [new Offset(1000, 0)]);
});

test('ui/TouchGestureLogicTest.scrollRecontactRebasesAndDoesNotRetarget', () => {
  for (const gap of [160, 161]) {
    const host = new FakeDirectHost();
    const touch = host.newController(8);
    touch.onFirstDown(Offset.Zero, 0);
    directUpdate(touch, [Offset.Zero, new Offset(60, 0)], 10);
    directUpdate(touch, [new Offset(0, 10), new Offset(60, 10)], 30);
    directUpdate(touch, [new Offset(0, 10)], 40);
    const pair = (y: number, ms: number): boolean => touch.onTouchPoints(
      [new TouchPoint(0, new Offset(0, y), ms), new TouchPoint(42, new Offset(300, y), ms)],
      ms,
    );
    pair(200, 40 + gap);
    assert.equal(host.wheels.length, 1);
    pair(220, 60 + gap);
    assert.equal(host.wheels.length, gap === 160 ? 2 : 1);
    assert.equal(host.events.filter((e: string): boolean => e.startsWith('to(')).length, 1);
    assert.equal(host.pinchPanCount, 0);
  }
});

test('ui/TouchGestureLogicTest.staggeredLiftDecaysFromLastMotion', () => {
  function velocity(idle: number): number {
    const host = new FakeTrackpadHost();
    const pad = host.newController(8);
    pad.onFirstDown(Offset.Zero, 0);
    padUpdate(pad, [Offset.Zero, new Offset(60, 0)], 10);
    padUpdate(pad, [new Offset(0, 20), new Offset(60, 20)], 50);
    padUpdate(pad, [new Offset(0, 20)], 55);
    padUpdate(pad, [], 50 + idle);
    return host.flings.length === 1 ? host.flings[0][1] : 0;
  }
  const speed = velocity(45);
  assert.ok(speed > 500);
  near(velocity(10), speed, 0.001);
  near(velocity(90), speed * 0.4, 0.001);
  near(velocity(120), 0, 0);
  near(velocity(121), 0, 0);
});

test('ui/TouchGestureLogicTest.pinchHandoffPansOnlyDirectAfterDeadZoneAndKeepsTrackpadQuiet', () => {
  const padHost = new FakeTrackpadHost();
  const host = new FakeDirectHost();
  host.zoom = 2;
  const pad = padHost.newController(8);
  const touch = host.newController(8);
  pad.onFirstDown(Offset.Zero, 0);
  touch.onFirstDown(Offset.Zero, 0);
  const frame = (ms: number, points: ReadonlyArray<Offset>): void => {
    padUpdate(pad, points, ms);
    directUpdate(touch, points, ms);
  };
  frame(10, [Offset.Zero, new Offset(60, 0)]);
  frame(30, [Offset.Zero, new Offset(80, 0)]);
  frame(40, [Offset.Zero]);
  frame(50, [new Offset(8, 0)]);
  assert.equal(host.panDeltas.length, 0);
  frame(60, [new Offset(9, 0)]);
  assert.equal(touch.mode, DirectGesture.Pan);
  frame(70, [new Offset(11, 3)]);
  assert.deepEqual(host.panDeltas, [[2, 3]]);
  frame(80, []);
  assert.ok(host.events.length === 0 && padHost.events.length === 0);
});

test('ui/TouchGestureLogicTest.directPanRecontactStaysPinchUntilAllUp', () => {
  const host = new FakeDirectHost();
  host.zoom = 2;
  const ctrl = host.newController(8);
  ctrl.onFirstDown(Offset.Zero, 0);
  directUpdate(ctrl, [Offset.Zero, new Offset(60, 0)], 10);
  directUpdate(ctrl, [Offset.Zero, new Offset(80, 0)], 30);
  directUpdate(ctrl, [Offset.Zero], 40);
  directUpdate(ctrl, [new Offset(12, 0)], 60);
  assert.equal(ctrl.mode, DirectGesture.Pan);
  directUpdate(ctrl, [new Offset(12, 0), new Offset(132, 0)], 70);
  assert.equal(host.pinchPanCount, 1);
  directUpdate(ctrl, [new Offset(12, 60), new Offset(132, 60)], 90);
  assert.equal(ctrl.mode, DirectGesture.TwoPinch);
  assert.deepEqual(host.pinchSpans[host.pinchSpans.length - 1], [120, 120]);
  directUpdate(ctrl, [], 100);
  assert.equal(host.pinchEnds, 1);
  assert.ok(host.wheels.length === 0 && host.events.length === 0 && host.flings.length === 0);
});

test('ui/TouchGestureLogicTest.pendingTapTracksPerIdThroughTravelReorderingReplacementAndLift', () => {
  for (let scenario = 0; scenario <= 5; scenario++) {
    const host = new FakeDirectHost();
    const ctrl = host.newController(8);
    ctrl.onFirstDown(Offset.Zero, 0);
    directUpdate(ctrl, [Offset.Zero, new Offset(60, 0)], 10);
    switch (scenario) {
      case 0:
        directUpdate(ctrl, [Offset.Zero], 20);
        directUpdate(ctrl, [new Offset(8, 0)], 30);
        directUpdate(ctrl, [Offset.Zero], 40);
        break;
      case 1:
        ctrl.onTouchPoints([new TouchPoint(1, new Offset(60, 0), 20), new TouchPoint(7, Offset.Zero, 20)], 20);
        break;
      case 2:
        ctrl.onFingerLift(new TouchPoint(1, new Offset(60, 8), 20));
        break;
      case 3:
        directUpdate(ctrl, [new Offset(0, 12), new Offset(60, 12)], 20);
        directUpdate(ctrl, [Offset.Zero, new Offset(60, 0), new Offset(20, 0)], 30);
        break;
      case 4:
        directUpdate(ctrl, [Offset.Zero, new Offset(60, 0), new Offset(20, 0)], 20);
        directUpdate(ctrl, [new Offset(0, 8), new Offset(60, -8), new Offset(20, 0)], 30);
        break;
      case 5:
        ctrl.onGestureFinally();
        break;
      default:
        break;
    }
    directUpdate(ctrl, [], 70);
    assert.ok(host.events.every((e: string): boolean => !e.startsWith('R:') && !e.startsWith('L:')));
    assert.equal(host.keyboardToggleCount, 0);
  }
});

test('ui/TouchGestureLogicTest.blackBarDownAllowsOnlyLocalPanAndZoom', () => {
  const host = new FakeDirectHost();
  host.zoom = 2;
  const ctrl = host.newController(8);
  ctrl.onFirstDown(Offset.Zero, 0, 0, false);
  assert.equal(ctrl.longPressRemainingMs(0), null);
  ctrl.onLongPressTimeout();
  directUpdate(ctrl, [new Offset(0, 14)], 340);
  assert.equal(ctrl.mode, DirectGesture.Pan);
  directUpdate(ctrl, [], 350);
  assert.deepEqual(host.panDeltas, [[0, 14]]);
  for (const span of [60, 100]) {
    ctrl.onFirstDown(Offset.Zero, 410, 0, false);
    directUpdate(ctrl, [Offset.Zero, new Offset(60, 0)], 420);
    directUpdate(ctrl, [new Offset(0, 12), new Offset(span, 12)], 440);
    directUpdate(ctrl, [], 450);
  }
  assert.deepEqual(host.pinchSpans, [[60, 60], [60, 100]]);
  assert.ok(host.events.length === 0 && host.wheels.length === 0 && host.flings.length === 0);
});

test('ui/TouchGestureLogicTest.twoFingerTapIneligibleAfterMoveOrLateSecondFinger', () => {
  const padHost = new FakeTrackpadHost();
  const pad = padHost.newController();
  pad.onFirstDown(new Offset(300, 300), 100);
  padUpdate(pad, [new Offset(350, 300)], 120);
  assert.equal(pad.mode, PadGesture.TrackpadMove);
  padUpdate(pad, [new Offset(350, 300), new Offset(450, 300)], 140);
  assert.equal(padUpdate(pad, [], 180), true);
  assert.equal(padHost.events.filter((e: string): boolean => e.startsWith('R:')).length, 0);

  const directHost = new FakeDirectHost();
  const direct = directHost.newController();
  direct.onFirstDown(new Offset(300, 300), 100);
  directUpdate(direct, [new Offset(350, 300)], 120);
  assert.equal(direct.mode, DirectGesture.Pan);
  directUpdate(direct, [new Offset(350, 300), new Offset(450, 300)], 140);
  assert.equal(directUpdate(direct, [], 180), true);
  assert.equal(directHost.events.filter((e: string): boolean => e.startsWith('R:')).length, 0);
});

test('ui/TouchGestureLogicTest.twoFingerScrollStaggeredLiftWithin120msEmitsFlingAndFirstFrameIgnoresDwell', () => {
  const padHost = new FakeTrackpadHost();
  const pad = padHost.newController(24, 3);
  pad.onFirstDown(new Offset(200, 500), 100);
  padUpdate(pad, [new Offset(200, 500), new Offset(400, 500)], 110);
  padUpdate(pad, [new Offset(200, 430), new Offset(400, 430)], 310);
  assert.equal(pad.mode, PadGesture.TwoScroll);
  assert.equal(padUpdate(pad, [new Offset(200, 430)], 325), false);
  assert.equal(pad.mode, PadGesture.Done);
  assert.equal(padHost.flings.length, 0);
  assert.equal(padUpdate(pad, [], 405), true);
  assert.equal(padHost.flings.length, 1);
  assert.ok(padHost.flings[0][1] < -160);

  const directHost = new FakeDirectHost();
  const direct = directHost.newController(24, 3);
  direct.onFirstDown(new Offset(200, 500), 100);
  directUpdate(direct, [new Offset(200, 500), new Offset(400, 500)], 110);
  directUpdate(direct, [new Offset(200, 430), new Offset(400, 430)], 310);
  assert.equal(direct.mode, DirectGesture.TwoScroll);
  assert.equal(directUpdate(direct, [new Offset(200, 430)], 325), false);
  assert.equal(directUpdate(direct, [], 475), true);
  assert.equal(directHost.flings.length, 0);
});

test('ui/TouchGestureLogicTest.brakingTwoFingerTapNeverRightClicks', () => {
  const padHost = new FakeTrackpadHost();
  padHost.braking = true;
  const directHost = new FakeDirectHost();
  directHost.braking = true;
  const pad = padHost.newController(8);
  const direct = directHost.newController(8);

  pad.onFirstDown(new Offset(100, 100), 0);
  direct.onFirstDown(new Offset(100, 100), 0);
  padUpdate(pad, [new Offset(100, 100), new Offset(160, 100)], 10);
  directUpdate(direct, [new Offset(100, 100), new Offset(160, 100)], 10);
  padUpdate(pad, [], 50);
  directUpdate(direct, [], 50);

  assert.ok(padHost.events.every((e: string): boolean => !e.startsWith('R:')));
  assert.ok(directHost.events.every((e: string): boolean => !e.startsWith('R:')));
});

test('ui/TouchGestureLogicTest.scrollAxisLockRequiresHorizontalToExceedVerticalBy20Percent', () => {
  const vHost = new FakeDirectHost();
  const vCtrl = vHost.newController(8, 1);
  vCtrl.onFirstDown(Offset.Zero, 0);
  directUpdate(vCtrl, [Offset.Zero, new Offset(60, 0)], 10);
  directUpdate(vCtrl, [new Offset(11, 10), new Offset(71, 10)], 40);
  assert.equal(vCtrl.mode, DirectGesture.TwoScroll);
  assert.ok(vHost.wheels.length > 0);
  assert.ok(vHost.wheels.every((w: [number, boolean]): boolean => !w[1]));

  const hHost = new FakeDirectHost();
  const hCtrl = hHost.newController(8, 1);
  hCtrl.onFirstDown(Offset.Zero, 0);
  directUpdate(hCtrl, [Offset.Zero, new Offset(60, 0)], 10);
  directUpdate(hCtrl, [new Offset(15, 10), new Offset(75, 10)], 40);
  assert.equal(hCtrl.mode, DirectGesture.TwoScroll);
  assert.ok(hHost.wheels.length > 0);
  assert.ok(hHost.wheels.every((w: [number, boolean]): boolean => w[1]));
});

test('ui/TouchGestureLogicTest.pinchInterruptedByThirdFingerStillCallsOnPinchEnded', () => {
  const host = new FakeDirectHost();
  const ctrl = host.newController(8, 1);
  ctrl.onFirstDown(Offset.Zero, 0);
  directUpdate(ctrl, [Offset.Zero, new Offset(60, 0)], 10);
  directUpdate(ctrl, [Offset.Zero, new Offset(90, 0)], 30);
  assert.equal(ctrl.mode, DirectGesture.TwoPinch);
  directUpdate(ctrl, [Offset.Zero, new Offset(90, 0), new Offset(40, 40)], 50);
  assert.equal(directUpdate(ctrl, [], 80), true);
  assert.equal(host.pinchEnds, 1);
});

test('ui/TouchGestureLogicTest.lateThirdFingerAfterTwoFingerHoldDoesNotToggleKeyboard', () => {
  const padHost = new FakeTrackpadHost();
  const directHost = new FakeDirectHost();
  const pad = padHost.newController(8);
  const direct = directHost.newController(8);

  pad.onFirstDown(new Offset(100, 100), 0);
  direct.onFirstDown(new Offset(100, 100), 0);
  padUpdate(pad, [new Offset(100, 100), new Offset(160, 100)], 10);
  directUpdate(direct, [new Offset(100, 100), new Offset(160, 100)], 10);
  padUpdate(pad, [new Offset(100, 100), new Offset(160, 100), new Offset(220, 100)], 300);
  directUpdate(direct, [new Offset(100, 100), new Offset(160, 100), new Offset(220, 100)], 300);
  padUpdate(pad, [], 330);
  directUpdate(direct, [], 330);

  assert.equal(padHost.keyboardToggleCount, 0);
  assert.equal(directHost.keyboardToggleCount, 0);
});

test('ui/TouchGestureLogicTest.fourFingerTapTogglesKeyboardOnceInBothModes', () => {
  const points = [new Offset(50, 40), new Offset(90, 50), new Offset(140, 40), new Offset(190, 50)];
  const pad = new FakeTrackpadHost();
  const direct = new FakeDirectHost();
  const trackpad = pad.newController();
  const touch = direct.newController();
  trackpad.onFirstDown(points[0], 10);
  touch.onFirstDown(points[0], 10);
  padUpdate(trackpad, points, 40);
  directUpdate(touch, points, 40);
  padUpdate(trackpad, [], 90);
  directUpdate(touch, [], 90);
  assert.equal(pad.keyboardToggleCount, 1);
  assert.equal(direct.keyboardToggleCount, 1);
  assert.ok(pad.wheels.length === 0 && direct.wheels.length === 0);
});

test('ui/TouchGestureLogicTest.staggeredFourFingerTapTogglesKeyboardOnceInBothModes', () => {
  const p1 = new Offset(50, 40);
  const p2 = new Offset(90, 50);
  const p3 = new Offset(140, 40);
  const p4 = new Offset(190, 50);
  const pad = new FakeTrackpadHost();
  const direct = new FakeDirectHost();
  const trackpad = pad.newController();
  const touch = direct.newController();

  trackpad.onFirstDown(p1, 10);
  touch.onFirstDown(p1, 10);
  padUpdate(trackpad, [p1, p2], 25);
  directUpdate(touch, [p1, p2], 25);
  padUpdate(trackpad, [p1, p2, p3], 40);
  directUpdate(touch, [p1, p2, p3], 40);
  padUpdate(trackpad, [p1, p2, p3, p4], 55);
  directUpdate(touch, [p1, p2, p3, p4], 55);
  padUpdate(trackpad, [p1, p2, p3], 75);
  directUpdate(touch, [p1, p2, p3], 75);
  padUpdate(trackpad, [p1, p2], 90);
  directUpdate(touch, [p1, p2], 90);
  padUpdate(trackpad, [p1], 105);
  directUpdate(touch, [p1], 105);
  padUpdate(trackpad, [], 120);
  directUpdate(touch, [], 120);

  assert.equal(pad.keyboardToggleCount, 1);
  assert.equal(direct.keyboardToggleCount, 1);
});

test('ui/TouchGestureLogicTest.fiveFingerTapDoesNotToggleKeyboard', () => {
  const points = [
    new Offset(50, 40),
    new Offset(90, 50),
    new Offset(140, 40),
    new Offset(190, 50),
    new Offset(240, 40),
  ];
  const pad = new FakeTrackpadHost();
  const direct = new FakeDirectHost();
  const trackpad = pad.newController();
  const touch = direct.newController();
  trackpad.onFirstDown(points[0], 10);
  touch.onFirstDown(points[0], 10);
  padUpdate(trackpad, points, 40);
  directUpdate(touch, points, 40);
  padUpdate(trackpad, [], 90);
  directUpdate(touch, [], 90);
  assert.equal(pad.keyboardToggleCount, 0);
  assert.equal(direct.keyboardToggleCount, 0);
});

test('ui/TouchGestureLogicTest.fourFingerRecontactAfterLiftDoesNotToggleKeyboard', () => {
  const p1 = new Offset(50, 40);
  const p2 = new Offset(90, 50);
  const p3 = new Offset(140, 40);
  const p4 = new Offset(190, 50);
  const pad = new FakeTrackpadHost();
  const direct = new FakeDirectHost();
  const trackpad = pad.newController();
  const touch = direct.newController();

  trackpad.onFirstDown(p1, 10);
  touch.onFirstDown(p1, 10);
  padUpdate(trackpad, [p1, p2, p3, p4], 30);
  directUpdate(touch, [p1, p2, p3, p4], 30);
  padUpdate(trackpad, [p1, p2, p3], 50);
  directUpdate(touch, [p1, p2, p3], 50);
  padUpdate(trackpad, [p1, p2, p3, p4], 70);
  directUpdate(touch, [p1, p2, p3, p4], 70);
  padUpdate(trackpad, [], 100);
  directUpdate(touch, [], 100);

  assert.equal(pad.keyboardToggleCount, 0);
  assert.equal(direct.keyboardToggleCount, 0);
});

test('ui/TouchGestureLogicTest.abortedDragReleasesModifiersInTrackpadAndDirect', () => {
  const padHost = new FakeTrackpadHost();
  const pad = padHost.newController(8, 1);
  pad.onFirstDown(new Offset(100, 100), 0);
  padUpdate(pad, [], 30);
  pad.onFirstDown(new Offset(100, 100), 80);
  padUpdate(pad, [new Offset(140, 100)], 100);
  assert.equal(pad.mode, PadGesture.Dragging);
  pad.cancelActiveGesture();
  assert.equal(padHost.events.includes('L:up'), true);
  assert.equal(padHost.events.includes('relMod'), true);
  assert.equal(padHost.flings.length, 0);

  const directHost = new FakeDirectHost();
  const direct = directHost.newController(8, 1);
  direct.onFirstDown(new Offset(100, 100), 0);
  direct.onLongPressTimeout();
  directUpdate(direct, [new Offset(140, 100)], 350);
  assert.equal(direct.mode, DirectGesture.Drag);
  direct.cancelActiveGesture();
  assert.equal(directHost.events.includes('dragEnd'), true);
  assert.equal(directHost.events.includes('relMod'), true);
  assert.equal(directHost.panFlings.length, 0);
});

test('ui/TouchGestureLogicTest.trackpadTapHapticFiresOnceOnConfirmedTapAndNotOnCancelDragOrSuppress', () => {
  const tapHost = new FakeTrackpadHost();
  const tapCtrl = tapHost.newController();
  tapCtrl.onFirstDown(new Offset(500, 500), 100);
  assert.equal(padUpdate(tapCtrl, [], 140), true);
  assert.equal(tapHost.tapHapticCount, 0);
  tapCtrl.onPendingTapTimeout(tapHost.scheduledToken!);
  assert.equal(tapHost.tapHapticCount, 1);

  const cancelHost = new FakeTrackpadHost();
  const cancelCtrl = cancelHost.newController();
  cancelCtrl.onFirstDown(new Offset(500, 500), 100);
  assert.equal(padUpdate(cancelCtrl, [], 140), true);
  cancelCtrl.cancelPendingTap();
  assert.equal(cancelHost.tapHapticCount, 0);

  // Active gesture cancelled before lift -> no pending tap, no fling
  const activeCancelHost = new FakeTrackpadHost();
  const activeCancelCtrl = activeCancelHost.newController();
  activeCancelCtrl.onFirstDown(new Offset(500, 500), 100);
  activeCancelCtrl.cancelActiveGesture();
  assert.equal(activeCancelCtrl.hasPendingTap(), false);
  assert.equal(activeCancelHost.tapHapticCount, 0);
  assert.equal(activeCancelHost.flings.length, 0);

  const dragHost = new FakeTrackpadHost();
  const dragCtrl = dragHost.newController();
  dragCtrl.onFirstDown(new Offset(500, 500), 100);
  padUpdate(dragCtrl, [], 140);
  dragCtrl.onFirstDown(new Offset(504, 502), 220);
  padUpdate(dragCtrl, [new Offset(540, 502)], 260);
  assert.equal(padUpdate(dragCtrl, [], 320), true);
  assert.equal(dragHost.tapHapticCount, 0);
  assert.equal(dragHost.tapDragHapticCount, 1);

  const suppressHost = new FakeTrackpadHost();
  suppressHost.braking = true;
  const suppressCtrl = suppressHost.newController();
  suppressCtrl.onFirstDown(new Offset(500, 500), 100);
  assert.equal(padUpdate(suppressCtrl, [], 140), true);
  assert.equal(suppressHost.tapHapticCount, 0);
});

test('ui/TouchGestureLogicTest.directTapHapticFiresOnceOnConfirmedTapAndNotOnPanZoomCancelOrSuppress', () => {
  const tapHost = new FakeDirectHost();
  const tapCtrl = tapHost.newController();
  tapCtrl.onFirstDown(new Offset(320, 440), 100);
  assert.equal(directUpdate(tapCtrl, [], 150), true);
  assert.equal(tapHost.tapHapticCount, 1);

  const panHost = new FakeDirectHost();
  const panCtrl = panHost.newController();
  panCtrl.onFirstDown(new Offset(300, 400), 100);
  directUpdate(panCtrl, [new Offset(360, 410)], 130);
  assert.equal(directUpdate(panCtrl, [], 170), true);
  assert.equal(panHost.tapHapticCount, 0);

  const zoomHost = new FakeDirectHost();
  const zoomCtrl = zoomHost.newController();
  zoomCtrl.onFirstDown(new Offset(200, 400), 100);
  directUpdate(zoomCtrl, [new Offset(200, 400), new Offset(400, 400)], 110);
  directUpdate(zoomCtrl, [new Offset(140, 400), new Offset(460, 400)], 150);
  assert.equal(directUpdate(zoomCtrl, [], 190), true);
  assert.equal(zoomHost.tapHapticCount, 0);

  const brakeHost = new FakeDirectHost();
  brakeHost.braking = true;
  const brakeCtrl = brakeHost.newController();
  brakeCtrl.onFirstDown(new Offset(320, 440), 100);
  assert.equal(directUpdate(brakeCtrl, [], 140), true);
  assert.equal(brakeHost.tapHapticCount, 0);

  const offVideoHost = new FakeDirectHost();
  const offVideoCtrl = offVideoHost.newController();
  offVideoCtrl.onFirstDown(new Offset(10, 10), 100, 0, false);
  assert.equal(directUpdate(offVideoCtrl, [], 140), true);
  assert.equal(offVideoHost.tapHapticCount, 0);

  const cancelHost = new FakeDirectHost();
  cancelHost.zoom = 2;
  const cancelCtrl = cancelHost.newController();
  cancelCtrl.onFirstDown(new Offset(320, 440), 100);
  cancelCtrl.cancelActiveGesture();
  assert.equal(cancelHost.tapHapticCount, 0);
  assert.equal(cancelHost.events.length, 0);
  assert.equal(cancelHost.panFlings.length, 0);
});

test('ui/TouchGestureLogicTest.nativeTapTrackerEmitsOnlyCleanSingleFingerShortTap', () => {
  const tracker = new NativeTapTracker(24, 300);

  tracker.onDown(100, 200, 1000, 1, true, false, [0.25, 0.5], 7);
  tracker.onMove(110, 210, 1);
  const tap = tracker.onUp(112, 212, 1180, 1, [0.26, 0.51]);
  assert.deepEqual(tap, new NativeTap(7, new Offset(0.26, 0.51)));

  tracker.onDown(100, 200, 2000, 1, true, false, [0.25, 0.5], 8);
  tracker.onMove(130, 200, 1);
  assert.equal(tracker.onUp(100, 200, 2100, 1, [0.25, 0.5]), null);

  tracker.onDown(100, 200, 3000, 1, true, false, [0.25, 0.5], 9);
  tracker.onMove(100, 200, 2);
  assert.equal(tracker.onUp(100, 200, 3100, 1, [0.25, 0.5]), null);

  tracker.onDown(100, 200, 4000, 1, true, false, [0.25, 0.5], 10);
  assert.equal(tracker.onUp(100, 200, 4300, 1, [0.25, 0.5]), null);

  tracker.onDown(100, 200, 5000, 1, true, false, [0.25, 0.5], 11);
  tracker.cancel();
  assert.equal(tracker.onUp(100, 200, 5050, 1, [0.25, 0.5]), null);

  tracker.onDown(100, 200, 6000, 1, true, false, null, 12);
  assert.equal(tracker.onUp(100, 200, 6050, 1, [0.25, 0.5]), null);

  tracker.onDown(100, 200, 7000, 1, false, false, [0.25, 0.5], 13);
  assert.equal(tracker.onUp(100, 200, 7050, 1, [0.25, 0.5]), null);

  tracker.onDown(100, 200, 8000, 1, true, true, [0.25, 0.5], 14);
  assert.equal(tracker.onUp(100, 200, 8050, 1, [0.25, 0.5]), null);
});
