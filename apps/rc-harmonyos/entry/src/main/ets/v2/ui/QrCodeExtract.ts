const RC_CODE_REGEX: RegExp = /^rcr?1[1-9A-HJ-NP-Za-km-z]{16,}$/;
const ROOM_CODE_REGEX: RegExp = /^rcet1:[A-Za-z0-9_-]+$/;
const ROOM_CODE_MAX_LEN: number = 512;

export function extractValidRcCode(raw: string | null | undefined): string | null {
  if (raw === null || raw === undefined) {
    return null;
  }
  const trimmed: string = raw.trim();
  if (trimmed.length === 0) {
    return null;
  }
  if (trimmed.startsWith('rcet1:')) {
    return trimmed.length <= ROOM_CODE_MAX_LEN && ROOM_CODE_REGEX.test(trimmed) ? trimmed : null;
  }
  if (RC_CODE_REGEX.test(trimmed)) {
    return trimmed;
  }
  const tokens: string[] = trimmed.split(/\s+/);
  for (let i = 0; i < tokens.length; i++) {
    const token: string = tokens[i];
    if (RC_CODE_REGEX.test(token)) {
      return token;
    }
  }
  return null;
}
