import test from 'node:test';
import assert from 'node:assert/strict';
import {
  ThreeFingerKeyboardAction,
  imeDismissDelayMs,
  resolveThreeFingerKeyboardAction,
} from '../../entry/src/main/ets/v2/ui/ThreeFingerKeyboardLogic';

test('ui/ThreeFingerKeyboardTest.collapsedBarOpensWithDirectIme', () => {
  assert.equal(
    resolveThreeFingerKeyboardAction(true, false),
    ThreeFingerKeyboardAction.OpenBarAndDirectIme,
  );
});

test('ui/ThreeFingerKeyboardTest.openBarAlwaysClosesInOneStep', () => {
  assert.equal(
    resolveThreeFingerKeyboardAction(true, true),
    ThreeFingerKeyboardAction.CloseBar,
  );
});

test('ui/ThreeFingerKeyboardTest.preferenceOffOpensToolbarOnlyAndStillClosesWhenOpen', () => {
  assert.equal(
    resolveThreeFingerKeyboardAction(false, false),
    ThreeFingerKeyboardAction.OpenBarOnly,
  );
  assert.equal(
    resolveThreeFingerKeyboardAction(false, true),
    ThreeFingerKeyboardAction.CloseBar,
  );
});

test('ui/ThreeFingerKeyboardTest.imeDismissIsImmediateOutsideModeSwitchWindow', () => {
  assert.equal(imeDismissDelayMs(1000, 0), 0);
  assert.equal(imeDismissDelayMs(1500, 1450), 0);
  assert.equal(imeDismissDelayMs(1250, 1450), 200);
});
