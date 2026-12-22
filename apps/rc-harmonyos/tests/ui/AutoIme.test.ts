import test from 'node:test';
import assert from 'node:assert/strict';
import { AutoIme } from '../../entry/src/main/ets/v2/ui/AutoIme';
import type { AutoImeOffset } from '../../entry/src/main/ets/v2/ui/AutoIme';

const anchor: AutoImeOffset = { x: 0.4, y: 0.99 };

function send(ime: AutoIme, seq: number): void {
  assert.equal(ime.confirm(ime.interaction, anchor, 100, (): number => seq), true);
}

test('ui/AutoImeTest.matchesOnlyLatestUnexpiredTapAndDoesNotReplay', () => {
  const ime = new AutoIme();
  send(ime, 1);
  ime.invalidate();
  send(ime, 2);
  ime.receive(1, 99, 110, false);
  assert.equal(ime.owner, null);
  ime.receive(2, 7, 1100, false);
  assert.deepEqual(ime.owner, { field: 7, anchor, openedBar: true });
  ime.receive(2, 0, 1101, true);
  assert.equal(ime.owner?.field, 7);
  send(ime, 3);
  ime.receive(3, 0, 1101, true);
  assert.equal(ime.owner?.field, 7);
  send(ime, 4);
  ime.receive(4, 0, 150, true);
  assert.equal(ime.owner, null);
});

test('ui/AutoImeTest.dismissalSuppressesThisFieldButNotAnother', () => {
  const ime = new AutoIme();
  send(ime, 1);
  ime.receive(1, 7, 110, true);
  assert.ok(ime.owner !== null);
  assert.equal(ime.owner.openedBar, false);
  ime.manual();
  ime.reset(false); // Transient menu came and went.
  send(ime, 2);
  ime.receive(2, 7, 110, true);
  assert.equal(ime.owner, null);
  send(ime, 3);
  ime.receive(3, 8, 110, true);
  assert.deepEqual(ime.owner, { field: 8, anchor, openedBar: false });
});

test('ui/AutoImeTest.staleGestureCannotSendAndManualTakeoverProtectsKeyboard', () => {
  const ime = new AutoIme();
  const previous = ime.interaction;
  ime.invalidate();
  assert.equal(
    ime.confirm(previous, anchor, 100, (): number => {
      throw new Error('obsolete tap sent');
    }),
    false,
  );
  send(ime, 1);
  ime.manual();
  ime.receive(1, 12, 150, true);
  assert.equal(ime.owner, null);
  send(ime, 2);
  ime.receive(2, 12, 150, false);
  send(ime, 3);
  ime.manual();
  ime.receive(3, 0, 150, true);
  assert.equal(ime.owner, null);
});

test('ui/AutoImeTest.takeoverResetsPendingOwnershipAndFieldSuppression', () => {
  const ime = new AutoIme();
  send(ime, 1);
  ime.receive(1, 7, 101, false);
  ime.manual();
  send(ime, 2);
  ime.reset();
  ime.receive(2, 8, 110, false);
  assert.equal(ime.owner, null);
  send(ime, 3);
  ime.receive(3, 7, 110, false);
  assert.notEqual(ime.owner, null);
  ime.reset();
  assert.equal(ime.owner, null);
});
