import test from 'node:test';
import assert from 'node:assert/strict';
import { imeViewportShift } from '../../entry/src/main/ets/v2/ui/ImeViewportShift';
import type { ViewportRect } from '../../entry/src/main/ets/v2/ui/ImeViewportShift';

test('ui/ImeViewportShiftTest.fullBottomOcclusionAndMarginThenHide', () => {
  const topBar: ViewportRect = { left: 0, top: 0, right: 200, bottom: 70 };
  const shift = (
    y: number,
    bottom: number,
    bar: ViewportRect | null = topBar,
    x: number = 100,
  ): number => imeViewportShift({ x, y }, 1000, bar, bottom, 20);

  assert.equal(990 + shift(990, 500), 480);
  assert.equal(shift(350, 500), 0);
  assert.equal(shift(990, 0), 0);
  assert.equal(shift(990, 0, null), 0);
  assert.equal(10 + shift(10, 500), 90);
  const movedBar: ViewportRect = { left: 40, top: 65, right: 180, bottom: 110 };
  assert.equal(100 + shift(100, 0, movedBar), 130);
  assert.equal(shift(100, 0, movedBar, 200), 0);
  assert.equal(shift(12, 0, movedBar), 0);
});
