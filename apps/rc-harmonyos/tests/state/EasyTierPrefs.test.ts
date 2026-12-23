import test from 'node:test';
import assert from 'node:assert/strict';
import { createCipheriv, createDecipheriv, randomBytes } from 'node:crypto';
import { mkdtempSync, readFileSync, writeFileSync, rmSync } from 'node:fs';
import path from 'node:path';
import { preservedPrefsFields, restoreRoomCode } from '../../entry/src/main/ets/v2/state/EasyTierPrefs.ts';
import type { EasyTierStorage } from '../../entry/src/main/ets/v2/state/EasyTierPrefs.ts';

const wire = { n: '', s: 'synthetic-test-only', p: ['tcp://127.0.0.1:11010'] };
wire.n = 't'.repeat(379 - Buffer.byteLength(JSON.stringify(wire)));
const code = 'rcet1:' + Buffer.from(JSON.stringify(wire)).toString('base64url');
const key = randomBytes(32);
async function seal(value: string): Promise<string> {
  const iv = randomBytes(12);
  const cipher = createCipheriv('aes-256-gcm', key, iv);
  return Buffer.concat([iv, cipher.update(value), cipher.final(), cipher.getAuthTag()]).toString('base64');
}
async function open(value: string): Promise<string> {
  const bytes = Buffer.from(value, 'base64');
  const cipher = createDecipheriv('aes-256-gcm', key, bytes.subarray(0, 12));
  cipher.setAuthTag(bytes.subarray(-16));
  return Buffer.concat([cipher.update(bytes.subarray(12, -16)), cipher.final()]).toString();
}

function fixture(t: { after: (fn: () => void) => void }) {
  const dir = mkdtempSync(path.join(import.meta.dirname, '.room-test-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const file = path.join(dir, 'prefs.json');
  writeFileSync(file, JSON.stringify({ easyTierCode: code, easyTierEnabled: false, future: { untouched: 7 } }));
  const read = () => JSON.parse(readFileSync(file, 'utf8'));
  const store: EasyTierStorage = {
    readRoomPrefs() {
      const r = read();
      return { encrypted: r.easyTierCodeEnc ?? '', legacy: r.easyTierCode, enabled: r.easyTierEnabled };
    },
    async writeRoomPrefs(encrypted, enabled, removeLegacy) {
      const r = read();
      const fields = new Map<string, Object>(Object.entries(r));
      if (enabled !== undefined) fields.set('easyTierEnabled', enabled);
      if (encrypted !== undefined) fields.set('easyTierCodeEnc', encrypted);
      writeFileSync(file, JSON.stringify(preservedPrefsFields(fields, removeLegacy ? undefined : r.easyTierCode)));
    },
  };
  return { store, read };
}

const valid = (value: string) => value === code;

test('512 ASCII bytes, checked persisted ciphertext, disabled room and unknown fields survive', async (t) => {
  assert.equal(Buffer.byteLength(code, 'ascii'), 512);
  const { store, read } = fixture(t);
  const readBack = async (blob: string) => {
    assert.equal(read().easyTierCodeEnc, blob);
    assert.equal(read().easyTierCode, code);
    return open(blob);
  };
  assert.equal(await restoreRoomCode(store, seal, readBack, valid), code);
  const final = read();
  assert.ok(!('easyTierCode' in final));
  assert.ok(!JSON.stringify(final).includes(code));
  assert.equal(final.easyTierEnabled, false);
  assert.deepEqual(final.future, { untouched: 7 });
  await store.writeRoomPrefs(undefined, true, false);
  await store.writeRoomPrefs(undefined, false, false);
  assert.equal(read().easyTierCodeEnc, final.easyTierCodeEnc);
  assert.equal(await restoreRoomCode(store, seal, open, valid), code);
});

test('ordinary serialization cannot revive a stale legacy field', () => {
  const stale = new Map<string, Object>([['easyTierCode', code], ['future', 42]]);
  assert.deepEqual(preservedPrefsFields(stale), { future: 42 });
  assert.deepEqual(preservedPrefsFields(stale, code), { easyTierCode: code, future: 42 });
});

for (const phase of ['seal', 'first flush', 'read-back', 'wrong room', 'cleanup flush']) {
  test('legacy is retained after failed ' + phase + ' and next launch retries', async (t) => {
    const { store, read } = fixture(t);
    const put = store.writeRoomPrefs;
    store.writeRoomPrefs = async (enc, enabled, remove) => {
      if ((enc !== undefined && phase === 'first flush') || (remove && phase === 'cleanup flush')) throw Error('storage unavailable');
      return put(enc, enabled, remove);
    };
    const encrypt = async (data: string) => { if (phase === 'seal') throw Error('locked'); return seal(data); };
    const decrypt = async (data: string) => {
      if (phase === 'read-back') throw Error('locked');
      return phase === 'wrong room' ? 'other' : open(data);
    };
    await assert.rejects(restoreRoomCode(store, encrypt, decrypt, valid));
    assert.equal(read().easyTierCode, code);
    await store.writeRoomPrefs(undefined, undefined, false);
    assert.equal(read().easyTierCode, code);
    store.writeRoomPrefs = put;
    assert.equal(await restoreRoomCode(store, seal, open, valid), code);
    assert.ok(!('easyTierCode' in read()));
  });
}
