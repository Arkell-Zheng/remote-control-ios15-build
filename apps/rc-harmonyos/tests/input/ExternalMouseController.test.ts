import test from 'node:test';
import assert from 'node:assert/strict';
import { HostCursor } from '../../entry/src/main/ets/v2/model/Models';
import {
  AutoGameMouseAction,
  AutoGameMousePolicy,
  CaptureNotice,
  captureNotice,
  ExternalMouseButtons,
  ExternalMouseState,
  GameMouseCursor,
  gameMouseCursor,
  MouseDeltas,
} from '../../entry/src/main/ets/v2/input/MouseMath';

test('input/ExternalMouseControllerTest.relativeBatchesKeepSubpixelMotionSplitAtWireLimitAndResetOnRelease', () => {
  const sent: Array<[number, number]> = [];
  const delta = new MouseDeltas((x: number, y: number): void => {
    sent.push([x, y]);
  });
  delta.add(0.5, -0.75);
  delta.add(0.75, -0.75);
  delta.reset();
  delta.add(0.75, -0.5);
  delta.add(40_000, -40_000);
  assert.deepEqual(sent, [
    [1, -1],
    [32767, -32768],
    [7233, -7232],
  ]);
  sent.length = 0;
  delta.add(Number.MAX_VALUE, -Number.MAX_VALUE);
  assert.deepEqual(sent, [
    [32767, -32768],
    [32767, -32768],
    [32767, -32768],
    [32767, -32768],
  ]);
});

test('input/ExternalMouseControllerTest.buttonFlagsPreserveAllMasksAndReuseTheEmptySet', () => {
  for (let mask = 0; mask <= 31; mask++) {
    const bit = (index: number): boolean => (mask & (1 << index)) !== 0;
    const buttons = ExternalMouseButtons.fromFlags(bit(0), bit(1), bit(2), bit(3), bit(4));
    const expected: number[] = [];
    for (let i = 0; i <= 4; i++) {
      if (bit(i)) {
        expected.push(i);
      }
    }
    assert.deepEqual(Array.from(buttons), expected);
    if (mask === 0) {
      assert.strictEqual(buttons, ExternalMouseButtons.EMPTY_SET);
    }
  }
});

test('input/ExternalMouseControllerTest.rightClickPressDragReleaseSendsWindowsRightButton', () => {
  const state = new ExternalMouseState();
  const events: Array<[number, boolean]> = [];
  const send = (b: number, d: boolean): void => {
    events.push([b, d]);
  };

  const right = ExternalMouseButtons.fromFlags(false, true, false, false, false);
  state.onPress(right, 1000, send);
  state.onMove(true, right, 1016, send);
  state.onRelease(false, ExternalMouseButtons.EMPTY_SET, 1050, send);

  assert.deepEqual(events, [
    [ExternalMouseButtons.HOST_RIGHT, true],
    [ExternalMouseButtons.HOST_RIGHT, false],
  ]);
  assert.equal(state.currentHeldButtons().size, 0);
});

test('input/ExternalMouseControllerTest.chordedLeftAndRightButtonsSyncCleanly', () => {
  const state = new ExternalMouseState();
  const events: Array<[number, boolean]> = [];
  const send = (b: number, d: boolean): void => {
    events.push([b, d]);
  };

  state.onPress(new Set<number>([ExternalMouseButtons.HOST_LEFT]), 100, send);
  state.onMove(
    true,
    new Set<number>([ExternalMouseButtons.HOST_LEFT, ExternalMouseButtons.HOST_RIGHT]),
    120,
    send,
  );
  state.onMove(true, new Set<number>([ExternalMouseButtons.HOST_RIGHT]), 140, send);
  state.onRelease(false, ExternalMouseButtons.EMPTY_SET, 160, send);

  assert.deepEqual(events, [
    [ExternalMouseButtons.HOST_LEFT, true],
    [ExternalMouseButtons.HOST_RIGHT, true],
    [ExternalMouseButtons.HOST_LEFT, false],
    [ExternalMouseButtons.HOST_RIGHT, false],
  ]);
});

test('input/ExternalMouseControllerTest.middleAndSideButtonsMapToCorrectHostCodes', () => {
  const state = new ExternalMouseState();
  const events: Array<[number, boolean]> = [];
  const send = (b: number, d: boolean): void => {
    events.push([b, d]);
  };

  const middle = ExternalMouseButtons.fromFlags(false, false, true, false, false);
  const x1 = ExternalMouseButtons.fromFlags(false, false, false, true, false);
  const x2 = ExternalMouseButtons.fromFlags(false, false, false, false, true);

  state.onPress(middle, 100, send);
  state.onRelease(false, ExternalMouseButtons.EMPTY_SET, 120, send);
  state.onPress(x1, 200, send);
  state.onRelease(false, ExternalMouseButtons.EMPTY_SET, 220, send);
  state.onPress(x2, 300, send);
  state.onRelease(false, ExternalMouseButtons.EMPTY_SET, 320, send);

  assert.deepEqual(events, [
    [ExternalMouseButtons.HOST_MIDDLE, true],
    [ExternalMouseButtons.HOST_MIDDLE, false],
    [ExternalMouseButtons.HOST_X1, true],
    [ExternalMouseButtons.HOST_X1, false],
    [ExternalMouseButtons.HOST_X2, true],
    [ExternalMouseButtons.HOST_X2, false],
  ]);
});

test('input/ExternalMouseControllerTest.emptyButtonMaskOnPressFallsBackToLeftClick', () => {
  const state = new ExternalMouseState();
  const events: Array<[number, boolean]> = [];
  const send = (b: number, d: boolean): void => {
    events.push([b, d]);
  };

  state.onPress(ExternalMouseButtons.EMPTY_SET, 100, send);
  state.onRelease(false, ExternalMouseButtons.EMPTY_SET, 120, send);

  assert.deepEqual(events, [
    [ExternalMouseButtons.HOST_LEFT, true],
    [ExternalMouseButtons.HOST_LEFT, false],
  ]);
});

test('input/ExternalMouseControllerTest.systemSynthesizedBackKeyAfterRightClickMotionIsSwallowedWithoutDoubleClick', () => {
  const state = new ExternalMouseState();
  const events: Array<[number, boolean]> = [];
  const send = (b: number, d: boolean): void => {
    events.push([b, d]);
  };

  state.onPress(new Set<number>([ExternalMouseButtons.HOST_RIGHT]), 1000, send);
  state.onRelease(false, ExternalMouseButtons.EMPTY_SET, 1030, send);

  assert.equal(state.handleMouseBackKey(true, false, 1040, send), true);
  assert.equal(state.handleMouseBackKey(false, false, 1045, send), true);

  assert.deepEqual(events, [
    [ExternalMouseButtons.HOST_RIGHT, true],
    [ExternalMouseButtons.HOST_RIGHT, false],
  ]);
});

test('input/ExternalMouseControllerTest.romBackKeyOnlyMouseRightClickTranslatesToWindowsRightClick', () => {
  const state = new ExternalMouseState();
  const events: Array<[number, boolean]> = [];
  const send = (b: number, d: boolean): void => {
    events.push([b, d]);
  };

  assert.equal(state.handleMouseBackKey(true, false, 5000, send), true);
  assert.equal(state.handleMouseBackKey(true, true, 5100, send), true);
  assert.equal(state.handleMouseBackKey(false, false, 5150, send), true);

  assert.deepEqual(events, [
    [ExternalMouseButtons.HOST_RIGHT, true],
    [ExternalMouseButtons.HOST_RIGHT, false],
  ]);
});

test('input/ExternalMouseControllerTest.releaseAllReleasesHeldAndSyntheticButtons', () => {
  const state = new ExternalMouseState();
  const events: Array<[number, boolean]> = [];
  const send = (b: number, d: boolean): void => {
    events.push([b, d]);
  };

  state.onPress(new Set<number>([ExternalMouseButtons.HOST_RIGHT]), 100, send);
  state.releaseAll(send);

  assert.deepEqual(events, [
    [ExternalMouseButtons.HOST_RIGHT, true],
    [ExternalMouseButtons.HOST_RIGHT, false],
  ]);
  assert.equal(state.currentHeldButtons().size, 0);
});

test('input/ExternalMouseControllerTest.cursorPositionPrecedingRecoveredShapeRemainsAvailableWithoutAnotherMove', () => {
  const presentation = (relative: boolean, shape: boolean): GameMouseCursor =>
    gameMouseCursor(false, relative, false, shape);
  assert.equal(presentation(true, false), GameMouseCursor.HIDDEN);
  const position = HostCursor.fromRaw(true, 4096, 61439);
  assert.equal(presentation(false, false), GameMouseCursor.HIDDEN);
  assert.equal(presentation(false, true), GameMouseCursor.SESSION);
  assert.equal(position.normX, 4096 / 65535);
  assert.equal(position.normY, 61439 / 65535);
});

test('input/ExternalMouseControllerTest.touchTrackpadIgnoresRelativeAndRestoresHiddenOnlyAfterMotion', () => {
  const cursor = (shape: boolean, moved: boolean, armed: boolean = false, touch: boolean = true): GameMouseCursor =>
    gameMouseCursor(armed, true, true, shape, touch, moved);

  assert.equal(cursor(true, false), GameMouseCursor.SESSION);
  assert.equal(cursor(false, false), GameMouseCursor.HIDDEN);
  assert.equal(cursor(false, true), GameMouseCursor.SESSION);
  assert.equal(cursor(true, true, true), GameMouseCursor.HIDDEN);
  assert.equal(cursor(false, true, false, false), GameMouseCursor.NATIVE);
  assert.equal(gameMouseCursor(false, false, false, false, true, true), GameMouseCursor.SESSION);
  assert.equal(gameMouseCursor(false, false, false, false, false, true), GameMouseCursor.HIDDEN);
});

test('input/ExternalMouseControllerTest.deniedCaptureReturnsToVisibleAbsoluteInputUntilTheNextHostLock', () => {
  const policy = new AutoGameMousePolicy();
  const sync = (lock: boolean): AutoGameMouseAction => policy.sync(lock, true, true, false);
  const cursor = (armed: boolean): GameMouseCursor => gameMouseCursor(armed, true, policy.suppressed, false);

  assert.equal(sync(true), AutoGameMouseAction.START_AUTO);
  assert.equal(cursor(true), GameMouseCursor.HIDDEN);
  policy.onSystemRelease();
  policy.onManualRelease(true);
  assert.equal(cursor(false), GameMouseCursor.NATIVE);
  for (let i = 0; i < 3; i++) {
    assert.equal(sync(true), AutoGameMouseAction.NONE);
  }
  assert.equal(sync(false), AutoGameMouseAction.NONE);
  assert.equal(sync(true), AutoGameMouseAction.START_AUTO);
  assert.equal(cursor(true), GameMouseCursor.HIDDEN);
});

test('input/ExternalMouseControllerTest.lateCaptureNotificationsDoNotReviveOrCancelAnotherRequest', () => {
  assert.equal(captureNotice(true, false, false), CaptureNotice.REJECT);
  assert.equal(captureNotice(false, true, false), CaptureNotice.IGNORE);
  assert.equal(captureNotice(true, true, false), CaptureNotice.GRANT);
  assert.equal(captureNotice(false, true, true), CaptureNotice.LOSS);
});

test('input/ExternalMouseControllerTest.autoGameMousePolicyOnlyTriggersForExternalMouseAndRespectsSuppression', () => {
  const policy = new AutoGameMousePolicy();

  // Pure touch (no external mouse) must never auto-capture.
  assert.equal(policy.sync(true, false, true, false), AutoGameMouseAction.NONE);

  // External mouse active + remote locked -> auto start.
  assert.equal(policy.sync(true, true, true, false), AutoGameMouseAction.START_AUTO);
  assert.equal(policy.manual, false);

  // Manual release while remote is still locked suppresses re-grabbing.
  policy.onManualRelease(true);
  assert.equal(policy.sync(true, true, true, false), AutoGameMouseAction.NONE);

  // Remote unlock clears suppression, so the next remote lock auto-starts again.
  assert.equal(policy.sync(false, true, true, false), AutoGameMouseAction.NONE);
  assert.equal(policy.sync(true, true, true, false), AutoGameMouseAction.START_AUTO);

  // Remote unlock stops an auto-started capture.
  assert.equal(policy.sync(false, true, true, true), AutoGameMouseAction.STOP_AUTO);
});

test('input/ExternalMouseControllerTest.transientReleaseClearsManualCaptureButAllowsAutoCaptureWhenAvailableAgain', () => {
  const policy = new AutoGameMousePolicy();
  policy.onManualStart();
  policy.onSystemRelease();
  assert.equal(policy.manual, false);
  assert.equal(policy.suppressed, false);
  assert.equal(policy.sync(true, true, false, false), AutoGameMouseAction.NONE);
  assert.equal(policy.sync(true, true, true, false), AutoGameMouseAction.START_AUTO);
});

test('input/ExternalMouseControllerTest.userReleaseStaysSuppressedAcrossTransientCleanupUntilRemoteUnlock', () => {
  const policy = new AutoGameMousePolicy();
  policy.onManualStart();
  policy.onManualRelease(true);
  policy.onSystemRelease();
  assert.equal(policy.suppressed, true);
  assert.equal(policy.sync(true, true, true, false), AutoGameMouseAction.NONE);
  policy.sync(false, true, true, false);
  assert.equal(policy.sync(true, true, true, false), AutoGameMouseAction.START_AUTO);
});

test('input/ExternalMouseControllerTest.armedGameMouseAlwaysHidesCursor', () => {
  assert.equal(gameMouseCursor(true, true, false, false), GameMouseCursor.HIDDEN);
  assert.equal(gameMouseCursor(true, false, false, true), GameMouseCursor.HIDDEN);
  assert.equal(gameMouseCursor(true, true, true, true), GameMouseCursor.HIDDEN);
});

test('input/ExternalMouseControllerTest.autoGameMousePolicyKeepsPureManualFallbackAndReleasesWhenStartedDuringHostLock', () => {
  const policy = new AutoGameMousePolicy();
  // Pure manual capture when host is not locked stays manual and armed.
  policy.onManualStart(false);
  assert.equal(policy.manual, true);
  assert.equal(policy.sync(false, true, true, true), AutoGameMouseAction.NONE);
  // Manual capture started while host is already locked behaves like auto-managed and unlocks when host unlocks.
  policy.onManualStart(true);
  assert.equal(policy.manual, false);
  assert.equal(policy.suppressed, false);
  assert.equal(policy.sync(false, true, true, true), AutoGameMouseAction.STOP_AUTO);
});
