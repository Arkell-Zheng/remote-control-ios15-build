import { util } from '@kit.ArkTS';
import { cryptoFramework } from '@kit.CryptoArchitectureKit';
import { huks } from '@kit.UniversalKeystoreKit';

const ALIAS: string = 'rc_easytier_room_v1';
const IV_BYTES: number = 12;
const TAG_BYTES: number = 16;
const base64: util.Base64Helper = new util.Base64Helper();

function aesProperties(purpose: number): huks.HuksParam[] {
  return [
    { tag: huks.HuksTag.HUKS_TAG_ALGORITHM, value: huks.HuksKeyAlg.HUKS_ALG_AES },
    { tag: huks.HuksTag.HUKS_TAG_KEY_SIZE, value: huks.HuksKeySize.HUKS_AES_KEY_SIZE_256 },
    { tag: huks.HuksTag.HUKS_TAG_PURPOSE, value: purpose },
    { tag: huks.HuksTag.HUKS_TAG_BLOCK_MODE, value: huks.HuksCipherMode.HUKS_MODE_GCM },
    { tag: huks.HuksTag.HUKS_TAG_PADDING, value: huks.HuksKeyPadding.HUKS_PADDING_NONE },
  ];
}

async function crypt(props: huks.HuksParam[], input: Uint8Array): Promise<Uint8Array> {
  const session = await huks.initSession(ALIAS, { properties: props });
  let result: huks.HuksReturnResult;
  try {
    result = await huks.finishSession(session.handle, { properties: props, inData: input });
  } catch (err) {
    await huks.abortSession(session.handle, { properties: props }).catch(() => {});
    throw err as Error;
  }
  if (!result.outData) {
    throw new Error('No EasyTier cipher result');
  }
  return result.outData;
}

export async function sealRoomCode(code: string): Promise<string> {
  const encrypt = huks.HuksKeyPurpose.HUKS_KEY_PURPOSE_ENCRYPT;
  if (!await huks.hasKeyItem(ALIAS, { properties: [] })) {
    await huks.generateKeyItem(ALIAS, {
      properties: aesProperties(encrypt | huks.HuksKeyPurpose.HUKS_KEY_PURPOSE_DECRYPT),
    });
  }
  const iv = cryptoFramework.createRandom().generateRandomSync(IV_BYTES).data;
  const props = aesProperties(encrypt);
  props.push({ tag: huks.HuksTag.HUKS_TAG_NONCE, value: iv });
  const plain = new util.TextEncoder().encodeInto(code);
  try {
    const encrypted = await crypt(props, plain);
    const packed = new Uint8Array(IV_BYTES + encrypted.length);
    packed.set(iv);
    packed.set(encrypted, IV_BYTES);
    return base64.encodeToStringSync(packed);
  } finally {
    plain.fill(0);
  }
}

export async function openRoomCode(value: string): Promise<string> {
  const packed = base64.decodeSync(value);
  if (packed.length <= IV_BYTES + TAG_BYTES) {
    throw new Error('Invalid EasyTier ciphertext');
  }
  const tagStart = packed.length - TAG_BYTES;
  const props = aesProperties(huks.HuksKeyPurpose.HUKS_KEY_PURPOSE_DECRYPT);
  props.push({ tag: huks.HuksTag.HUKS_TAG_NONCE, value: packed.slice(0, IV_BYTES) });
  props.push({ tag: huks.HuksTag.HUKS_TAG_AE_TAG, value: packed.slice(tagStart) });
  const plain = await crypt(props, packed.slice(IV_BYTES, tagStart));
  try {
    return util.TextDecoder.create('utf-8').decodeToString(plain);
  } finally {
    plain.fill(0);
  }
}
