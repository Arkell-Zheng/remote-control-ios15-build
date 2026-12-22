import test from 'node:test';
import assert from 'node:assert/strict';
import { VirtualKbmGyroMath as MathModel } from '../../entry/src/main/ets/v2/input/VirtualKbmGyroMath';
import type { GyroDeltaResult } from '../../entry/src/main/ets/v2/input/VirtualKbmGyroMath';
const f = MathModel.mapAngularVelocityToMouseDelta.bind(MathModel);
function close(a: number, b: number) { assert.ok(Math.abs(a - b) < 1e-6, a + ' != ' + b); }
function eq(r: GyroDeltaResult, v: number[]) { assert.equal(r.dx, v[0]); assert.equal(r.dy, v[1]); close(r.newRemX, v[2]); close(r.newRemY, v[3]); }

test('input/VirtualKbmGyroMathTest.deadzoneSuppressesSmallNoiseAndPreservesRemainders', () => {
  eq(f(.01, -.01, 5, .016, 0, 1, .015, .4, -.3), [0, 0, .4, -.3]);
});

test('input/VirtualKbmGyroMathTest.radialDeadzoneKeepsDiagonalsAndTheThreshold', () => {
  eq(f(.012, -.012, 0, .05, 0, 1), [0, 0, .252, -.252]);
  close(f(0, -.015, 0, .05, 0, 1).newRemX, .315);
});

test('input/VirtualKbmGyroMathTest.subPixelAccumulationCarriesAcrossFrames', () => {
  let x = 0, y = 0, sx = 0, sy = 0;
  for (let i = 0; i < 10; i++) {
    const r = f(.05, -.05, 0, .01, 0, 1, undefined, x, y);
    sx += r.dx;
    sy += r.dy;
    x = r.newRemX;
    y = r.newRemY;
  }
  assert.equal(sx, 2);
  assert.equal(sy, -2);
  close(x, .1);
  close(y, -.1);
});

test('input/VirtualKbmGyroMathTest.sensitivityScalesLinearlyAndClampsToRange', () => {
  const run = (s: number) => f(0, -1, 0, .01, 0, s);
  assert.equal(run(1).dx, 4);
  assert.equal(run(2).dx, 8);
  assert.deepEqual(run(99), run(3));
  assert.deepEqual(run(-5), run(.2));
});

test('input/VirtualKbmGyroMathTest.dtClampsToMaxDtSecPreventingPostPauseSpikes', () => {
  const r = f(0, -1, 0, .05, 0, 1);
  assert.deepEqual(f(0, -1, 0, 10, 0, 1), r);
  assert.equal(r.dx, 21);
});

test('input/VirtualKbmGyroMathTest.allFourSurfaceRotationsAndUnknownFallbackMapAxesCorrectly', () => {
  const a = [[0, -1, 1, 0], [-1, 0, 0, -1], [0, 1, -1, 0], [1, 0, 0, 1]];
  const b = [[52, -26, .5, -.25], [-26, -52, -.25, -.5], [-52, 26, -.5, .25], [26, 52, .25, .5]];
  for (let i = 0; i < 4; i++) {
    const [x, y, u, v] = a[i];
    const yaw = f(x, y, 0, .01, i, 1), pitch = f(u, v, 0, .01, i, 1);
    assert.ok(yaw.dx > 0 && yaw.dy === 0 && pitch.dx === 0 && pitch.dy < 0);
    eq(f(1.25, -2.5, 0, .05, i, 1), b[i]);
  }
  assert.deepEqual(f(0, -1, 0, .01, 99, 1), f(0, -1, 0, .01, 0, 1));
});

test('input/VirtualKbmGyroMathTest.nonFiniteAndNonPositiveDtReturnZeroSafely', () => {
  eq(f(NaN, -1, 0, .01, 0, 1, undefined, .25, -.25), [0, 0, .25, -.25]);
  eq(f(0, -1, 0, 0, 0, 1, undefined, .5, .5), [0, 0, .5, .5]);
  eq(f(0, -1, 0, -.01, 0, 1, undefined, NaN, Infinity), [0, 0, 0, 0]);
});

test('input/VirtualKbmGyroMathTest.nonFiniteInputsCannotPoisonAccumulation', () => {
  for (const bad of [NaN, Infinity, -Infinity]) {
    for (const index of [0, 1, 2, 3, 5]) {
      const a = [1, -1, 0, .05, 0, 1];
      a[index] = bad;
      eq(f(a[0], a[1], a[2], a[3], a[4], a[5], undefined, .25, -.5), [0, 0, .25, -.5]);
    }
    eq(f(.01, .01, 0, .05, 0, 1, bad), [0, 0, 0, 0]);
    eq(f(1, -1, 0, .05, 0, 1, undefined, bad, bad), [21, -21, 0, 0]);
  }
});
