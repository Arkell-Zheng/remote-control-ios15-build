import { it } from 'node:test';
import assert from 'node:assert/strict';
import { ReleaseNotesPrefs, ReleaseNotesStore } from '../../entry/src/main/ets/v2/update/ReleaseNotesStore';

const now: number = 1_700_000_000_000;
const code: number = 1_002_003;

it('update/ReleaseNotesStoreTest.freshInstallNeverShowsPopup', () => {
  const prefs = new ReleaseNotesPrefs();
  assert.equal(ReleaseNotesStore.shouldShowAfterUpgrade(0, code, 0, now, now + 500), false);
  assert.equal(ReleaseNotesStore.shouldShowAfterUpgrade(0, code, 0, now, now + 5000), false);
  assert.equal(ReleaseNotesStore.shouldShowAfterUpgrade(0, 0, 0, now, now + 6000), false);
  assert.equal(ReleaseNotesStore.pendingOnLaunch(prefs, '1.2.3', code, false, now, now + 500), null);
  assert.equal(prefs.lastSeenCode, code);
});

it('update/ReleaseNotesStoreTest.upgradeFromEarlierVersionWithoutPrefsShowsOnce', () => {
  const prefs = new ReleaseNotesPrefs();
  assert.equal(ReleaseNotesStore.shouldShowAfterUpgrade(0, code, 0, now, now + 120_000), true);
  const card = ReleaseNotesStore.pendingOnLaunch(prefs, ' v1.2.3-beta ', code, true, now, now + 120_000);
  assert.ok(card);
  assert.equal(card.version, '1.2.3-beta');
  assert.equal(card.code, code);
  assert.equal(card.isPostUpdate, true);
  assert.equal(card.items[0], 'Added a quiet post-update release notes card—appears once after upgrading, tap × to dismiss');
  ReleaseNotesStore.markSeen(prefs, code);
  assert.equal(ReleaseNotesStore.pendingOnLaunch(prefs, '1.2.3', code, true, now, now + 120_000), null);
});

it('update/ReleaseNotesStoreTest.inAppUpgradeWithPendingCodeShowsImmediately', () => {
  const prefs = new ReleaseNotesPrefs();
  assert.equal(ReleaseNotesStore.shouldShowAfterUpgrade(0, code, code, now, now), true);
  ReleaseNotesStore.recordPendingUpdate(prefs, ' v2.0 ', code, ' - 来自 manifest 的更新 ', code - 1);
  assert.equal(prefs.lastSeenCode, code - 1);
  assert.equal(prefs.pendingVersion, '2.0');
  assert.deepEqual(ReleaseNotesStore.pendingOnLaunch(prefs, 'v2.0', code, false, now, now), {
    version: '2.0', code, items: ['来自 manifest 的更新'], isPostUpdate: true,
  });
  ReleaseNotesStore.markSeen(prefs, code);
  assert.equal(prefs.pendingCode, 0);
  assert.equal(prefs.pendingVersion, '');
  assert.equal(prefs.pendingNotes, '');
  assert.deepEqual(ReleaseNotesStore.currentNotes(prefs, 'v2.0', code, true), {
    version: '2.0', code, items: ['来自 manifest 的更新'], isPostUpdate: false,
  });
  assert.equal(ReleaseNotesStore.currentNotes(prefs, '2.1', code + 1, true), null);
});

it('update/ReleaseNotesStoreTest.subsequentNormalUpgradeShowsOnlyWhenVersionIncreases', () => {
  assert.equal(ReleaseNotesStore.shouldShowAfterUpgrade(code - 1, code, 0, 1, 1), true);
  assert.equal(ReleaseNotesStore.shouldShowAfterUpgrade(code, code, 0, 1, 999_999), false);
  assert.equal(ReleaseNotesStore.shouldShowAfterUpgrade(code, code - 1, code - 1, 1, 999_999), false);
  const prefs = new ReleaseNotesPrefs();
  ReleaseNotesStore.recordPendingUpdate(prefs, '1.2.3', code, '- stale notes', code - 1);
  assert.equal(ReleaseNotesStore.pendingOnLaunch(prefs, '2.0', code + 1, false, now, now), null);
  assert.equal(prefs.lastSeenCode, code + 1);
  assert.equal(prefs.cachedNotes, '');
  assert.equal(prefs.pendingCode, 0);
});

it('update/ReleaseNotesStoreTest.parseNotesLinesStripsMarkdownAndCapsCount', () => {
  const raw: string = '## v1.2.3\r\n- **新功能**：轻量更新卡片\r* 修复键盘高度\n1. 隐藏系统光标\n---\n• 性能优化';
  assert.deepEqual(ReleaseNotesStore.parseNotesLines(raw), [
    '新功能：轻量更新卡片', '修复键盘高度', '隐藏系统光标', '性能优化',
  ]);
  assert.deepEqual(ReleaseNotesStore.parseNotesLines(
    '\n  ```\n**\n1) One\nTwo\nThree\nFour\nFive\nSix\nSeven\nEight\nNine',
  ), ['One', 'Two', 'Three', 'Four', 'Five', 'Six', 'Seven', 'Eight']);
});

it('update/ReleaseNotesStoreTest.resolveItemsPrefersManifestNotesAndFallsBackToCurated', () => {
  assert.deepEqual(ReleaseNotesStore.resolveItems('1.2.3', '- 来自 manifest 的更新', false), ['来自 manifest 的更新']);
  assert.equal(ReleaseNotesStore.resolveItems(' v1.2.3-rc.1 ', '# heading', false)[0],
    '新增更新后轻量版本说明卡片，仅升级后出现一次，点 × 即可关闭');
  assert.equal(ReleaseNotesStore.resolveItems('1.2.3', '', true)[2],
    'Tap the version row in Settings → About anytime to revisit current release notes');
  assert.equal(ReleaseNotesStore.resolveItems('1.2.2', '', false)[2], '新增操作指南与触控动画教学，随时可在控制中心查看');
  assert.equal(ReleaseNotesStore.resolveItems('1.2.2', '', true)[2], 'Added interactive Touch Guide animations inside Control Center');
  assert.deepEqual(ReleaseNotesStore.resolveItems('2.0', '', false), []);
});
