import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { AppLayer } from '../../entry/src/main/ets/v2/model/Models';
import {
  acknowledgeAndCleanup,
  clearTransferCache,
  fileMime,
  isUiForeground,
  isWebLink,
  MAX_TRANSFER_FILE_NAME_LEN,
  notificationText,
  publishReceivedFiles,
  publishWithRollback,
  sharedText,
  shouldNotifyText,
  takeFileSendPeer,
  TRANSFER_CACHE_DIR,
  TransferCancellationError,
  transferFileName,
  validTransferText,
} from '../../entry/src/main/ets/v2/state/FileTransfers';
import type { PeerRef, ReceivedText, TransferCacheFs } from '../../entry/src/main/ets/v2/state/FileTransfers';

const nodeCacheFs: TransferCacheFs = {
  join(base: string, name: string): string {
    return path.join(base, name);
  },
  normalize(p: string): string {
    return path.resolve(p);
  },
  isDirectory(p: string): boolean {
    try {
      return fs.statSync(p).isDirectory();
    } catch {
      return false;
    }
  },
  listNames(dir: string): string[] {
    return fs.readdirSync(dir);
  },
  deleteRecursive(p: string): boolean {
    fs.rmSync(p, { recursive: true, force: true });
    return true;
  },
};

describe('FileTransfer', () => {
  it('startupCleanupLeavesActiveTransfersAndOtherCachesAlone', () => {
    const tmpRoot: string = fs.mkdtempSync(path.join(os.tmpdir(), 'rc-ft-cache-'));
    try {
      const transferDir: string = path.join(tmpRoot, TRANSFER_CACHE_DIR);
      const otherDir: string = path.join(tmpRoot, 'other_cache');
      fs.mkdirSync(transferDir, { recursive: true });
      fs.mkdirSync(otherDir, { recursive: true });

      const activeFile: string = path.join(transferDir, 'active.bin');
      const staleFile: string = path.join(transferDir, 'stale.bin');
      const staleSubDir: string = path.join(transferDir, 'stale_dir');
      const otherFile: string = path.join(otherDir, 'keep.txt');

      fs.writeFileSync(activeFile, 'active');
      fs.writeFileSync(staleFile, 'stale');
      fs.mkdirSync(staleSubDir, { recursive: true });
      fs.writeFileSync(path.join(staleSubDir, 'nested.bin'), 'nested');
      fs.writeFileSync(otherFile, 'other');

      clearTransferCache(tmpRoot, new Set<string>([activeFile]), nodeCacheFs);

      assert.strictEqual(fs.existsSync(activeFile), true);
      assert.strictEqual(fs.existsSync(staleFile), false);
      assert.strictEqual(fs.existsSync(staleSubDir), false);
      assert.strictEqual(fs.existsSync(otherFile), true);
    } finally {
      fs.rmSync(tmpRoot, { recursive: true, force: true });
    }
  });

  it('onlyBackgroundAppPostsIncomingTextNotification', () => {
    assert.strictEqual(shouldNotifyText(true, AppLayer.Devices), false);
    assert.strictEqual(shouldNotifyText(true, AppLayer.Hub), false);
    assert.strictEqual(shouldNotifyText(true, AppLayer.Fullscreen), false);
    assert.strictEqual(shouldNotifyText(false, AppLayer.Devices), true);
    assert.strictEqual(shouldNotifyText(false, AppLayer.Hub), true);
    assert.strictEqual(shouldNotifyText(false, AppLayer.Fullscreen), true);
  });

  it('notificationRequiresAnUnlockedDeviceAndALiveTokenWithoutConsumingText', () => {
    const item: ReceivedText = {
      id: 'txt_1',
      peer: 'peerA',
      text: 'hello',
      isLink: false,
      token: 42,
    };
    const queue: ReceivedText[] = [item];

    assert.strictEqual(notificationText(queue, 42, true), null);
    assert.strictEqual(notificationText(queue, 99, false), null);
    assert.strictEqual(notificationText(queue, 0, false), null);
    assert.strictEqual(notificationText(queue, 42, false), item);
    // Queue must not be consumed by lookup.
    assert.strictEqual(queue.length, 1);
    assert.strictEqual(queue[0], item);
  });

  it('transferTextUsesUtf8BytesAndRejectsInvalidInput', () => {
    const rockets: string = '🚀'.repeat(16384); // 16384 * 4 = 65536 UTF-8 bytes
    assert.strictEqual(validTransferText(rockets), true);
    assert.strictEqual(validTransferText(rockets + 'x'), false);
    assert.strictEqual(validTransferText('\uD800'), false);
    assert.strictEqual(validTransferText('a\u0000b'), false);
    assert.strictEqual(validTransferText('  \n'), false);
  });

  it('onlyCompleteWebLinksCanBeOpened', () => {
    assert.strictEqual(isWebLink('https://example.com/a:b?q=中文'), true);
    assert.strictEqual(isWebLink('HTTP://localhost:8080/'), true);
    assert.strictEqual(isWebLink('https://[::1]/'), true);

    assert.strictEqual(isWebLink('https://'), false);
    assert.strictEqual(isWebLink('https:///path'), false);
    assert.strictEqual(isWebLink('see https://example.com'), false);
    assert.strictEqual(isWebLink('https://a\n'), false);
    assert.strictEqual(isWebLink('https://a b'), false);
    assert.strictEqual(isWebLink('https://a\\b'), false);
    assert.strictEqual(isWebLink('https://user@host'), false);
    assert.strictEqual(isWebLink('https://a:70000'), false);
    assert.strictEqual(isWebLink('file:///tmp'), false);
    assert.strictEqual(isWebLink('intent://host'), false);
  });

  it('shareIntentPrefersStreamsAndPreservesTextOnce', () => {
    assert.strictEqual(sharedText('android.intent.action.SEND', true, 'hello', 'clip'), null);
    assert.strictEqual(sharedText('android.intent.action.SEND', false, 'hello', 'clip'), 'hello');
    assert.strictEqual(sharedText('android.intent.action.SEND', false, '   ', 'clip'), 'clip');
    assert.strictEqual(sharedText('android.intent.action.SEND', false, null, '  \n'), null);
    assert.strictEqual(sharedText('android.intent.action.VIEW', false, 'hello', 'clip'), null);
  });

  it('sanitizesDisplayNameWithoutLosingTheExtension', () => {
    const longStem: string = 'a'.repeat(160);
    const sanitized: string = transferFileName(`/tmp/evil/${longStem}:bad?.APK`);
    assert.ok(sanitized.length <= MAX_TRANSFER_FILE_NAME_LEN);
    assert.ok(sanitized.endsWith('.APK'));
    assert.strictEqual(sanitized.includes('/'), false);
    assert.strictEqual(sanitized.includes(':'), false);
    assert.strictEqual(sanitized.includes('?'), false);

    assert.strictEqual(transferFileName('...'), 'file');
    assert.strictEqual(fileMime('test.APK'), 'application/vnd.android.package-archive');
  });

  it('takeFileSendPeerConsumesPendingPeerOnce', () => {
    const ref: PeerRef = { value: 'peer-123' };
    assert.strictEqual(takeFileSendPeer(ref), 'peer-123');
    assert.strictEqual(takeFileSendPeer(ref), null);
    assert.strictEqual(ref.value, null);
  });

  it('receiptsExcludeFailedFilesAndRetainPublishedOnesThroughCancellation', async () => {
    const res = await publishReceivedFiles<string>(
      ['ok1.txt', 'fail.txt', 'ok2.txt', 'cancel.txt', 'after.txt'],
      async (p: string): Promise<string | null> => {
        if (p === 'fail.txt') {
          return null;
        }
        if (p === 'cancel.txt') {
          throw new TransferCancellationError('user cancelled');
        }
        return `uri://${p}`;
      },
    );
    assert.deepStrictEqual(res.published, ['uri://ok1.txt', 'uri://ok2.txt']);
    assert.strictEqual(res.failed, 1);
    assert.strictEqual(res.cancelled, true);
  });

  it('publishWithRollbackCancelsBeforeCommitAndReportsFailedDelete', async () => {
    let committed: boolean = false;
    let deletedTarget: string | null = null;

    const res = await publishWithRollback<string>(
      async (): Promise<string> => 'pending://entry-1',
      async (): Promise<void> => {
        throw new TransferCancellationError('cancelled during write');
      },
      async (): Promise<void> => {
        committed = true;
      },
      async (pending: string): Promise<void> => {
        deletedTarget = pending;
        throw new Error('delete failed');
      },
    );

    assert.strictEqual(committed, false);
    assert.strictEqual(deletedTarget, 'pending://entry-1');
    assert.strictEqual(res.committed, null);
    assert.strictEqual(res.rolledBack, false);
    assert.ok(res.cause instanceof TransferCancellationError);
    assert.ok(res.rollbackError instanceof Error);
    assert.strictEqual(res.rollbackError.message, 'delete failed');
  });

  it('acknowledgeAndCleanupStillRunsCleanupWhenReceiptThrows', async () => {
    let cleaned: boolean = false;
    const res = await acknowledgeAndCleanup(
      async (): Promise<void> => {
        throw new Error('receipt send failed');
      },
      async (): Promise<void> => {
        cleaned = true;
      },
    );

    assert.strictEqual(cleaned, true);
    assert.strictEqual(res.cleanedUp, true);
    assert.ok(res.ackError instanceof Error);
    assert.strictEqual(res.ackError.message, 'receipt send failed');
  });

  it('staleClearedViewModelDoesNotNotifyWhenActiveOwnerIsForeground', () => {
    assert.strictEqual(isUiForeground(2, 1, true), false);
    assert.strictEqual(isUiForeground(2, 2, true), true);
    assert.strictEqual(isUiForeground(2, 2, false), false);
  });
});
