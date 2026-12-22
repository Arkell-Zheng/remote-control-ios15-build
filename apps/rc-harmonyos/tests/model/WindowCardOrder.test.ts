import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import { RunningWindowItem, keepCardOrder } from '../../entry/src/main/ets/v2/model/Models.ts';

function win(hwnd: number): RunningWindowItem {
  return new RunningWindowItem({
    hwnd,
    id: String(hwnd),
    appKey: `a${hwnd}`,
    appName: '',
    title: '',
  });
}

function order(shown: number[], pc: number[]): number[] {
  return keepCardOrder(shown, pc.map(win)).map((w: RunningWindowItem): number => w.hwnd);
}

describe('model/WindowCardOrderTest', () => {
  it('model/WindowCardOrderTest.firstListKeepsThePcOrder', () => {
    assert.deepEqual(order([], [3, 1, 2]), [3, 1, 2]);
  });

  it('model/WindowCardOrderTest.aTappedWindowStaysInPlace', () => {
    // The PC put window 2 in front after the tap.
    assert.deepEqual(order([1, 2, 3], [2, 1, 3]), [1, 2, 3]);
  });

  it('model/WindowCardOrderTest.newWindowsGoFirstAndClosedOnesDropOut', () => {
    assert.deepEqual(order([1, 2, 3], [3, 9, 1]), [9, 1, 3]);
  });
});
