import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import {
  ClipboardPayload,
  ClipboardSyncLogic,
  encodeUtf8,
} from '../../entry/src/main/ets/v2/state/ClipboardSyncLogic.ts';

function textPayload(value: string): ClipboardPayload {
  const decoded = ClipboardPayload.decode(ClipboardPayload.TEXT, encodeUtf8(value));
  assert.notEqual(decoded, null);
  return decoded as ClipboardPayload;
}

describe('state/ClipboardSyncLogicTest', () => {
  it('suppressesRemoteEchoAndAutomaticDuplicatesButAllowsManualResend', () => {
    const logic = new ClipboardSyncLogic();
    const remote = textPayload('你好');
    logic.receive(remote);
    assert.strictEqual(logic.pendingRemote, remote);
    logic.applied(remote);
    assert.equal(logic.pendingRemote, null);
    assert.equal(logic.outgoing(textPayload('你好'), false), false);
    assert.equal(logic.outgoing(textPayload('你好'), true), true);
    assert.equal(logic.outgoing(textPayload('different'), false), true);
    assert.equal(logic.outgoing(textPayload('different'), false), false);
  });

  it('latestDeferredPayloadWinsAndSessionResetClearsIt', () => {
    const logic = new ClipboardSyncLogic();
    const older = textPayload('A');
    const newer = textPayload('B');
    logic.receive(older);
    logic.receive(newer);
    logic.applied(older);
    assert.strictEqual(logic.pendingRemote, newer);
    logic.reset();
    assert.equal(logic.pendingRemote, null);
    assert.equal(logic.outgoing(older, false), true);
  });

  it('disabledDiscardsPendingAndAcceptsOnlyManualOutbound', () => {
    const logic = new ClipboardSyncLogic();
    const payload = textPayload('manual');
    logic.receive(payload);
    logic.enabled = false;
    assert.equal(logic.pendingRemote, null);
    logic.receive(payload);
    assert.equal(logic.pendingRemote, null);
    assert.equal(logic.outgoing(payload, false), false);
    assert.equal(logic.outgoing(payload, true), true);
  });

  it('rejectsInvalidFormatsTextAndPngDimensions', () => {
    assert.equal(ClipboardPayload.decode(3, new Uint8Array([1])), null);
    assert.equal(ClipboardPayload.decode(1, new Uint8Array([0xff])), null);
    assert.equal(ClipboardPayload.decode(1, new Uint8Array(ClipboardPayload.MAX_TEXT + 1)), null);

    const png = new Uint8Array(33);
    const header = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52];
    png.set(header, 0);
    const view = new DataView(png.buffer);
    view.setInt32(16, 1920, false);
    view.setInt32(20, 1080, false);
    assert.notEqual(ClipboardPayload.decode(2, png), null);

    view.setInt32(16, 0x7fffffff, false);
    assert.equal(ClipboardPayload.decode(2, png), null);
  });
});
