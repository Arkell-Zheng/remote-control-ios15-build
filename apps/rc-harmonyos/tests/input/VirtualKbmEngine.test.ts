import test from 'node:test';
import { registerHooks } from 'node:module';
import { readFileSync } from 'node:fs';
import assert from 'node:assert/strict';
import { KbmBinding, KbmBlankTapMode, KbmCameraMode, KbmControl, KbmControlType, KbmControlHaptic, KbmKeyCatalog, KbmLayouts, KbmMouseAction, KbmOverlaySnapshot, KbmProfile, KbmStickMode, KbmTriggerMode, KbmWheelSector } from '../../entry/src/main/ets/v2/input/VirtualKbmModels';
import type { KbmInputSink, KbmTimerScheduler, KbmViewport } from '../../entry/src/main/ets/v2/input/VirtualKbmModels';
import { HapticLevel } from '../../entry/src/main/ets/v2/model/Models';
import { DefaultKbmGestureEngine, KbmHapticCue, toHapticLevel, KBM_AUTO_UNLOCK_DEBOUNCE_MS, KBM_AUTO_RELOCK_DEBOUNCE_MS } from '../../entry/src/main/ets/v2/input/VirtualKbmEngine';
interface Timer {
  at: number;
  period: number;
  run: () => void;
}
class IO implements KbmInputSink, KbmTimerScheduler {
  events: string[] = [];
  timers = new Map<string, Timer>();
  now = 0;
  sendKey(k: number, d: boolean) { this.events.push('k' + k + ':' + d); }
  sendMouseButton(b: number, d: boolean) { this.events.push('b' + b + ':' + d); }
  sendMouseDelta(x: number, y: number) { this.events.push('d' + x + ',' + y); }
  sendWheel(d: number, h: boolean) { this.events.push('w' + d + ':' + h); }
  releaseAll() { assert.equal(this.timers.size, 0); this.events.push('release'); }
  scheduleOnce(k: string, ms: number, run: () => void) { this.timers.set(k, { at: this.now + ms, period: 0, run }); }
  scheduleRepeat(k: string, ms: number, period: number, run: () => void) { this.timers.set(k, { at: this.now + ms, period, run }); }
  cancel(k: string) { this.timers.delete(k); }
  cancelAll() { this.timers.clear(); }
  advance(ms: number) {
    const end = this.now + ms;
    while (this.timers.size) {
      const [key, t] = [...this.timers].sort((a, b) => a[1].at - b[1].at)[0];
      if (t.at > end)
        break;
      this.now = t.at;
      if (t.period)
        t.at += t.period;
      else
        this.timers.delete(key);
      t.run();
    }
    this.now = end;
  }
}
const equal = (expected: object | string | number | boolean | null, actual: object | string | number | boolean | null) => assert.deepEqual(actual, expected);
const isFalse = (b: boolean) => assert.equal(b, false);
const isNull = (v: object | string | number | null) => assert.equal(v, null);
const w = KbmKeyCatalog.SCAN_W, d = KbmKeyCatalog.SCAN_D;
const viewport: KbmViewport = { widthPx: 1000, heightPx: 500, density: 1, isPortrait: false };
const key = (id: string, x: number, ...keyIds: string[]) => new KbmControl({ id, type: KbmControlType.KEY, x, y: 50, binding: new KbmBinding({ keyIds }) });
const mouse = (mouseAction: KbmMouseAction) => new KbmBinding({ mouseAction });
const orb = new KbmControl({ id: 'orb', type: KbmControlType.LOOK_ORB, x: 20, y: 50 });
const fire = new KbmControl({ id: 'fire', type: KbmControlType.FIRE_AIM, x: 40, y: 50, binding: mouse(KbmMouseAction.LMB) });
const stick = new KbmControl({ id: 'stick', type: KbmControlType.STICK, x: 20, y: 50 });
const wheel = new KbmControl({ id: 'wheel', type: KbmControlType.WHEEL, x: 50, y: 50, sectors: Array.from({ length: 6 }, (_, i) => new KbmWheelSector(i, new KbmBinding({ keyIds: [String(i + 1)] }))) });
const scroll = key('scroll', 60).copy({ binding: mouse(KbmMouseAction.WHEEL_DOWN) });
interface Setup {
  mode?: KbmCameraMode;
  sensitivity?: number;
  testing?: boolean;
  size?: KbmViewport;
  blankTapMode?: KbmBlankTapMode;
}
function fixture() {
  const io = new IO();
  const engine = new DefaultKbmGestureEngine(io, io);
  return { io, engine,
    advance: (ms: number) => io.advance(ms),
    expect: (...events: string[]) => { assert.deepEqual(io.events, events); io.events.length = 0; },
    setup: (controls: KbmControl[], opts: Setup = {}) => engine.updateConfig(new KbmProfile({ id: 'p', name: 'Profile', builtin: false,
      cameraMode: opts.mode ?? KbmCameraMode.PASSTHROUGH, sensitivity: opts.sensitivity, layouts: new KbmLayouts({ landscape: controls, portrait: controls }), blankTapMode: opts.blankTapMode }), opts.size ?? viewport, opts.testing ?? false),
    down: (id: number, x: number, y = 250) => engine.onPointerDown(id, x, y, io.now),
    move: (id: number, x: number, y = 250) => engine.onPointerMove(id, x, y, io.now),
    up: (id: number, x: number, y = 250) => engine.onPointerUp(id, x, y, io.now)
  };
}

test('input/VirtualKbmEngineTest.combosAreModifierFirstAndSharedUntilLastRelease', () => {
  const { expect, setup, down, up } = fixture();
  setup([key("a", 20, "W", "Ctrl", "Shift"), key("b", 40, "Ctrl")]);
  down(1, 200);
  down(2, 400);
  expect("k29:true", "k42:true", `k${w}:true`);
  up(1, 200);
  expect(`k${w}:false`, "k42:false");
  up(2, 400);
  expect("k29:false");
});

test('input/VirtualKbmEngineTest.reverseHitOrderMinimumDiameterAndToggleTap', () => {
  const { engine, advance, expect, setup, down, up } = fixture();
  const top = key("top", 20, "W").copy({ scale: .65, triggerMode: KbmTriggerMode.TOGGLE });
  setup([key("back", 20, "D"), top, key("tap", 40, "W").copy({ triggerMode: KbmTriggerMode.TAP })]);
  down(1, 221);
  up(1, 221);
  equal(new Set(["top"]), engine.getSnapshot().activeToggleIds);
  down(2, 400);
  up(2, 400);
  advance(60);
  expect(`k${w}:true`);
  down(1, 200);
  up(1, 200);
  assert.ok(engine.getSnapshot().activeToggleIds.size === 0);
  down(2, 400);
  up(2, 400);
  advance(59);
  expect(`k${w}:false`, `k${w}:true`);
  advance(1);
  expect(`k${w}:false`);
  isFalse(down(3, 800));
});

test('input/VirtualKbmEngineTest.holdRepeatsUntilLostUpAndNonHoldIsOneShot', () => {
  const { engine, advance, expect, setup, down, up } = fixture();
  setup([scroll, key("up", 80).copy({ binding: mouse(KbmMouseAction.WHEEL_UP), triggerMode: KbmTriggerMode.TAP })]);
  down(1, 600);
  down(2, 800);
  advance(219);
  expect("w-120:false", "w120:false");
  advance(111);
  expect("w-120:false", "w-120:false");
  engine.onSyncActivePointers(new Set([2]));
  equal(new Set(["up"]), engine.getSnapshot().pressedControlIds);
  advance(1000);
  expect();
});

test('input/VirtualKbmEngineTest.multiLookPointersAllContributeWithoutBlockingEachOther', () => {
  const { expect, setup, down, move, up } = fixture();
  setup([fire, orb], { mode: KbmCameraMode.FPS_LOOK, sensitivity: .5 });
  down(1, 800);
  move(1, 804);
  down(2, 400);
  move(2, 401);
  move(1, 806);
  expect("d2,0", "b0:true", "d1,0");
  move(2, 405);
  down(3, 200);
  move(3, 201);
  move(1, 810);
  expect("d2,0", "d2,0");
  move(3, 205);
  move(1, 814);
  up(3, 205);
  up(2, 405);
  move(1, 818);
  expect("b1:true", "d2,0", "d2,0", "b1:false", "b0:false", "d2,0");
  up(1, 818);
});

test('input/VirtualKbmEngineTest.threeFingerFpsClawKeepsStickAndFireWhileBlankFingerLooksEvenAfterFireDrift', () => {
  const { engine, expect, setup, down, move, up } = fixture();
  setup([stick, fire], { mode: KbmCameraMode.FPS_LOOK });
  down(1, 200);
  move(1, 200, 215);
  down(2, 400);
  move(2, 405);
  down(3, 800);
  move(3, 830, 240);
  expect(`k${w}:true`, "b0:true", "d5,0", "d30,-10");
  equal(new Set(["stick", "fire"]), engine.getSnapshot().pressedControlIds);
  assert.ok(engine.getSnapshot().isAimingOrFiring);
  move(3, 860, 240);
  expect("d30,0");
  engine.onSyncActivePointers(new Set([1, 3]));
  move(3, 865, 240);
  up(3, 865, 240);
  up(1, 200, 215);
  expect("b0:false", "d5,0", `k${w}:false`);
  equal(new KbmOverlaySnapshot(), engine.getSnapshot());
});

test('input/VirtualKbmEngineTest.stationaryFpsOrbTimeoutHoldsRightAndBlankFingerStillLooks', () => {
  const { advance, expect, setup, down, move, up } = fixture();
  setup([orb, fire], { mode: KbmCameraMode.FPS_LOOK });
  down(1, 800);
  down(2, 200);
  down(3, 400);
  advance(80);
  move(2, 201);
  move(1, 805);
  expect("b0:true", "b1:true", "d5,0");
  move(2, 204);
  move(1, 815);
  up(1, 815);
  move(2, 208);
  up(2, 208);
  move(3, 405);
  up(3, 405);
  expect("d3,0", "d10,0", "d4,0", "b1:false", "d5,0", "b0:false");
});

test('input/VirtualKbmEngineTest.orbTimeoutAndBlankMmoDragShareRightButton', () => {
  const { advance, expect, setup, down, move, up } = fixture();
  setup([orb, key("right", 40).copy({ binding: mouse(KbmMouseAction.RMB) })], { mode: KbmCameraMode.MMO_BLANK_RMB });
  isFalse(down(1, 800));
  isFalse(move(1, 805));
  isFalse(up(1, 805));
  down(2, 200);
  advance(79);
  expect();
  advance(1);
  expect("b1:true");
  down(3, 400);
  down(4, 800);
  assert.ok(move(4, 807));
  move(2, 201);
  up(2, 201);
  up(3, 400);
  move(4, 810);
  expect("d7,0", "d1,0", "d3,0");
  assert.ok(up(4, 810));
  expect("b1:false");
});

test('input/VirtualKbmEngineTest.stickHasRadialAndDirectionalHysteresisAndSendsOnlyChanges', () => {
  const { engine, expect, setup, down, move, up } = fixture();
  setup([stick, key("w", 50, "W")]);
  down(1, 200);
  move(1, 200, 240);
  expect();
  move(1, 200, 239);
  move(1, 200, 241);
  expect(`k${w}:true`);
  move(1, 210, 230);
  expect();
  move(1, 214, 230);
  move(1, 210, 230);
  expect(`k${d}:true`);
  move(1, 205, 230);
  expect(`k${d}:false`);
  move(1, 200, 242);
  expect(`k${w}:false`);
  down(2, 500);
  move(1, 200, 100);
  equal([0, -37], engine.getSnapshot().stickKnobOffsetPx);
  up(1, 200, 100);
  expect(`k${w}:true`);
  up(2, 500);
  expect(`k${w}:false`);
});

test('input/VirtualKbmEngineTest.edgeClampedFixedStickAndKeyUseRenderedCentersAtScale', () => {
  const { engine, expect, setup, down, move, up } = fixture();
  const edgeStick = stick.copy({ x: 4, y: 94, scale: 1.5 });
  const edgeKey = key("key", 96, "D").copy({ y: 6, scale: 1.5 });
  setup([edgeStick, edgeKey], { size: ({ widthPx: 1024, heightPx: 512, density: 2, isPortrait: false }) });
  assert.ok(down(1, 177, 335));
  equal([177, 335], engine.getSnapshot().stickCenterPx);
  equal([0, 0], engine.getSnapshot().stickKnobOffsetPx);
  expect();
  move(1, 177, 280);
  up(1, 177, 280);
  expect(`k${w}:true`, `k${w}:false`);
  isFalse(down(2, 41, 481));
  assert.ok(down(3, 898, 72));
  up(3, 898, 72);
  expect(`k${d}:true`, `k${d}:false`);
});

test('input/VirtualKbmEngineTest.oversizedFixedStickUsesViewportMidpoint', () => {
  const { engine, expect, setup, down, up } = fixture();
  setup([stick.copy({ x: 96, y: 6 })], { size: ({ widthPx: 160, heightPx: 200, density: 2, isPortrait: true }) });
  assert.ok(down(1, 80, 100));
  equal([80, 100], engine.getSnapshot().stickCenterPx);
  up(1, 80, 100);
  expect();
});

test('input/VirtualKbmEngineTest.freeStickWakesOnlyInEmptyZoneAndClaimsOnePointer', () => {
  const { engine, expect, setup, down, move, up } = fixture();
  setup([stick.copy({ stickMode: KbmStickMode.FREE }), key("key", 30, "W")]);
  isFalse(down(1, 450, 350));
  isFalse(down(2, 300, 200));
  down(3, 300);
  isFalse(engine.getSnapshot().stickActive);
  up(3, 300);
  expect(`k${w}:true`, `k${w}:false`);
  down(4, 100, 410);
  isFalse(down(5, 150, 440));
  equal([100, 410], engine.getSnapshot().stickCenterPx);
  move(4, 80, 430);
  engine.onPointerCancel(4);
  isFalse(engine.getSnapshot().stickActive);
  isNull(engine.getSnapshot().stickCenterPx);
  expect("k31:true", "k30:true", "k31:false", "k30:false");
});

test('input/VirtualKbmEngineTest.shortTapLocksWheelWithPriorityOverControlsAndOutsideDismisses', () => {
  const { engine, advance, expect, setup, down, up } = fixture();
  setup([wheel, key("under", 50, "D").copy({ y: 38 })]);
  down(1, 500);
  advance(139);
  up(1, 500);
  assert.ok(engine.getSnapshot().wheelTapLocked);
  assert.ok(down(2, 500, 190));
  assert.ok(up(2, 500, 190));
  expect("k2:true");
  advance(60);
  expect("k2:false");
  isNull(engine.getSnapshot().expandedWheelControlId);
  down(3, 500);
  up(3, 500);
  assert.ok(down(4, 700));
  up(4, 700);
  isFalse(engine.getSnapshot().wheelTapLocked);
  expect();
});

test('input/VirtualKbmEngineTest.wheelTimerCenterCancelAndAllSixDragSectors', () => {
  const { engine, advance, expect, setup, down, move, up } = fixture();
  setup([wheel]);
  down(1, 500);
  advance(140);
  equal("wheel", engine.getSnapshot().expandedWheelControlId);
  isFalse(engine.getSnapshot().wheelTapLocked);
  move(1, 530);
  up(1, 505);
  expect();
  for (let n = 0; n < 6; n++) {
    const angle = n * Math.PI / 3;
    const x = Math.trunc(500 + 60 * Math.sin(angle));
    const y = Math.trunc(250 - 60 * Math.cos(angle));
    down(2, 500);
    move(2, x, y);
    equal(n, engine.getSnapshot().wheelHighlightSector);
    up(2, x, y);
    expect(`k${n + 2}:true`);
    advance(60);
    expect(`k${n + 2}:false`);
    isNull(engine.getSnapshot().wheelCenterPx);
  }
});

test('input/VirtualKbmEngineTest.wheelHoldTracksCurrentFingerAndShortMovesRelativeToWheelCenter', () => {
  const { engine, advance, expect, setup, down, move, up } = fixture();
  setup([wheel]);
  down(1, 500, 240);
  move(1, 500, 234);
  advance(139);
  isNull(engine.getSnapshot().expandedWheelControlId);
  advance(1);
  equal(0, engine.getSnapshot().wheelHighlightSector);
  move(1, 500, 241);
  isNull(engine.getSnapshot().wheelHighlightSector);
  move(1, 500, 235);
  equal(0, engine.getSnapshot().wheelHighlightSector);
  up(1, 500, 235);
  advance(60);
  expect("k2:true", "k2:false");
  isNull(engine.getSnapshot().expandedWheelControlId);
});

test('input/VirtualKbmEngineTest.wheelClampsAndDoesNotFireOnStationaryLongPressNearEdge', () => {
  const { engine, advance, expect, setup, down, up } = fixture();
  setup([wheel.copy({ x: 4, y: 6 })], { size: { ...viewport, density: 2 } });
  down(1, 40, 30);
  advance(145);
  equal([180, 180], engine.getSnapshot().wheelCenterPx);
  up(1, 40, 30);
  expect();
});

test('input/VirtualKbmEngineTest.unlockRequiresAnEdgeAndIgnoresRepeatedValues', () => {
  const { engine, advance, expect, setup, down } = fixture();
  setup([scroll], { mode: KbmCameraMode.FPS_LOOK });
  engine.onRemoteRelativeMouse(false);
  advance(KBM_AUTO_UNLOCK_DEBOUNCE_MS);
  isFalse(engine.getSnapshot().effectiveCursorUnlocked);
  engine.onRemoteRelativeMouse(true);
  advance(KBM_AUTO_RELOCK_DEBOUNCE_MS);
  down(2, 600);
  engine.onRemoteRelativeMouse(false);
  engine.onRemoteRelativeMouse(false);
  advance(KBM_AUTO_UNLOCK_DEBOUNCE_MS);
  expect("w-120:false", "w-120:false", "w-120:false", "release");
  assert.ok(engine.getSnapshot().autoUnlocked);
  isFalse(down(3, 600));
  engine.toggleManualCursorUnlock();
  engine.onRemoteRelativeMouse(false);
  advance(KBM_AUTO_UNLOCK_DEBOUNCE_MS);
  isFalse(engine.getSnapshot().effectiveCursorUnlocked);
  engine.toggleManualCursorUnlock();
  assert.ok(engine.getSnapshot().effectiveCursorUnlocked);
  engine.onRemoteRelativeMouse(true);
  advance(KBM_AUTO_RELOCK_DEBOUNCE_MS);
  isFalse(engine.getSnapshot().effectiveCursorUnlocked);
  engine.toggleManualCursorUnlock();
  engine.onRemoteRelativeMouse(true);
  advance(KBM_AUTO_RELOCK_DEBOUNCE_MS);
  assert.ok(engine.getSnapshot().effectiveCursorUnlocked);
  engine.onRemoteRelativeMouse(false);
  advance(KBM_AUTO_UNLOCK_DEBOUNCE_MS);
  engine.onRemoteRelativeMouse(true);
  advance(KBM_AUTO_RELOCK_DEBOUNCE_MS);
  isFalse(engine.getSnapshot().effectiveCursorUnlocked);
  isFalse(engine.getSnapshot().autoUnlocked);
});

test('input/VirtualKbmEngineTest.relativeBeforeConfigAndAcrossModeOrProfileChangeStillArmsUnlock', () => {
  const { io, engine, advance, setup } = fixture();
  engine.onRemoteRelativeMouse(true);
  setup([], { mode: KbmCameraMode.FPS_LOOK });
  advance(200);
  engine.onRemoteRelativeMouse(false);
  advance(350);
  assert.ok(engine.getSnapshot().autoUnlocked);
  setup([], { mode: KbmCameraMode.PASSTHROUGH });
  engine.onRemoteRelativeMouse(true);
  advance(200);
  assert.ok(io.timers.size === 0);
  setup([], { mode: KbmCameraMode.MMO_BLANK_RMB });
  advance(200);
  engine.onRemoteRelativeMouse(false);
  advance(350);
  assert.ok(engine.getSnapshot().autoUnlocked);
  engine.onRemoteRelativeMouse(true);
  advance(200);
  engine.updateConfig(new KbmProfile({ id: "next", name: "Next", builtin: false, cameraMode: KbmCameraMode.MMO_BLANK_RMB }), viewport, false);
  advance(200);
  engine.onRemoteRelativeMouse(false);
  advance(350);
  assert.ok(engine.getSnapshot().autoUnlocked);
});

test('input/VirtualKbmEngineTest.autoUnlockAndRelockUseExactBoundariesWithoutRestartOnRepeatedSamples', () => {
  const { engine, advance, setup } = fixture();
  setup([], { mode: KbmCameraMode.FPS_LOOK });
  engine.onRemoteRelativeMouse(true);
  advance(200);
  engine.onRemoteRelativeMouse(false);
  advance(349);
  isFalse(engine.getSnapshot().effectiveCursorUnlocked);
  engine.onRemoteRelativeMouse(false);
  advance(1);
  assert.ok(engine.getSnapshot().autoUnlocked);
  engine.onRemoteRelativeMouse(true);
  advance(199);
  assert.ok(engine.getSnapshot().autoUnlocked);
  engine.onRemoteRelativeMouse(true);
  advance(1);
  isFalse(engine.getSnapshot().effectiveCursorUnlocked);
  isFalse(engine.getSnapshot().autoUnlocked);
});

test('input/VirtualKbmEngineTest.releaseAndRotationRearmPendingTransitionsWithoutAnotherRemoteSample', () => {
  const { io, engine, advance, expect, setup, down } = fixture();
  setup([fire], { mode: KbmCameraMode.FPS_LOOK });
  engine.onRemoteRelativeMouse(true);
  advance(100);
  engine.releaseAll(false);
  advance(200);
  down(1, 400);
  engine.onRemoteRelativeMouse(false);
  advance(150);
  engine.releaseAll();
  expect("b0:true", "release");
  advance(350);
  assert.ok(engine.getSnapshot().autoUnlocked);
  engine.onRemoteRelativeMouse(true);
  advance(100);
  setup([fire], { mode: KbmCameraMode.FPS_LOOK, size: { ...viewport, isPortrait: true } });
  advance(200);
  isFalse(engine.getSnapshot().effectiveCursorUnlocked);
  assert.ok(io.timers.size === 0);
});

test('input/VirtualKbmEngineTest.autoUnlockClearsIdleWheelAndRearmedDebounceDoesNotReleaseTwice', () => {
  const { engine, advance, expect, setup, down, up } = fixture();
  setup([wheel], { mode: KbmCameraMode.FPS_LOOK });
  engine.onRemoteRelativeMouse(true);
  advance(200);
  down(1, 500);
  up(1, 500);
  assert.ok(engine.getSnapshot().wheelTapLocked);
  engine.onRemoteRelativeMouse(false);
  advance(350);
  assert.ok(engine.getSnapshot().autoUnlocked);
  isFalse(engine.getSnapshot().wheelTapLocked);
  isNull(engine.getSnapshot().expandedWheelControlId);
  engine.onRemoteRelativeMouse(true);
  advance(200);
  engine.onRemoteRelativeMouse(false);
  advance(100);
  engine.releaseAll(false);
  advance(350);
  assert.ok(engine.getSnapshot().autoUnlocked);
  expect();
});

test('input/VirtualKbmEngineTest.manualOverrideDuringDebounceLastsUntilNextRemoteEdge', () => {
  const { engine, advance, setup } = fixture();
  setup([], { mode: KbmCameraMode.FPS_LOOK });
  engine.onRemoteRelativeMouse(true);
  advance(200);
  engine.onRemoteRelativeMouse(false);
  advance(349);
  engine.toggleManualCursorUnlock();
  engine.onRemoteRelativeMouse(false);
  engine.releaseAll(false);
  advance(500);
  assert.ok(engine.getSnapshot().effectiveCursorUnlocked);
  isFalse(engine.getSnapshot().autoUnlocked);
  engine.onRemoteRelativeMouse(true);
  advance(200);
  isFalse(engine.getSnapshot().effectiveCursorUnlocked);
  engine.onRemoteRelativeMouse(false);
  advance(350);
  assert.ok(engine.getSnapshot().autoUnlocked);
  engine.onRemoteRelativeMouse(true);
  advance(199);
  engine.toggleManualCursorUnlock();
  engine.onRemoteRelativeMouse(true);
  advance(500);
  isFalse(engine.getSnapshot().effectiveCursorUnlocked);
  engine.onRemoteRelativeMouse(false);
  advance(350);
  assert.ok(engine.getSnapshot().autoUnlocked);
});

test('input/VirtualKbmEngineTest.transientRelativeMouseJitterDoesNotFlashUnlockOrRelock', () => {
  const { engine, advance, expect, setup, down } = fixture();
  setup([fire], { mode: KbmCameraMode.FPS_LOOK });
  engine.onRemoteRelativeMouse(true);
  advance(100);
  engine.onRemoteRelativeMouse(false);
  advance(500);
  isFalse(engine.getSnapshot().effectiveCursorUnlocked);
  engine.onRemoteRelativeMouse(true);
  advance(KBM_AUTO_RELOCK_DEBOUNCE_MS);
  down(1, 400);
  expect("b0:true");
  for (let iter = 0; iter < 5; iter++) {
    engine.onRemoteRelativeMouse(false);
    advance(150);
    engine.onRemoteRelativeMouse(true);
    advance(80);
  }
  isFalse(engine.getSnapshot().effectiveCursorUnlocked);
  isFalse(engine.getSnapshot().autoUnlocked);
  expect();
  engine.onRemoteRelativeMouse(false);
  advance(KBM_AUTO_UNLOCK_DEBOUNCE_MS);
  expect("release");
  assert.ok(engine.getSnapshot().effectiveCursorUnlocked);
  assert.ok(engine.getSnapshot().autoUnlocked);
  for (let iter = 0; iter < 5; iter++) {
    engine.onRemoteRelativeMouse(true);
    advance(100);
    engine.onRemoteRelativeMouse(false);
    advance(80);
  }
  assert.ok(engine.getSnapshot().effectiveCursorUnlocked);
  assert.ok(engine.getSnapshot().autoUnlocked);
});

test('input/VirtualKbmEngineTest.cancelAndReleaseDoNotLeaveTimerOrPhantomKeys', () => {
  const { engine, advance, expect, setup, down, up } = fixture();
  setup([orb, scroll, wheel, key("W", 80, "W")]);
  down(1, 200);
  down(2, 600);
  down(3, 500);
  down(4, 800);
  engine.onPointerCancel(1);
  engine.onPointerCancel(4);
  expect("w-120:false", `k${w}:true`, `k${w}:false`);
  engine.releaseAll();
  advance(500);
  equal(new KbmOverlaySnapshot(), engine.getSnapshot());
  expect("release");
  isFalse(up(3, 500));
});

test('input/VirtualKbmEngineTest.configChangeWhileTapPendingSendsWireRelease', () => {
  const { advance, expect, setup, down, up } = fixture();
  setup([key("tap", 40, "W").copy({ triggerMode: KbmTriggerMode.TAP })]);
  down(1, 400);
  up(1, 400);
  expect(`k${w}:true`);
  setup([key("other", 40, "D")]);
  advance(200);
  expect("release");
});

test('input/VirtualKbmEngineTest.unchangedConfigKeepsHoldsAndTestingNeverReachesSink', () => {
  const { engine, advance, expect, setup, down, move } = fixture();
  setup([fire]);
  down(1, 400);
  setup([fire]);
  expect("b0:true");
  setup([fire, orb, scroll], { testing: true });
  expect("release");
  down(1, 400);
  down(2, 200);
  down(3, 600);
  advance(400);
  move(2, 250);
  equal(new Set(["fire", "orb", "scroll"]), engine.getSnapshot().pressedControlIds);
  engine.releaseAll();
  expect();
  equal(new KbmOverlaySnapshot(), engine.getSnapshot());
});

test('input/VirtualKbmEngineTest.fpsBlankTapModeOffAndLeft', () => {
  const { engine, advance, expect, setup, down, move, up } = fixture();
  setup([], { mode: KbmCameraMode.FPS_LOOK, blankTapMode: KbmBlankTapMode.OFF });
  down(1, 800);
  up(1, 800);
  advance(100);
  down(2, 800);
  advance(300);
  up(2, 800);
  expect();
  setup([wheel], { mode: KbmCameraMode.FPS_LOOK, blankTapMode: KbmBlankTapMode.LEFT });
  down(1, 800);
  advance(100);
  up(1, 800);
  expect("b0:true");
  advance(59);
  expect();
  advance(1);
  expect("b0:false");
  down(2, 800);
  advance(219);
  expect();
  advance(1);
  expect("b0:true");
  move(2, 815, 240);
  expect("d15,-10");
  up(2, 815, 240);
  expect("b0:false");
  advance(100);
  expect();
  down(3, 800);
  move(3, 806);
  advance(300);
  up(3, 806);
  expect("d6,0");
  down(3, 500);
  up(3, 500);
  assert.ok(engine.getSnapshot().wheelTapLocked);
  down(4, 800);
  up(4, 800);
  advance(100);
  expect();
});

test('input/VirtualKbmEngineTest.fpsUpOnlySwipeUsesSameRadialSlopAsMove', () => {
  const { advance, expect, setup, down, up } = fixture();
  setup([], { mode: KbmCameraMode.FPS_LOOK, blankTapMode: KbmBlankTapMode.LEFT, size: { ...viewport, density: 2 } });
  down(1, 800);
  up(1, 809, 259);
  down(2, 800);
  up(2, 812);
  advance(300);
  expect();
  down(3, 800);
  up(3, 811);
  advance(60);
  expect("b0:true", "b0:false");
});

test('input/VirtualKbmEngineTest.fourKeyAndModifierMouseCombosFollowCanonicalOrderAndRefCounting', () => {
  const { expect, setup, down, up } = fixture();
  const ctrl = KbmKeyCatalog.idToScan("Ctrl")!;
  const shift = KbmKeyCatalog.idToScan("Shift")!;
  const alt = KbmKeyCatalog.idToScan("Alt")!;
  const win = KbmKeyCatalog.idToScan("Win")!;
  const cKey = KbmKeyCatalog.idToScan("C")!;
  const fourKey = key("four", 20, "C", "Win", "Shift", "Ctrl");
  const modMouse = new KbmControl({ id: "cm", type: KbmControlType.KEY, x: 40, y: 50, binding: new KbmBinding({ keyIds: ["Alt", "Ctrl"], mouseAction: KbmMouseAction.LMB }) });
  setup([fourKey, modMouse]);
  down(1, 200);
  expect(`k${ctrl}:true`, `k${shift}:true`, `k${win}:true`, `k${cKey}:true`);
  down(2, 400);
  expect(`k${alt}:true`, "b0:true");
  up(1, 200);
  expect(`k${cKey}:false`, `k${win}:false`, `k${shift}:false`);
  up(2, 400);
  expect("b0:false", `k${alt}:false`, `k${ctrl}:false`);
});

test('input/VirtualKbmEngineTest.wheelActionCombosHoldAndTapModifiersCleanly', () => {
  const { advance, expect, setup, down, up } = fixture();
  const ctrl = KbmKeyCatalog.idToScan("Ctrl")!;
  const shift = KbmKeyCatalog.idToScan("Shift")!;
  const holdWheel = new KbmControl({ id: "hw", type: KbmControlType.KEY, x: 20, y: 50, binding: new KbmBinding({ keyIds: ["Ctrl"], mouseAction: KbmMouseAction.WHEEL_DOWN }), triggerMode: KbmTriggerMode.HOLD });
  const tapWheel = new KbmControl({ id: "tw", type: KbmControlType.KEY, x: 40, y: 50, binding: new KbmBinding({ keyIds: ["Shift", "Ctrl"], mouseAction: KbmMouseAction.WHEEL_UP }), triggerMode: KbmTriggerMode.TAP });
  setup([holdWheel, tapWheel]);
  down(1, 200);
  expect(`k${ctrl}:true`, "w-120:false");
  advance(220);
  expect("w-120:false");
  advance(110);
  expect("w-120:false");
  up(1, 200);
  expect(`k${ctrl}:false`);
  down(2, 400);
  up(2, 400);
  expect(`k${ctrl}:true`, `k${shift}:true`, "w120:false");
  advance(59);
  expect();
  advance(1);
  expect(`k${shift}:false`, `k${ctrl}:false`);
});

test('input/VirtualKbmEngineTest.isAimingOrFiringTracksFireAimBlankHoldAndLmbRmbKeysAndToggles', () => {
  const { engine, advance, setup, down, up } = fixture();
  const rmbHold = new KbmControl({ id: "rmb", type: KbmControlType.KEY, x: 20, y: 50, binding: mouse(KbmMouseAction.RMB), triggerMode: KbmTriggerMode.HOLD });
  const rmbToggle = new KbmControl({ id: "rmbT", type: KbmControlType.KEY, x: 60, y: 50, binding: mouse(KbmMouseAction.RMB), triggerMode: KbmTriggerMode.TOGGLE });
  const mmbHold = new KbmControl({ id: "mmb", type: KbmControlType.KEY, x: 70, y: 50, binding: mouse(KbmMouseAction.MMB), triggerMode: KbmTriggerMode.HOLD });
  const plainKey = key("k", 80, "W");
  setup([fire, rmbHold, rmbToggle, mmbHold, plainKey], { mode: KbmCameraMode.FPS_LOOK, blankTapMode: KbmBlankTapMode.LEFT });
  isFalse(engine.getSnapshot().isAimingOrFiring);
  down(1, 800);
  isFalse(engine.getSnapshot().isAimingOrFiring);
  up(1, 800);
  down(2, 700);
  isFalse(engine.getSnapshot().isAimingOrFiring);
  up(2, 700);
  down(3, 400);
  assert.ok(engine.getSnapshot().isAimingOrFiring);
  up(3, 400);
  isFalse(engine.getSnapshot().isAimingOrFiring);
  down(4, 900);
  isFalse(engine.getSnapshot().isAimingOrFiring);
  advance(220);
  assert.ok(engine.getSnapshot().isAimingOrFiring);
  up(4, 900);
  isFalse(engine.getSnapshot().isAimingOrFiring);
  down(5, 200);
  assert.ok(engine.getSnapshot().isAimingOrFiring);
  up(5, 200);
  isFalse(engine.getSnapshot().isAimingOrFiring);
  down(6, 600);
  up(6, 600);
  assert.ok(engine.getSnapshot().isAimingOrFiring);
  engine.releaseAll();
  isFalse(engine.getSnapshot().isAimingOrFiring);
});

test('input/VirtualKbmEngineTest.turboFiresImmediatelyRepeatsDeterministicallyAndStopsOnUpDuringHoldOrGap', () => {
  const { io, advance, expect } = fixture();
  const turboEngine = new DefaultKbmGestureEngine(io, io, () => 1.0, undefined, undefined);
  const turboKey = key("t", 20, "W").copy({ triggerMode: KbmTriggerMode.TURBO, turboRateHz: 8 });
  const profile = new KbmProfile({ id: "p", name: "Profile", builtin: false, cameraMode: KbmCameraMode.PASSTHROUGH, layouts: new KbmLayouts({ landscape: [turboKey], portrait: [turboKey] }) });
  turboEngine.updateConfig(profile, viewport, false);
  assert.ok(turboEngine.onPointerDown(1, 200, 250, io.now));
  expect(`k${w}:true`);
  advance(52);
  expect();
  advance(1);
  expect(`k${w}:false`);
  advance(72);
  expect();
  advance(1);
  expect(`k${w}:true`);
  advance(20);
  expect();
  assert.ok(turboEngine.onPointerUp(1, 200, 250, io.now));
  expect(`k${w}:false`);
  assert.ok(io.timers.size === 0);
  advance(500);
  expect();
  assert.ok(turboEngine.onPointerDown(2, 200, 250, io.now));
  expect(`k${w}:true`);
  advance(53);
  expect(`k${w}:false`);
  advance(20);
  assert.ok(turboEngine.onPointerUp(2, 200, 250, io.now));
  expect();
  assert.ok(io.timers.size === 0);
  advance(500);
  expect();
});

test('input/VirtualKbmEngineTest.turboRespectsJitterBoundsAndClampsHold', () => {
  const { io, advance, expect } = fixture();
  const jitters = [1.15, 1.15, 0.85, 0.85];
  const turboEngine = new DefaultKbmGestureEngine(io, io, () => jitters.shift() ?? 1.0, undefined, undefined);
  const turboKey = key("t", 20, "W").copy({ triggerMode: KbmTriggerMode.TURBO, turboRateHz: 4 });
  const profile = new KbmProfile({ id: "p", name: "Profile", builtin: false, cameraMode: KbmCameraMode.PASSTHROUGH, layouts: new KbmLayouts({ landscape: [turboKey], portrait: [turboKey] }) });
  turboEngine.updateConfig(profile, viewport, false);
  assert.ok(turboEngine.onPointerDown(1, 200, 250, io.now));
  expect(`k${w}:true`);
  advance(89);
  expect();
  advance(1);
  expect(`k${w}:false`);
  advance(183);
  expect();
  advance(1);
  expect(`k${w}:true`);
  advance(76);
  expect();
  advance(1);
  expect(`k${w}:false`);
  advance(135);
  expect();
  advance(1);
  expect(`k${w}:true`);
  turboEngine.onPointerCancel(1);
  expect(`k${w}:false`);
  assert.ok(io.timers.size === 0);
  advance(500);
  expect();
});

test('input/VirtualKbmEngineTest.turboSupportsCombosRefCountingWheelAndIsAimingOrFiring', () => {
  const { io, advance, expect } = fixture();
  const ctrl = KbmKeyCatalog.idToScan("Ctrl")!;
  const cKey = KbmKeyCatalog.idToScan("C")!;
  const turboEngine = new DefaultKbmGestureEngine(io, io, () => 1.0, undefined, undefined);
  const holdCtrl = key("ctrl", 20, "Ctrl");
  const turboCombo = key("combo", 40, "C", "Ctrl").copy({ triggerMode: KbmTriggerMode.TURBO, turboRateHz: 12 });
  const turboLmb = new KbmControl({ id: "lmb", type: KbmControlType.KEY, x: 60, y: 50, binding: mouse(KbmMouseAction.LMB), triggerMode: KbmTriggerMode.TURBO, turboRateHz: 8 });
  const turboWheel = new KbmControl({ id: "whl", type: KbmControlType.KEY, x: 80, y: 50, binding: mouse(KbmMouseAction.WHEEL_UP), triggerMode: KbmTriggerMode.TURBO, turboRateHz: 8 });
  const profile = new KbmProfile({ id: "p", name: "Profile", builtin: false, cameraMode: KbmCameraMode.PASSTHROUGH, layouts: new KbmLayouts({ landscape: [holdCtrl, turboCombo, turboLmb, turboWheel], portrait: [holdCtrl, turboCombo, turboLmb, turboWheel] }) });
  turboEngine.updateConfig(profile, viewport, false);
  assert.ok(turboEngine.onPointerDown(1, 200, 250, io.now));
  expect(`k${ctrl}:true`);
  assert.ok(turboEngine.onPointerDown(2, 400, 250, io.now));
  expect(`k${cKey}:true`);
  advance(35);
  expect(`k${cKey}:false`);
  advance(48);
  expect(`k${cKey}:true`);
  assert.ok(turboEngine.onPointerUp(1, 200, 250, io.now));
  expect();
  assert.ok(turboEngine.onPointerUp(2, 400, 250, io.now));
  expect(`k${cKey}:false`, `k${ctrl}:false`);
  assert.ok(io.timers.size === 0);
  isFalse(turboEngine.getSnapshot().isAimingOrFiring);
  assert.ok(turboEngine.onPointerDown(3, 600, 250, io.now));
  expect("b0:true");
  assert.ok(turboEngine.getSnapshot().isAimingOrFiring);
  advance(53);
  expect("b0:false");
  assert.ok(turboEngine.getSnapshot().isAimingOrFiring);
  assert.ok(turboEngine.onPointerUp(3, 600, 250, io.now));
  expect();
  isFalse(turboEngine.getSnapshot().isAimingOrFiring);
  assert.ok(turboEngine.onPointerDown(4, 800, 250, io.now));
  expect("w120:false");
  advance(53 + 73);
  expect("w120:false");
  assert.ok(turboEngine.onPointerUp(4, 800, 250, io.now));
  expect();
  assert.ok(io.timers.size === 0);
});

test('input/VirtualKbmEngineTest.turboMouseAndWheelShareModifiersAndLostUpStopsHoldAndGap', () => {
  const { io, advance, expect } = fixture();
  const turbo = new DefaultKbmGestureEngine(io, io, () => 1, undefined, undefined);
  const controls = [fire.copy({ binding: new KbmBinding({ keyIds: ["Shift", "Ctrl"], mouseAction: KbmMouseAction.RMB }), triggerMode: KbmTriggerMode.TURBO, turboRateHz: 8 }), scroll.copy({ binding: new KbmBinding({ keyIds: ["Ctrl"], mouseAction: KbmMouseAction.WHEEL_DOWN }), triggerMode: KbmTriggerMode.TURBO, turboRateHz: 8 })];
  turbo.updateConfig(new KbmProfile({ id: "p", name: "Profile", builtin: false, cameraMode: KbmCameraMode.FPS_LOOK, layouts: new KbmLayouts({ landscape: controls, portrait: controls }) }), viewport, false);
  turbo.onPointerDown(1, 400, 250, io.now);
  turbo.onPointerDown(2, 600, 250, io.now);
  expect("k29:true", "k42:true", "b1:true", "w-120:false");
  advance(53);
  expect("b1:false", "k42:false", "k29:false");
  advance(73);
  expect("k29:true", "k42:true", "b1:true", "w-120:false");
  turbo.onSyncActivePointers(new Set([2]));
  expect("b1:false", "k42:false");
  isFalse(turbo.getSnapshot().isAimingOrFiring);
  advance(53);
  expect("k29:false");
  turbo.onSyncActivePointers(new Set());
  assert.ok(io.timers.size === 0);
  advance(500);
  expect();
});

test('input/VirtualKbmEngineTest.turboHaltsCleanlyOnReleaseAllAndConfigChange', () => {
  const { io, advance, expect } = fixture();
  const turboEngine = new DefaultKbmGestureEngine(io, io, () => 1.0, undefined, undefined);
  const turboKey = key("t", 20, "W").copy({ triggerMode: KbmTriggerMode.TURBO, turboRateHz: 8 });
  const profile = new KbmProfile({ id: "p", name: "Profile", builtin: false, cameraMode: KbmCameraMode.PASSTHROUGH, layouts: new KbmLayouts({ landscape: [turboKey], portrait: [turboKey] }) });
  turboEngine.updateConfig(profile, viewport, false);
  assert.ok(turboEngine.onPointerDown(1, 200, 250, io.now));
  expect(`k${w}:true`);
  turboEngine.releaseAll();
  expect("release");
  assert.ok(io.timers.size === 0);
  advance(500);
  expect();
  assert.ok(turboEngine.onPointerDown(2, 200, 250, io.now));
  expect(`k${w}:true`);
  advance(53);
  expect(`k${w}:false`);
  const nextProfile = profile.copy({ id: "p2" });
  turboEngine.updateConfig(nextProfile, viewport, false);
  expect("release");
  assert.ok(io.timers.size === 0);
  advance(500);
  expect();
});

test('input/VirtualKbmEngineTest.kbmControlHapticMapsDirectlyToUnifiedHapticLevel', () => {
  for (const level of [KbmControlHaptic.OFF, KbmControlHaptic.LIGHT, KbmControlHaptic.MEDIUM, KbmControlHaptic.STRONG])
    assert.equal(toHapticLevel(level), level);
});

test('input/VirtualKbmEngineTest.hapticsPlayerIgnoresOffDoesNotThrottleRapidCallsAndPreviewDoesNotBlockNextPlay', async () => {
  const { advance } = fixture();
  const adapter = new URL('../../entry/src/main/ets/v2/input/VirtualKbmHaptics.ets', import.meta.url).href;
  // Run the shipped adapter and shared motor arbitration. Only the phone's vibrator is replaced.
  const kit = 'data:text/javascript,' + encodeURIComponent(`
    export const calls = [];
    export const vibrator = {
      HapticFeedback: { EFFECT_HARD: 'haptic.effect.hard' },
      isSupportEffectSync: () => true,
      stopVibrationSync: () => calls.push('stop'),
      startVibration: async (effect, attr) => calls.push([effect.intensity, attr.usage]),
    };
  `);
  const hooks = registerHooks({
    resolve(specifier, context, next) {
      return specifier === '@kit.SensorServiceKit' && context.parentURL === adapter
        ? { url: kit, shortCircuit: true } : next(specifier, context);
    },
    load(url, context, next) {
      return url === adapter ? { format: 'module-typescript', source: readFileSync(new URL(url)), shortCircuit: true }
        : next(url, context);
    },
  });
  try {
    const { VirtualKbmHapticsPlayer } = await import(adapter);
    const { calls } = await import(kit);
    const p = new VirtualKbmHapticsPlayer();
    assert.equal(calls.length, 0);
    p.play(KbmControlHaptic.OFF, KbmHapticCue.KEY_CLICK);
    p.play(HapticLevel.OFF);
    p.playPreview(KbmControlHaptic.OFF);
    assert.equal(calls.length, 0);
    p.play(KbmControlHaptic.LIGHT, KbmHapticCue.KEY_CLICK);
    assert.equal(calls.length, 1);
    advance(5);
    p.play(KbmControlHaptic.STRONG, KbmHapticCue.TRIGGER_HEAVY);
    assert.equal(calls.length, 2);
    advance(12);
    p.play(HapticLevel.MEDIUM);
    assert.equal(calls.length, 3);
    p.playPreview(KbmControlHaptic.STRONG);
    assert.equal(calls.length, 4);
    advance(1);
    p.play(KbmControlHaptic.MEDIUM, KbmHapticCue.WHEEL_TICK);
    assert.deepEqual(calls, [[30,'touch'],[100,'touch'],[62,'touch'],[100,'touch'],[62,'touch']]);
  } finally {
    hooks.deregister();
  }
});

test('input/VirtualKbmEngineTest.blankAreaHapticsFireOnFpsDownHoldAndMmoDragThreshold', () => {
  const { io, advance } = fixture();
  const blankCues = [] as KbmHapticCue[];
  const blankEngine = new DefaultKbmGestureEngine(io, io, undefined, undefined, (cue) => { blankCues.push(cue); });
  const fpsProfile = new KbmProfile({ id: "fps", name: "FPS", builtin: false, cameraMode: KbmCameraMode.FPS_LOOK, blankTapMode: KbmBlankTapMode.LEFT });
  blankEngine.updateConfig(fpsProfile, viewport, false);
  assert.ok(blankEngine.onPointerDown(1, 800, 250, io.now));
  equal([KbmHapticCue.LOOK_TOUCH], blankCues);
  advance(100);
  assert.ok(blankEngine.onPointerUp(1, 800, 250, io.now));
  equal([KbmHapticCue.LOOK_TOUCH], blankCues);
  blankCues.length = 0;
  assert.ok(blankEngine.onPointerDown(2, 800, 250, io.now));
  equal([KbmHapticCue.LOOK_TOUCH], blankCues);
  advance(219);
  equal([KbmHapticCue.LOOK_TOUCH], blankCues);
  advance(1);
  equal([KbmHapticCue.LOOK_TOUCH, KbmHapticCue.KEY_CLICK], blankCues);
  blankEngine.onPointerMove(2, 820, 240, io.now);
  blankEngine.onPointerUp(2, 820, 240, io.now);
  equal([KbmHapticCue.LOOK_TOUCH, KbmHapticCue.KEY_CLICK], blankCues);
  blankCues.length = 0;
  const mmoProfile = new KbmProfile({ id: "mmo", name: "MMO", builtin: false, cameraMode: KbmCameraMode.MMO_BLANK_RMB });
  blankEngine.updateConfig(mmoProfile, viewport, false);
  isFalse(blankEngine.onPointerDown(3, 800, 250, io.now));
  isFalse(blankEngine.onPointerMove(3, 805, 250, io.now));
  assert.ok(blankCues.length === 0);
  assert.ok(blankEngine.onPointerMove(3, 806, 250, io.now));
  equal([KbmHapticCue.LOOK_TOUCH], blankCues);
  assert.ok(blankEngine.onPointerMove(3, 820, 250, io.now));
  assert.ok(blankEngine.onPointerUp(3, 820, 250, io.now));
  equal([KbmHapticCue.LOOK_TOUCH], blankCues);
});

test('input/VirtualKbmEngineTest.wheelSameStepExpandDedupesOpenTickAndLockedTapChecksBinding', () => {
  const { io, advance } = fixture();
  const cues = [] as [
    KbmHapticCue,
    KbmControlHaptic
  ][];
  const wheelEngine = new DefaultKbmGestureEngine(io, io, undefined, (cue, level) => { cues.push([cue, level]); }, undefined);
  const partialWheel = new KbmControl({ id: "wheel", type: KbmControlType.WHEEL, x: 50, y: 50, haptic: KbmControlHaptic.MEDIUM, sectors: [new KbmWheelSector(0, new KbmBinding({ keyIds: ["1"] })), new KbmWheelSector(1, null)] });
  const profile = new KbmProfile({ id: "p", name: "Profile", builtin: false, cameraMode: KbmCameraMode.PASSTHROUGH, layouts: new KbmLayouts({ landscape: [partialWheel], portrait: [partialWheel] }) });
  wheelEngine.updateConfig(profile, viewport, false);
  wheelEngine.onPointerDown(1, 500, 250, io.now);
  wheelEngine.onPointerMove(1, 500, 190, io.now);
  equal(0, wheelEngine.getSnapshot().wheelHighlightSector);
  equal([[KbmHapticCue.WHEEL_OPEN, KbmControlHaptic.MEDIUM]], cues);
  cues.length = 0;
  wheelEngine.onPointerMove(1, 550, 220, io.now);
  equal(1, wheelEngine.getSnapshot().wheelHighlightSector);
  equal([[KbmHapticCue.WHEEL_TICK, KbmControlHaptic.MEDIUM]], cues);
  wheelEngine.onPointerUp(1, 550, 220, io.now);
  cues.length = 0;
  wheelEngine.onPointerDown(2, 500, 240, io.now);
  wheelEngine.onPointerMove(2, 500, 234, io.now);
  advance(140);
  equal(0, wheelEngine.getSnapshot().wheelHighlightSector);
  equal([[KbmHapticCue.WHEEL_OPEN, KbmControlHaptic.MEDIUM]], cues);
  cues.length = 0;
  wheelEngine.onPointerMove(2, 550, 220, io.now);
  equal([[KbmHapticCue.WHEEL_TICK, KbmControlHaptic.MEDIUM]], cues);
  wheelEngine.onPointerUp(2, 550, 220, io.now);
  cues.length = 0;
  wheelEngine.onPointerDown(3, 500, 250, io.now);
  wheelEngine.onPointerUp(3, 500, 250, io.now);
  cues.length = 0;
  wheelEngine.onPointerDown(4, 550, 220, io.now);
  wheelEngine.onPointerUp(4, 550, 220, io.now);
  assert.ok(cues.length === 0);
  wheelEngine.onPointerDown(5, 500, 250, io.now);
  wheelEngine.onPointerUp(5, 500, 250, io.now);
  cues.length = 0;
  wheelEngine.onPointerDown(6, 500, 190, io.now);
  wheelEngine.onPointerUp(6, 500, 190, io.now);
  equal([[KbmHapticCue.KEY_CLICK, KbmControlHaptic.MEDIUM]], cues);
});

test('input/VirtualKbmEngineTest.engineEmitsExactHapticCuesWithoutHoldOrDragSpam', () => {
  const { io, advance } = fixture();
  const cues = [] as [
    KbmHapticCue,
    KbmControlHaptic
  ][];
  const hapticEngine = new DefaultKbmGestureEngine(io, io, () => 1.0, (cue, level) => { cues.push([cue, level]); }, undefined);
  const holdKey = key("kHold", 10, "W").copy({ haptic: KbmControlHaptic.LIGHT });
  const emptyKey = new KbmControl({ id: "kEmpty", type: KbmControlType.KEY, x: 15, y: 50 });
  const turboKey = key("kTurbo", 20, "E").copy({ triggerMode: KbmTriggerMode.TURBO, turboRateHz: 8, haptic: KbmControlHaptic.LIGHT });
  const fireCtrl = fire.copy({ x: 30, haptic: KbmControlHaptic.STRONG });
  const orbCtrl = orb.copy({ x: 40, haptic: KbmControlHaptic.OFF });
  const wheelCtrl = wheel.copy({ x: 60, haptic: KbmControlHaptic.MEDIUM });
  const stickCtrl = stick.copy({ x: 80, haptic: KbmControlHaptic.MEDIUM });
  const profile = new KbmProfile({ id: "p", name: "Profile", builtin: false, cameraMode: KbmCameraMode.PASSTHROUGH, layouts: new KbmLayouts({ landscape: [holdKey, emptyKey, turboKey, fireCtrl, orbCtrl, wheelCtrl, stickCtrl], portrait: [holdKey, emptyKey, turboKey, fireCtrl, orbCtrl, wheelCtrl, stickCtrl] }) });
  hapticEngine.updateConfig(profile, viewport, false);
  hapticEngine.onPointerDown(1, 100, 250, io.now);
  hapticEngine.onPointerMove(1, 105, 255, io.now);
  hapticEngine.onPointerUp(1, 105, 255, io.now);
  equal([[KbmHapticCue.KEY_CLICK, KbmControlHaptic.LIGHT]], cues);
  cues.length = 0;
  hapticEngine.onPointerDown(2, 150, 250, io.now);
  hapticEngine.onPointerUp(2, 150, 250, io.now);
  assert.ok(cues.length === 0);
  hapticEngine.onPointerDown(3, 300, 250, io.now);
  hapticEngine.onPointerMove(3, 320, 240, io.now);
  hapticEngine.onPointerMove(3, 350, 230, io.now);
  hapticEngine.onPointerUp(3, 350, 230, io.now);
  equal([[KbmHapticCue.TRIGGER_HEAVY, KbmControlHaptic.STRONG]], cues);
  cues.length = 0;
  hapticEngine.onPointerDown(4, 400, 250, io.now);
  hapticEngine.onPointerMove(4, 430, 250, io.now);
  hapticEngine.onPointerUp(4, 430, 250, io.now);
  equal([[KbmHapticCue.LOOK_TOUCH, KbmControlHaptic.OFF]], cues);
  cues.length = 0;
  hapticEngine.onPointerDown(5, 600, 250, io.now);
  advance(140);
  equal([[KbmHapticCue.WHEEL_OPEN, KbmControlHaptic.MEDIUM]], cues);
  cues.length = 0;
  hapticEngine.onPointerMove(5, 600, 200, io.now);
  hapticEngine.onPointerMove(5, 602, 195, io.now);
  hapticEngine.onPointerMove(5, 650, 220, io.now);
  hapticEngine.onPointerMove(5, 600, 250, io.now);
  hapticEngine.onPointerUp(5, 600, 250, io.now);
  equal([[KbmHapticCue.WHEEL_TICK, KbmControlHaptic.MEDIUM], [KbmHapticCue.WHEEL_TICK, KbmControlHaptic.MEDIUM]], cues);
  cues.length = 0;
  hapticEngine.onPointerDown(6, 600, 250, io.now);
  hapticEngine.onPointerUp(6, 600, 250, io.now);
  equal([[KbmHapticCue.WHEEL_OPEN, KbmControlHaptic.MEDIUM]], cues);
  cues.length = 0;
  hapticEngine.onPointerDown(7, 600, 200, io.now);
  hapticEngine.onPointerUp(7, 600, 200, io.now);
  equal([[KbmHapticCue.KEY_CLICK, KbmControlHaptic.MEDIUM]], cues);
  cues.length = 0;
  hapticEngine.onPointerDown(8, 800, 250, io.now);
  hapticEngine.onPointerMove(8, 800, 216, io.now);
  assert.ok(cues.length === 0);
  hapticEngine.onPointerMove(8, 800, 215, io.now);
  hapticEngine.onPointerMove(8, 800, 190, io.now);
  hapticEngine.onPointerMove(8, 800, 218, io.now);
  hapticEngine.onPointerMove(8, 800, 214, io.now);
  equal([[KbmHapticCue.STICK_EDGE, KbmControlHaptic.MEDIUM]], cues);
  cues.length = 0;
  hapticEngine.onPointerMove(8, 800, 219, io.now);
  hapticEngine.onPointerMove(8, 800, 215, io.now);
  hapticEngine.onPointerUp(8, 800, 215, io.now);
  equal([[KbmHapticCue.STICK_EDGE, KbmControlHaptic.MEDIUM]], cues);
  cues.length = 0;
  hapticEngine.onPointerDown(9, 200, 250, io.now);
  equal([[KbmHapticCue.TURBO_PULSE, KbmControlHaptic.LIGHT]], cues);
  advance(53 + 73);
  equal([[KbmHapticCue.TURBO_PULSE, KbmControlHaptic.LIGHT], [KbmHapticCue.TURBO_PULSE, KbmControlHaptic.LIGHT]], cues);
  hapticEngine.onPointerUp(9, 200, 250, io.now);
  cues.length = 0;
  advance(500);
  assert.ok(cues.length === 0);
});

test('input/VirtualKbmEngineTest.fireAimSupportsTurboModeWithLookAndSingleTurboHaptic', () => {
  const { io, advance, expect } = fixture();
  const cues = [] as [
    KbmHapticCue,
    KbmControlHaptic
  ][];
  const turboEngine = new DefaultKbmGestureEngine(io, io, () => 1.0, (cue, level) => { cues.push([cue, level]); }, undefined);
  const turboFire = fire.copy({ triggerMode: KbmTriggerMode.TURBO, turboRateHz: 8, haptic: KbmControlHaptic.STRONG });
  const profile = new KbmProfile({ id: "p", name: "Profile", builtin: false, cameraMode: KbmCameraMode.FPS_LOOK, layouts: new KbmLayouts({ landscape: [turboFire], portrait: [turboFire] }) });
  turboEngine.updateConfig(profile, viewport, false);
  assert.ok(turboEngine.onPointerDown(1, 400, 250, io.now));
  expect("b0:true");
  equal([[KbmHapticCue.TURBO_PULSE, KbmControlHaptic.STRONG]], cues);
  assert.ok(turboEngine.getSnapshot().isAimingOrFiring);
  assert.ok(turboEngine.onPointerMove(1, 412, 244, io.now));
  expect("d12,-6");
  advance(53);
  expect("b0:false");
  assert.ok(turboEngine.getSnapshot().isAimingOrFiring);
  advance(73);
  expect("b0:true");
  equal([[KbmHapticCue.TURBO_PULSE, KbmControlHaptic.STRONG], [KbmHapticCue.TURBO_PULSE, KbmControlHaptic.STRONG]], cues);
  assert.ok(turboEngine.onPointerUp(1, 412, 244, io.now));
  expect("b0:false");
  isFalse(turboEngine.getSnapshot().isAimingOrFiring);
  assert.ok(io.timers.size === 0);
  advance(500);
  expect();
});