import { common } from '@kit.AbilityKit';
import { util } from '@kit.ArkTS';
import { BusinessError } from '@kit.BasicServicesKit';
import { fileIo } from '@kit.CoreFileKit';
import { cryptoFramework } from '@kit.CryptoArchitectureKit';
import { hilog } from '@kit.PerformanceAnalysisKit';
import { huks } from '@kit.UniversalKeystoreKit';
import { getActiveAbilityContext } from '../../entryability/EntryAbility';
import type { UnlockVaultMeta } from '../model/Models';

const LOG_DOMAIN: number = 0x0000;
const LOG_TAG: string = 'UnlockVault';
const KEY_ALIAS: string = 'rc_unlock_vault_v1';
const FILE_NAME: string = 'unlock-vault.json';
const MAX_SECRET_BYTES: number = 256;
const GCM_NONCE_BYTES: number = 12;
const GCM_TAG_BYTES: number = 16;

interface StoredVaultEntry {
  isPin: boolean;
  auto: boolean;
  iv: string;
  ct: string;
}

interface EncryptedBlob {
  readonly iv: Uint8Array;
  readonly ct: Uint8Array;
}

export interface UnlockVaultEntry {
  readonly secret: string;
  readonly meta: UnlockVaultMeta;
}

const base64Helper: util.Base64Helper = new util.Base64Helper();
const textEncoder: util.TextEncoder = new util.TextEncoder();
const textDecoder: util.TextDecoder = util.TextDecoder.create('utf-8', { ignoreBOM: true });

function vaultFilePath(context?: common.UIAbilityContext): string | null {
  const ctx: common.UIAbilityContext | undefined = context ?? getActiveAbilityContext();
  if (!ctx) {
    return null;
  }
  return `${ctx.filesDir}/${FILE_NAME}`;
}

function readRoot(context?: common.UIAbilityContext): Record<string, StoredVaultEntry> {
  const path: string | null = vaultFilePath(context);
  if (path === null) {
    return {};
  }
  try {
    if (!fileIo.accessSync(path)) {
      return {};
    }
    const raw: string = fileIo.readTextSync(path);
    if (raw.length === 0) {
      return {};
    }
    const parsed: Object = JSON.parse(raw) as Object;
    if (parsed === null || typeof parsed !== 'object' || Array.isArray(parsed)) {
      return {};
    }
    const obj: Record<string, Object> = parsed as Record<string, Object>;
    const out: Record<string, StoredVaultEntry> = {};
    const keys: string[] = Object.keys(obj);
    for (let i = 0; i < keys.length; i++) {
      const id: string = keys[i];
      const item: Object = obj[id];
      if (item !== null && typeof item === 'object' && !Array.isArray(item)) {
        const rec: Record<string, Object> = item as Record<string, Object>;
        const iv: string = typeof rec['iv'] === 'string' ? rec['iv'] as string : '';
        const ct: string = typeof rec['ct'] === 'string' ? rec['ct'] as string : '';
        if (iv.length > 0 && ct.length > 0) {
          out[id] = {
            isPin: typeof rec['isPin'] === 'boolean' ? rec['isPin'] as boolean : true,
            auto: typeof rec['auto'] === 'boolean' ? rec['auto'] as boolean : true,
            iv,
            ct,
          };
        }
      }
    }
    return out;
  } catch {
    return {};
  }
}

function writeRoot(root: Record<string, StoredVaultEntry>, context?: common.UIAbilityContext): boolean {
  const path: string | null = vaultFilePath(context);
  if (path === null) {
    return false;
  }
  const tmpPath: string = `${path}.tmp`;
  try {
    const file: fileIo.File = fileIo.openSync(
      tmpPath,
      fileIo.OpenMode.CREATE | fileIo.OpenMode.WRITE_ONLY | fileIo.OpenMode.TRUNC,
    );
    try {
      fileIo.writeSync(file.fd, JSON.stringify(root));
    } finally {
      fileIo.closeSync(file);
    }
    fileIo.renameSync(tmpPath, path);
    return true;
  } catch {
    try {
      if (fileIo.accessSync(tmpPath)) {
        fileIo.unlinkSync(tmpPath);
      }
    } catch {
      // Ignore cleanup error.
    }
    return false;
  }
}

async function ensureHuksKey(): Promise<void> {
  const checkOptions: huks.HuksOptions = { properties: [] };
  let exists: boolean = false;
  try {
    exists = await huks.isKeyItemExist(KEY_ALIAS, checkOptions);
  } catch {
    exists = false;
  }
  if (exists) {
    return;
  }
  const genProps: Array<huks.HuksParam> = [
    { tag: huks.HuksTag.HUKS_TAG_ALGORITHM, value: huks.HuksKeyAlg.HUKS_ALG_AES },
    { tag: huks.HuksTag.HUKS_TAG_KEY_SIZE, value: huks.HuksKeySize.HUKS_AES_KEY_SIZE_256 },
    {
      tag: huks.HuksTag.HUKS_TAG_PURPOSE,
      value: huks.HuksKeyPurpose.HUKS_KEY_PURPOSE_ENCRYPT | huks.HuksKeyPurpose.HUKS_KEY_PURPOSE_DECRYPT,
    },
    { tag: huks.HuksTag.HUKS_TAG_BLOCK_MODE, value: huks.HuksCipherMode.HUKS_MODE_GCM },
    { tag: huks.HuksTag.HUKS_TAG_PADDING, value: huks.HuksKeyPadding.HUKS_PADDING_NONE },
  ];
  await huks.generateKeyItem(KEY_ALIAS, { properties: genProps });
}

async function encryptAesGcm(plain: Uint8Array): Promise<EncryptedBlob> {
  await ensureHuksKey();
  const rand: cryptoFramework.Random = cryptoFramework.createRandom();
  const nonceBlob: cryptoFramework.DataBlob = rand.generateRandomSync(GCM_NONCE_BYTES);
  const iv: Uint8Array = nonceBlob.data;
  const props: Array<huks.HuksParam> = [
    { tag: huks.HuksTag.HUKS_TAG_ALGORITHM, value: huks.HuksKeyAlg.HUKS_ALG_AES },
    { tag: huks.HuksTag.HUKS_TAG_KEY_SIZE, value: huks.HuksKeySize.HUKS_AES_KEY_SIZE_256 },
    { tag: huks.HuksTag.HUKS_TAG_PURPOSE, value: huks.HuksKeyPurpose.HUKS_KEY_PURPOSE_ENCRYPT },
    { tag: huks.HuksTag.HUKS_TAG_BLOCK_MODE, value: huks.HuksCipherMode.HUKS_MODE_GCM },
    { tag: huks.HuksTag.HUKS_TAG_PADDING, value: huks.HuksKeyPadding.HUKS_PADDING_NONE },
    { tag: huks.HuksTag.HUKS_TAG_NONCE, value: iv },
  ];
  const initRes: huks.HuksSessionHandle = await huks.initSession(KEY_ALIAS, { properties: props });
  try {
    const finishRes: huks.HuksReturnResult = await huks.finishSession(initRes.handle, {
      properties: props,
      inData: plain,
    });
    const ct: Uint8Array = finishRes.outData !== undefined ? finishRes.outData : new Uint8Array(0);
    return { iv, ct };
  } catch (err) {
    try {
      await huks.abortSession(initRes.handle, { properties: props });
    } catch {
      // Ignore abort error.
    }
    throw err as Error;
  }
}

async function decryptAesGcm(iv: Uint8Array, ct: Uint8Array): Promise<Uint8Array | null> {
  if (ct.length <= GCM_TAG_BYTES) {
    return null;
  }
  await ensureHuksKey();
  const cipherData: Uint8Array = ct.slice(0, ct.length - GCM_TAG_BYTES);
  const aeTag: Uint8Array = ct.slice(ct.length - GCM_TAG_BYTES);
  const props: Array<huks.HuksParam> = [
    { tag: huks.HuksTag.HUKS_TAG_ALGORITHM, value: huks.HuksKeyAlg.HUKS_ALG_AES },
    { tag: huks.HuksTag.HUKS_TAG_KEY_SIZE, value: huks.HuksKeySize.HUKS_AES_KEY_SIZE_256 },
    { tag: huks.HuksTag.HUKS_TAG_PURPOSE, value: huks.HuksKeyPurpose.HUKS_KEY_PURPOSE_DECRYPT },
    { tag: huks.HuksTag.HUKS_TAG_BLOCK_MODE, value: huks.HuksCipherMode.HUKS_MODE_GCM },
    { tag: huks.HuksTag.HUKS_TAG_PADDING, value: huks.HuksKeyPadding.HUKS_PADDING_NONE },
    { tag: huks.HuksTag.HUKS_TAG_NONCE, value: iv },
    { tag: huks.HuksTag.HUKS_TAG_AE_TAG, value: aeTag },
  ];
  const initRes: huks.HuksSessionHandle = await huks.initSession(KEY_ALIAS, { properties: props });
  try {
    const finishRes: huks.HuksReturnResult = await huks.finishSession(initRes.handle, {
      properties: props,
      inData: cipherData,
    });
    return finishRes.outData !== undefined ? finishRes.outData : null;
  } catch (err) {
    try {
      await huks.abortSession(initRes.handle, { properties: props });
    } catch {
      // Ignore abort error.
    }
    throw err as Error;
  }
}

/**
 * Hardware-backed HUKS AES-256-GCM local credential vault.
 * Plaintext PINs/passwords are never persisted to disk, backed up, or synced.
 */
export class UnlockVault {
  static listMeta(context?: common.UIAbilityContext): Map<string, UnlockVaultMeta> {
    const root: Record<string, StoredVaultEntry> = readRoot(context);
    const out: Map<string, UnlockVaultMeta> = new Map<string, UnlockVaultMeta>();
    const keys: string[] = Object.keys(root);
    for (let i = 0; i < keys.length; i++) {
      const id: string = keys[i];
      const entry: StoredVaultEntry = root[id];
      out.set(id, { isPin: entry.isPin, auto: entry.auto });
    }
    return out;
  }

  static async save(
    hostId: string,
    secret: string,
    isPin: boolean,
    auto: boolean,
    context?: common.UIAbilityContext,
  ): Promise<boolean> {
    if (hostId.trim().length === 0 || secret.length === 0) {
      return false;
    }
    const plain: Uint8Array = textEncoder.encodeInto(secret);
    if (plain.length > MAX_SECRET_BYTES) {
      plain.fill(0);
      return false;
    }
    try {
      const encrypted: EncryptedBlob = await encryptAesGcm(plain);
      if (encrypted.ct.length === 0) {
        return false;
      }
      const root: Record<string, StoredVaultEntry> = readRoot(context);
      root[hostId] = {
        isPin,
        auto,
        iv: base64Helper.encodeToStringSync(encrypted.iv),
        ct: base64Helper.encodeToStringSync(encrypted.ct),
      };
      return writeRoot(root, context);
    } catch (err) {
      const be: BusinessError = err as BusinessError;
      hilog.warn(
        LOG_DOMAIN,
        LOG_TAG,
        'Failed to encrypt and save unlock credential (code=%{public}d): %{public}s',
        be?.code ?? -1,
        be?.message ?? String(err),
      );
      return false;
    } finally {
      plain.fill(0);
    }
  }

  static setAuto(hostId: string, auto: boolean, context?: common.UIAbilityContext): boolean {
    const root: Record<string, StoredVaultEntry> = readRoot(context);
    const entry: StoredVaultEntry | undefined = root[hostId];
    if (entry === undefined) {
      return false;
    }
    root[hostId] = {
      isPin: entry.isPin,
      auto,
      iv: entry.iv,
      ct: entry.ct,
    };
    return writeRoot(root, context);
  }

  static async decrypt(hostId: string, context?: common.UIAbilityContext): Promise<UnlockVaultEntry | null> {
    const root: Record<string, StoredVaultEntry> = readRoot(context);
    const entry: StoredVaultEntry | undefined = root[hostId];
    if (entry === undefined || entry.iv.length === 0 || entry.ct.length === 0) {
      return null;
    }
    try {
      const iv: Uint8Array = base64Helper.decodeSync(entry.iv);
      const ct: Uint8Array = base64Helper.decodeSync(entry.ct);
      const plain: Uint8Array | null = await decryptAesGcm(iv, ct);
      if (plain === null) {
        return null;
      }
      const secret: string = textDecoder.decodeToString(plain);
      plain.fill(0);
      return {
        secret,
        meta: { isPin: entry.isPin, auto: entry.auto },
      };
    } catch (err) {
      const be: BusinessError = err as BusinessError;
      hilog.warn(
        LOG_DOMAIN,
        LOG_TAG,
        'Failed to decrypt unlock credential (code=%{public}d): %{public}s',
        be?.code ?? -1,
        be?.message ?? String(err),
      );
      return null;
    }
  }

  static remove(hostId: string, context?: common.UIAbilityContext): boolean {
    const root: Record<string, StoredVaultEntry> = readRoot(context);
    if (root[hostId] === undefined) {
      return true;
    }
    const next: Record<string, StoredVaultEntry> = {};
    const keys: string[] = Object.keys(root);
    for (let i = 0; i < keys.length; i++) {
      const k: string = keys[i];
      if (k !== hostId) {
        next[k] = root[k];
      }
    }
    return writeRoot(next, context);
  }
}
