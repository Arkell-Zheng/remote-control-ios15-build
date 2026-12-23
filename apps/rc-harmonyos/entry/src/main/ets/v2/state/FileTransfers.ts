import { AppLayer } from '../model/Models';

export const TRANSFER_CACHE_DIR: string = 'file_transfer';
export const MAX_TRANSFER_TEXT_BYTES: number = 65536;
export const MAX_TRANSFER_FILE_NAME_LEN: number = 120;

export interface TransferCacheFs {
  join(base: string, name: string): string;
  normalize(path: string): string;
  isDirectory(path: string): boolean;
  listNames(dir: string): string[];
  deleteRecursive(path: string): boolean;
}

export interface ReceivedText {
  readonly id: string;
  readonly peer: string;
  readonly text: string;
  readonly isLink: boolean;
  readonly token: number;
}

export interface PeerRef {
  value: string | null;
}

export class TransferCancellationError extends Error {
  constructor(message: string = 'Transfer cancelled') {
    super(message);
    this.name = 'TransferCancellationError';
  }
}

export interface PublishBatchResult<T> {
  readonly published: T[];
  readonly failed: number;
  readonly cancelled: boolean;
}

export interface RollbackPublishResult<T> {
  readonly committed: T | null;
  readonly rolledBack: boolean;
  readonly cause: Error | null;
  readonly rollbackError: Error | null;
}

export interface AcknowledgeCleanupResult {
  readonly ackError: Error | null;
  readonly cleanedUp: boolean;
}

function toError(err: Object | null | undefined): Error {
  if (err instanceof Error) {
    return err;
  }
  return new Error(String(err));
}

/**
 * Removes stale staged entries under `<cacheDir>/file_transfer` while leaving
 * any paths in `activePaths` and sibling directories under `cacheDir` untouched.
 */
export function clearTransferCache(
  cacheDir: string,
  activePaths: ReadonlySet<string>,
  fs: TransferCacheFs,
): void {
  const transferDir: string = fs.join(cacheDir, TRANSFER_CACHE_DIR);
  if (!fs.isDirectory(transferDir)) {
    return;
  }
  const normalizedActive: Set<string> = new Set<string>();
  activePaths.forEach((p: string): void => {
    normalizedActive.add(fs.normalize(p));
  });
  const names: string[] = fs.listNames(transferDir);
  for (let i = 0; i < names.length; i++) {
    const child: string = fs.normalize(fs.join(transferDir, names[i]));
    if (!normalizedActive.has(child)) {
      fs.deleteRecursive(child);
    }
  }
}

/**
 * Only posts an incoming text system notification when the app is in the background.
 */
export function shouldNotifyText(inForeground: boolean, _layer: AppLayer): boolean {
  return !inForeground;
}

/**
 * Looks up a pending incoming text notification item by live token without consuming
 * it from `queue`. Returns null when the device is locked or the token is not live.
 */
export function notificationText(
  queue: ReadonlyArray<ReceivedText>,
  token: number,
  keyguardLocked: boolean,
): ReceivedText | null {
  if (keyguardLocked || token <= 0) {
    return null;
  }
  for (let i = 0; i < queue.length; i++) {
    if (queue[i].token === token) {
      return queue[i];
    }
  }
  return null;
}

/**
 * Validates transfer text using UTF-8 byte length (<= 65536 bytes), rejecting empty/whitespace,
 * NUL bytes, and unpaired UTF-16 surrogates.
 */
export function validTransferText(text: string): boolean {
  if (text.trim().length === 0) {
    return false;
  }
  let utf8Bytes: number = 0;
  for (let i = 0; i < text.length; i++) {
    const code: number = text.charCodeAt(i);
    if (code === 0) {
      return false;
    }
    if (code >= 0xd800 && code <= 0xdbff) {
      if (i + 1 >= text.length) {
        return false;
      }
      const next: number = text.charCodeAt(i + 1);
      if (next < 0xdc00 || next > 0xdfff) {
        return false;
      }
      utf8Bytes += 4;
      i += 1;
    } else if (code >= 0xdc00 && code <= 0xdfff) {
      return false;
    } else if (code < 0x80) {
      utf8Bytes += 1;
    } else if (code < 0x800) {
      utf8Bytes += 2;
    } else {
      utf8Bytes += 3;
    }
    if (utf8Bytes > MAX_TRANSFER_TEXT_BYTES) {
      return false;
    }
  }
  return utf8Bytes > 0 && utf8Bytes <= MAX_TRANSFER_TEXT_BYTES;
}

function isValidPort(portText: string): boolean {
  if (portText.length === 0 || portText.length > 5) {
    return false;
  }
  for (let i = 0; i < portText.length; i++) {
    const c: number = portText.charCodeAt(i);
    if (c < 0x30 || c > 0x39) {
      return false;
    }
  }
  const port: number = Number(portText);
  return port >= 1 && port <= 65535;
}

function isValidIpv6Literal(inner: string): boolean {
  if (inner.length === 0) {
    return false;
  }
  let hasColon: boolean = false;
  for (let i = 0; i < inner.length; i++) {
    const ch: string = inner.charAt(i);
    if (ch === ':') {
      hasColon = true;
    } else if (
      !(ch >= '0' && ch <= '9') &&
      !(ch >= 'a' && ch <= 'f') &&
      !(ch >= 'A' && ch <= 'F') &&
      ch !== '.'
    ) {
      return false;
    }
  }
  return hasColon;
}

/**
 * Returns true only when `text` is a single complete http:// or https:// web link
 * with a valid host, optional valid port (1..65535), no userinfo (`@`), and no whitespace
 * or backslashes.
 */
export function isWebLink(text: string): boolean {
  if (text.length === 0) {
    return false;
  }
  for (let i = 0; i < text.length; i++) {
    const c: number = text.charCodeAt(i);
    if (c <= 0x20 || c === 0x7f || c === 0x5c) {
      return false;
    }
  }
  const lower: string = text.toLowerCase();
  let restStart: number = 0;
  if (lower.startsWith('https://')) {
    restStart = 8;
  } else if (lower.startsWith('http://')) {
    restStart = 7;
  } else {
    return false;
  }
  const rest: string = text.slice(restStart);
  if (rest.length === 0) {
    return false;
  }

  let authEnd: number = rest.length;
  for (let i = 0; i < rest.length; i++) {
    const ch: string = rest.charAt(i);
    if (ch === '/' || ch === '?' || ch === '#') {
      authEnd = i;
      break;
    }
  }
  const authority: string = rest.slice(0, authEnd);
  if (authority.length === 0 || authority.indexOf('@') >= 0) {
    return false;
  }

  let host: string = '';
  let port: string | null = null;
  if (authority.startsWith('[')) {
    const closeIdx: number = authority.indexOf(']');
    if (closeIdx <= 1) {
      return false;
    }
    const ipv6Inner: string = authority.slice(1, closeIdx);
    if (!isValidIpv6Literal(ipv6Inner)) {
      return false;
    }
    host = ipv6Inner;
    const tail: string = authority.slice(closeIdx + 1);
    if (tail.length > 0) {
      if (!tail.startsWith(':')) {
        return false;
      }
      port = tail.slice(1);
    }
  } else {
    const colonIdx: number = authority.indexOf(':');
    if (colonIdx >= 0) {
      if (authority.indexOf(':', colonIdx + 1) >= 0) {
        return false;
      }
      host = authority.slice(0, colonIdx);
      port = authority.slice(colonIdx + 1);
    } else {
      host = authority;
    }
    if (host.length === 0 || host.startsWith('.') || host.endsWith('.') || host.indexOf('..') >= 0) {
      return false;
    }
  }

  if (port !== null && !isValidPort(port)) {
    return false;
  }
  return host.length > 0;
}

/**
 * Resolves shared text from a share intent/want.
 * Prefers file streams when `hasStreams` is true (returning null), and otherwise
 * falls back from `extraText` to `clipText` when valid.
 */
export function sharedText(
  action: string,
  hasStreams: boolean,
  extraText: string | null,
  clipText: string | null,
): string | null {
  if (action !== 'android.intent.action.SEND' && action !== 'ohos.want.action.sendData' && action !== 'send') {
    return null;
  }
  if (hasStreams) {
    return null;
  }
  if (extraText !== null && validTransferText(extraText)) {
    return extraText;
  }
  if (clipText !== null && validTransferText(clipText)) {
    return clipText;
  }
  return null;
}

/**
 * Sanitizes an incoming or outgoing display file name while preserving its extension
 * and capping the total length to `MAX_TRANSFER_FILE_NAME_LEN`.
 */
export function transferFileName(rawName: string | null, fallbackBase: string = 'file'): string {
  if (rawName === null || rawName.trim().length === 0) {
    return fallbackBase;
  }
  // Take only the last path segment across both / and \ separators.
  const slashIdx: number = Math.max(rawName.lastIndexOf('/'), rawName.lastIndexOf('\\'));
  const baseSegment: string = slashIdx >= 0 ? rawName.slice(slashIdx + 1) : rawName;

  let cleaned: string = '';
  for (let i = 0; i < baseSegment.length; i++) {
    const c: number = baseSegment.charCodeAt(i);
    const ch: string = baseSegment.charAt(i);
    if (
      c < 0x20 ||
      c === 0x7f ||
      ch === ':' ||
      ch === '*' ||
      ch === '?' ||
      ch === '"' ||
      ch === '<' ||
      ch === '>' ||
      ch === '|'
    ) {
      cleaned += '_';
    } else {
      cleaned += ch;
    }
  }
  cleaned = cleaned.trim().replace(/^\.+/, '').replace(/\.+$/, '');
  if (cleaned.length === 0) {
    return fallbackBase;
  }
  if (cleaned.length <= MAX_TRANSFER_FILE_NAME_LEN) {
    return cleaned;
  }

  const dotIdx: number = cleaned.lastIndexOf('.');
  if (dotIdx > 0 && dotIdx < cleaned.length - 1) {
    const ext: string = cleaned.slice(dotIdx);
    if (ext.length < MAX_TRANSFER_FILE_NAME_LEN) {
      const maxStem: number = MAX_TRANSFER_FILE_NAME_LEN - ext.length;
      const stem: string = cleaned.slice(0, maxStem).replace(/\.+$/, '');
      if (stem.length > 0) {
        return stem + ext;
      }
    }
  }
  return cleaned.slice(0, MAX_TRANSFER_FILE_NAME_LEN);
}

/**
 * Resolves a MIME type from a file name extension (case-insensitive).
 */
export function fileMime(name: string): string {
  const dotIdx: number = name.lastIndexOf('.');
  if (dotIdx < 0 || dotIdx === name.length - 1) {
    return 'application/octet-stream';
  }
  const ext: string = name.slice(dotIdx + 1).toLowerCase();
  switch (ext) {
    case 'apk':
      return 'application/vnd.android.package-archive';
    case 'hap':
      return 'application/vnd.harmonyos.hap';
    case 'pdf':
      return 'application/pdf';
    case 'png':
      return 'image/png';
    case 'jpg':
    case 'jpeg':
      return 'image/jpeg';
    case 'webp':
      return 'image/webp';
    case 'gif':
      return 'image/gif';
    case 'svg':
      return 'image/svg+xml';
    case 'txt':
    case 'log':
    case 'md':
      return 'text/plain';
    case 'json':
      return 'application/json';
    case 'zip':
      return 'application/zip';
    case 'mp4':
      return 'video/mp4';
    case 'mp3':
      return 'audio/mpeg';
    default:
      return 'application/octet-stream';
  }
}

/**
 * Consumes a pending file-send peer ID once and clears the reference.
 */
export function takeFileSendPeer(ref: PeerRef): string | null {
  const peer: string | null = ref.value;
  ref.value = null;
  return peer;
}

/**
 * Publishes received files sequentially, excluding failed items from the published
 * receipt list and retaining already-published items if cancellation interrupts the batch.
 */
export async function publishReceivedFiles<T>(
  paths: ReadonlyArray<string>,
  publishOne: (path: string) => Promise<T | null>,
): Promise<PublishBatchResult<T>> {
  const published: T[] = [];
  let failed: number = 0;
  let cancelled: boolean = false;
  for (let i = 0; i < paths.length; i++) {
    try {
      const item: T | null = await publishOne(paths[i]);
      if (item !== null) {
        published.push(item);
      } else {
        failed += 1;
      }
    } catch (err) {
      if (err instanceof TransferCancellationError) {
        cancelled = true;
        break;
      }
      failed += 1;
    }
  }
  return { published, failed, cancelled };
}

/**
 * Creates a pending destination entry, writes data, and commits it.
 * If writing or committing fails (including cancellation), rolls back by deleting the
 * pending entry and reports any rollback deletion failure without masking the cause.
 */
export async function publishWithRollback<T>(
  createPending: () => Promise<T>,
  writeData: (pending: T) => Promise<void>,
  commit: (pending: T) => Promise<void>,
  deletePending: (pending: T) => Promise<void>,
): Promise<RollbackPublishResult<T>> {
  const pending: T = await createPending();
  try {
    await writeData(pending);
    await commit(pending);
    return {
      committed: pending,
      rolledBack: false,
      cause: null,
      rollbackError: null,
    };
  } catch (err) {
    const cause: Error = toError(err as Object);
    try {
      await deletePending(pending);
      return {
        committed: null,
        rolledBack: true,
        cause,
        rollbackError: null,
      };
    } catch (delErr) {
      return {
        committed: null,
        rolledBack: false,
        cause,
        rollbackError: toError(delErr as Object),
      };
    }
  }
}

/**
 * Runs receipt acknowledgement and guarantees staged file cleanup executes even
 * when acknowledgement throws.
 */
export async function acknowledgeAndCleanup(
  acknowledge: () => Promise<void>,
  cleanup: () => Promise<void>,
): Promise<AcknowledgeCleanupResult> {
  let ackError: Error | null = null;
  let cleanedUp: boolean = false;
  try {
    await acknowledge();
  } catch (err) {
    ackError = toError(err as Object);
  } finally {
    await cleanup();
    cleanedUp = true;
  }
  return { ackError, cleanedUp };
}

/**
 * Guards background notification checks so a stale/cleared store instance cannot
 * misreport foreground state when another active owner is in the foreground.
 */
export function isUiForeground(
  activeOwnerId: number,
  callerOwnerId: number,
  ownerForeground: boolean,
): boolean {
  return activeOwnerId === callerOwnerId && ownerForeground;
}
