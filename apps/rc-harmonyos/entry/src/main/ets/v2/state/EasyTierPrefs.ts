export function preservedPrefsFields(
  preservedFields?: ReadonlyMap<string, Object>,
  legacyEasyTierCode?: string,
): Record<string, Object> {
  const out: Record<string, Object> = {};
  if (preservedFields !== undefined) {
    preservedFields.forEach((value: Object, key: string): void => {
      if (key !== 'easyTierCode') {
        out[key] = value;
      }
    });
  }
  if (legacyEasyTierCode !== undefined) {
    out['easyTierCode'] = legacyEasyTierCode;
  }
  return out;
}

export interface EasyTierRecord {
  encrypted: string;
  legacy?: string;
  enabled: boolean;
}

export interface EasyTierStorage {
  readRoomPrefs(): EasyTierRecord;
  writeRoomPrefs(encrypted: string | undefined, enabled: boolean | undefined, removeLegacy: boolean): Promise<void>;
}

export async function restoreRoomCode(
  store: EasyTierStorage,
  seal: (code: string) => Promise<string>,
  open: (encrypted: string) => Promise<string>,
  valid: (code: string) => boolean,
): Promise<string> {
  const record = store.readRoomPrefs();
  const legacy = record.legacy?.trim();
  let encrypted = record.encrypted;
  const migrated = !encrypted && Boolean(legacy);
  if (migrated && legacy) {
    if (!valid(legacy)) {
      throw new Error('Invalid legacy EasyTier room');
    }
    await store.writeRoomPrefs(await seal(legacy), undefined, false);
    encrypted = store.readRoomPrefs().encrypted;
    if (!encrypted) {
      throw new Error('Missing saved EasyTier room');
    }
  }
  const code = encrypted ? await open(encrypted) : '';
  if ((encrypted && !valid(code)) || (migrated && code !== legacy)) {
    throw new Error('Invalid saved EasyTier room');
  }
  if (record.legacy !== undefined) {
    await store.writeRoomPrefs(undefined, undefined, true);
  }
  return code;
}
