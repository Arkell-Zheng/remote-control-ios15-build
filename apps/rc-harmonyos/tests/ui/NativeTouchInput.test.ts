import test from 'node:test';
import assert from 'node:assert/strict';
import { NativeTouchInput } from '../../entry/src/main/ets/v2/ui/NativeTouchInput';

function filterSlotAndPhase(packet: Int32Array): number[] {
  const out: number[] = [];
  for (let i = 0; i < packet.length; i++) {
    if (i % 4 < 2) {
      out.push(packet[i]);
    }
  }
  return out;
}

test('ui/NativeTouchInputTest.finalMotionPrecedesLiftButNotCancelOrStationaryTap', () => {
  const sent: Int32Array[] = [];
  const input = new NativeTouchInput((): void => {}, (pkt: Int32Array): void => {
    sent.push(pkt);
  });
  const frame = (phase: number, x: number): void => {
    input.frame(1, 0, phase, (): number => 7, (): boolean => true, (): [number, number] => [x, 0.5]);
  };
  frame(1, 0.1);
  frame(3, 0.9);
  assert.deepEqual(sent.map((p: Int32Array): number => p[1]), [1, 2, 3]);
  assert.equal(sent[sent.length - 1][2], sent[1][2]);
  sent.length = 0;
  frame(1, 0.2);
  frame(3, 0.2);
  frame(1, 0.2);
  frame(4, 0.7);
  assert.deepEqual(sent.map((p: Int32Array): number => p[1]), [1, 3, 1, 4]);
});

test('ui/NativeTouchInputTest.singleFingerJitterStaysOnDownPointUntilItReallyMoves', () => {
  let next: (() => void) | null = null;
  const sent: Int32Array[] = [];
  const input = new NativeTouchInput(
    (r: () => void): void => {
      next = r;
    },
    (pkt: Int32Array): void => {
      sent.push(pkt);
    },
  );
  const frame = (phase: number, x: number): void => {
    input.frame(1, phase === 2 ? -1 : 0, phase, (): number => 5, (): boolean => true, (): [number, number] => [x, 0.5]);
  };
  frame(1, 0.5);
  const anchor = sent[sent.length - 1][2];
  frame(2, 0.501);
  next?.();
  assert.equal(sent[sent.length - 1][2], anchor);
  frame(2, 0.6);
  next?.();
  assert.equal(sent[sent.length - 1][2], Math.trunc(0.6 * 65535));
  frame(2, 0.601);
  next?.();
  assert.equal(sent[sent.length - 1][2], Math.trunc(0.601 * 65535));
  frame(3, 0.601);
  assert.equal(sent[sent.length - 1][1], 3);
});

test('ui/NativeTouchInputTest.letterboxFingerDoesNotDisableHoldOrAddMoveBeforeLift', () => {
  let next: (() => void) | null = null;
  const sent: Int32Array[] = [];
  const input = new NativeTouchInput(
    (r: () => void): void => {
      next = r;
    },
    (pkt: Int32Array): void => {
      sent.push(pkt);
    },
  );
  input.frame(1, 0, 1, (): number => 8, (): boolean => true, (): null => null);
  assert.equal(sent.length, 0);
  const frame = (phase: number, x: number): void => {
    input.frame(
      2,
      phase === 2 ? -1 : 1,
      phase,
      (i: number): number => (i === 0 ? 8 : 12),
      (): boolean => true,
      (i: number): [number, number] => (i === 0 ? [0, 0.5] : [x, 0.5]),
    );
  };
  frame(1, 0.5);
  frame(2, 0.501);
  assert.notEqual(next, null);
  next!();
  frame(3, 0.502);
  assert.deepEqual(sent.map((p: Int32Array): number => p[1]), [1, 2, 3]);
  assert.ok(sent.every((p: Int32Array): boolean => p.length === 4 && p[0] === 0 && p[2] === Math.trunc(0.5 * 65535)));
});

test('ui/NativeTouchInputTest.ignoredToolAndLateLetterboxFingerKeepExistingAnchor', () => {
  let next: (() => void) | null = null;
  const sent: Int32Array[] = [];
  const input = new NativeTouchInput(
    (r: () => void): void => {
      next = r;
    },
    (pkt: Int32Array): void => {
      sent.push(pkt);
    },
  );
  input.frame(1, 0, 1, (): number => 5, (): boolean => true, (): [number, number] => [0.5, 0.5]);
  assert.equal(sent.length, 1);
  const anchor = sent[0][2];
  input.frame(
    2,
    1,
    1,
    (i: number): number => (i === 0 ? 5 : 7),
    (): boolean => true,
    (i: number): [number, number] | null => (i === 0 ? [0.501, 0.5] : null),
  );
  assert.notEqual(next, null);
  next!();
  assert.equal(sent[sent.length - 1][2], anchor);
  const ids = [5, 7, -1];
  input.frame(
    3,
    2,
    1,
    (i: number): number => ids[i],
    (): boolean => true,
    (i: number): [number, number] => (i === 0 ? [0.502, 0.5] : [0, 0.5]),
  );
  assert.notEqual(next, null);
  next!();
  assert.deepEqual(sent.map((p: Int32Array): number => p[1]), [1, 2, 2]);
  assert.ok(sent.every((p: Int32Array): boolean => p.length === 4 && p[2] === anchor));
});

test('ui/NativeTouchInputTest.enteringRealMultitouchImmediatelyReleasesAnchorForBothFingers', () => {
  let next: (() => void) | null = null;
  const sent: Int32Array[] = [];
  const input = new NativeTouchInput(
    (r: () => void): void => {
      next = r;
    },
    (pkt: Int32Array): void => {
      sent.push(pkt);
    },
  );
  input.frame(1, 0, 1, (): number => 4, (): boolean => true, (): [number, number] => [0.5, 0.5]);
  input.frame(2, 1, 1, (i: number): number => i + 4, (): boolean => true, (): [number, number] => [0.501, 0.5]);
  assert.equal(sent[sent.length - 1].length, 8);
  assert.equal(sent[sent.length - 1][2], Math.trunc(0.501 * 65535));
  input.frame(2, 1, 3, (i: number): number => i + 4, (): boolean => true, (): [number, number] => [0.501, 0.5]);
  input.frame(1, -1, 2, (): number => 4, (): boolean => true, (): [number, number] => [0.502, 0.5]);
  assert.notEqual(next, null);
  next!();
  assert.equal(sent[sent.length - 1][2], Math.trunc(0.502 * 65535));
});

test('ui/NativeTouchInputTest.slotsSurviveIndexChangesAndOnlyMovesCoalesce', () => {
  let next: (() => void) | null = null;
  const sent: Int32Array[] = [];
  const input = new NativeTouchInput(
    (r: () => void): void => {
      next = r;
    },
    (pkt: Int32Array): void => {
      sent.push(pkt);
    },
  );
  const frame = (ids: number[], changed: number, phase: number, x: number = 0.5): void => {
    input.frame(ids.length, changed, phase, (i: number): number => ids[i], (): boolean => true, (): [number, number] => [x, 0.5]);
  };
  frame([17], 0, 1);
  frame([17, 3], 1, 1);
  frame([17, 3], -1, 2, 0.2);
  frame([17, 3], -1, 2, 0.8);
  frame([17, 3], 0, 3, 0.8);
  assert.equal(sent.length, 4);
  assert.equal(sent[2][2], Math.trunc(0.8 * 65535));
  assert.deepEqual(filterSlotAndPhase(sent[sent.length - 1]), [0, 3, 1, 2]);
  frame([3, 22], 1, 1);
  assert.deepEqual(filterSlotAndPhase(sent[sent.length - 1]), [1, 2, 0, 1]);
  frame([3, 22], 1, 4);
  frame([3], 0, 3);
  assert.deepEqual([sent[sent.length - 1][0], sent[sent.length - 1][1]], [1, 3]);
  const n = sent.length;
  next?.();
  assert.equal(sent.length, n);

  frame([3], 0, 1);
  frame([3], -1, 2);
  input.cancel();
  next?.();
  assert.equal(sent[sent.length - 1].length, 0);
});

test('ui/NativeTouchInputTest.trackedNonFingerToolStillMovesAndReleasesButCannotAllocate', () => {
  let next: (() => void) | null = null;
  const sent: Int32Array[] = [];
  const input = new NativeTouchInput(
    (r: () => void): void => {
      next = r;
    },
    (pkt: Int32Array): void => {
      sent.push(pkt);
    },
  );
  input.frame(1, 0, 1, (): number => 40, (): boolean => false, (): [number, number] => [0.1, 0.5]);
  assert.equal(sent.length, 0);
  input.frame(1, 0, 1, (): number => 17, (): boolean => true, (): [number, number] => [0.1, 0.5]);
  input.frame(1, -1, 2, (): number => 17, (): boolean => false, (): [number, number] => [0.3, 0.5]);
  assert.notEqual(next, null);
  next!();
  assert.deepEqual(
    [sent[sent.length - 1][0], sent[sent.length - 1][1], sent[sent.length - 1][2]],
    [0, 2, Math.trunc(0.3 * 65535)],
  );
  input.frame(1, 0, 3, (): number => 17, (): boolean => false, (): [number, number] => [0.3, 0.5]);
  assert.deepEqual([sent[sent.length - 1][0], sent[sent.length - 1][1]], [0, 3]);
  input.frame(1, 0, 1, (): number => 11, (): boolean => true, (): [number, number] => [0.2, 0.5]);
  input.frame(1, 0, 4, (): number => 11, (): boolean => false, (): [number, number] => [0.2, 0.5]);
  assert.deepEqual([sent[sent.length - 1][0], sent[sent.length - 1][1]], [0, 4]);
});

test('ui/NativeTouchInputTest.staggeredFingersKeepAllPreviousSlotsEvenAfterToolAndIndexChanges', () => {
  let next: (() => void) | null = null;
  const sent: Int32Array[] = [];
  const input = new NativeTouchInput(
    (r: () => void): void => {
      next = r;
    },
    (pkt: Int32Array): void => {
      sent.push(pkt);
    },
  );
  const frame = (ids: number[], change: number, phase: number): void => {
    input.frame(
      ids.length,
      change,
      phase,
      (i: number): number => ids[i],
      (i: number): boolean => ids[i] !== 17,
      (i: number): [number, number] => [ids[i] / 100, 0.5],
    );
  };
  for (const ids of [[1], [1, 2], [1, 2, 3]]) {
    frame(ids, ids.length - 1, 1);
  }
  frame([1, 2, 3], -1, 2);
  assert.notEqual(next, null);
  next!();
  frame([3, 1, 2, 17], 3, 1);
  frame([3, 1, 2, 19], 3, 1);
  frame([19, 2, 1, 3, 22], 4, 1);
  assert.deepEqual(filterSlotAndPhase(sent[sent.length - 1]), [3, 2, 1, 2, 0, 2, 2, 2, 4, 1]);
  assert.ok(sent.every((p: Int32Array): boolean => p.length > 0));
});

test('ui/NativeTouchInputTest.singleFingerHoldFiresHapticAfterThresholdAndCancelsOnMoveMultiTouchOrLift', () => {
  let delayed: (() => void) | null = null;
  let delayedMs = 0;
  let haptics = 0;
  const input = new NativeTouchInput(
    (): void => {},
    (): void => {},
    (r: () => void, ms: number): void => {
      delayed = r;
      delayedMs = ms;
    },
    (r: () => void): void => {
      if (delayed === r) {
        delayed = null;
      }
    },
    (): void => {
      haptics += 1;
    },
  );

  // Stationary single-finger hold with jitter inside deadzone fires haptic once.
  input.frame(1, 0, 1, (): number => 1, (): boolean => true, (): [number, number] => [0.5, 0.5]);
  assert.equal(delayedMs, 580);
  input.frame(1, -1, 2, (): number => 1, (): boolean => true, (): [number, number] => [0.501, 0.5]);
  assert.notEqual(delayed, null);
  delayed!();
  assert.equal(haptics, 1);
  input.frame(1, 0, 3, (): number => 1, (): boolean => true, (): [number, number] => [0.501, 0.5]);
  assert.equal(delayed, null);

  // Moving outside deadzone cancels pending haptic.
  input.frame(1, 0, 1, (): number => 2, (): boolean => true, (): [number, number] => [0.5, 0.5]);
  const moveRunnable = delayed;
  assert.notEqual(moveRunnable, null);
  input.frame(1, -1, 2, (): number => 2, (): boolean => true, (): [number, number] => [0.6, 0.5]);
  assert.equal(delayed, null);
  moveRunnable!();
  assert.equal(haptics, 1);
  input.frame(1, 0, 3, (): number => 2, (): boolean => true, (): [number, number] => [0.6, 0.5]);

  // Entering 2-finger multitouch cancels pending haptic.
  input.frame(1, 0, 1, (): number => 3, (): boolean => true, (): [number, number] => [0.3, 0.5]);
  const multiRunnable = delayed;
  assert.notEqual(multiRunnable, null);
  input.frame(2, 1, 1, (i: number): number => i + 3, (): boolean => true, (): [number, number] => [0.3, 0.5]);
  assert.equal(delayed, null);
  multiRunnable!();
  assert.equal(haptics, 1);
  input.cancel();

  // Quick tap (lift before timeout) cancels pending haptic.
  input.frame(1, 0, 1, (): number => 5, (): boolean => true, (): [number, number] => [0.4, 0.5]);
  const tapRunnable = delayed;
  assert.notEqual(tapRunnable, null);
  input.frame(1, 0, 3, (): number => 5, (): boolean => true, (): [number, number] => [0.4, 0.5]);
  assert.equal(delayed, null);
  tapRunnable!();
  assert.equal(haptics, 1);
});
