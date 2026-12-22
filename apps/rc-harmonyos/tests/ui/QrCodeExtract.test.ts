import test from 'node:test';
import assert from 'node:assert/strict';
import { extractValidRcCode } from '../../entry/src/main/ets/v2/ui/QrCodeExtract';

test('ui/QrCodeExtractTest.acceptsValidConnectionAndRelayCodes', () => {
  const conn = 'rc1q8zk3vd6n2w4h7p9xj5c9t4m8r6a2L';
  const relay = 'rcr1Hk9mQ2vX7nP4zB8cL3dW5sA9pR2k';
  assert.equal(extractValidRcCode(conn), conn);
  assert.equal(extractValidRcCode(`  ${conn}\n`), conn);
  assert.equal(extractValidRcCode(relay), relay);
  assert.equal(extractValidRcCode(`code: ${conn}`), conn);
});

test('ui/QrCodeExtractTest.roomCodesAreDistinctBoundedTokens', () => {
  const code = 'rcet1:eyJuIjoiYSIsInMiOiJiIiwicCI6WyJ0Y3A6Ly94OjEiXX0';
  assert.equal(extractValidRcCode(code), code);
  assert.equal(extractValidRcCode(`${code}=`), null);
  assert.equal(extractValidRcCode(`rcet1:${'a'.repeat(507)}`), null);
  assert.equal(extractValidRcCode('rcet1:broken rc1q8zk3vd6n2w4h7p9xj5c9t4m8r6a2L'), null);
});

test('ui/QrCodeExtractTest.rejectsNonRemoteControlQrPayloads', () => {
  assert.equal(extractValidRcCode(null), null);
  assert.equal(extractValidRcCode(''), null);
  assert.equal(extractValidRcCode('https://example.com/menu/42'), null);
  assert.equal(extractValidRcCode('rc1short'), null);
  assert.equal(extractValidRcCode('rc1Invalid0OIlCharactersHere12345'), null);
});
