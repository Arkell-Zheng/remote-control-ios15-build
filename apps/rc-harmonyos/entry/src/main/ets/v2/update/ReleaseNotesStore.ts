export interface ReleaseNotesPayload {
  version: string;
  code: number;
  items: string[];
  isPostUpdate: boolean;
}

// The platform owns persistence; these are the values read and updated by the store.
export class ReleaseNotesPrefs {
  lastSeenCode: number = 0;
  pendingCode: number = 0;
  pendingVersion: string = '';
  pendingNotes: string = '';
  cachedCode: number = 0;
  cachedNotes: string = '';
}

function cleanVersion(version: string): string {
  const trimmed: string = version.trim();
  return trimmed.startsWith('v') ? trimmed.slice(1) : trimmed;
}

export class ReleaseNotesStore {
  static recordPendingUpdate(prefs: ReleaseNotesPrefs, targetVersion: string, targetCode: number,
    notes: string, currentCode: number): void {
    prefs.pendingCode = targetCode;
    prefs.pendingVersion = cleanVersion(targetVersion);
    prefs.pendingNotes = notes.trim();
    if (prefs.lastSeenCode === 0 && currentCode > 0) {
      prefs.lastSeenCode = currentCode;
    }
  }

  static pendingOnLaunch(prefs: ReleaseNotesPrefs, currentVersion: string, currentCode: number,
    isEn: boolean, firstInstallTimeMs: number, lastUpdateTimeMs: number): ReleaseNotesPayload | null {
    if (!ReleaseNotesStore.shouldShowAfterUpgrade(prefs.lastSeenCode, currentCode, prefs.pendingCode,
      firstInstallTimeMs, lastUpdateTimeMs)) {
      if (prefs.lastSeenCode === 0 && currentCode > 0) {
        prefs.lastSeenCode = currentCode;
      }
      return null;
    }

    const notes: string = prefs.pendingCode === currentCode ? prefs.pendingNotes : '';
    if (notes.trim().length > 0) {
      prefs.cachedCode = currentCode;
      prefs.cachedNotes = notes;
    }
    const items: string[] = ReleaseNotesStore.resolveItems(currentVersion, notes, isEn);
    if (items.length === 0) {
      ReleaseNotesStore.markSeen(prefs, currentCode);
      return null;
    }
    return { version: cleanVersion(currentVersion), code: currentCode, items: items, isPostUpdate: true };
  }

  static currentNotes(prefs: ReleaseNotesPrefs, currentVersion: string, currentCode: number,
    isEn: boolean): ReleaseNotesPayload | null {
    const notes: string = prefs.cachedCode === currentCode ? prefs.cachedNotes : '';
    const items: string[] = ReleaseNotesStore.resolveItems(currentVersion, notes, isEn);
    if (items.length === 0) {
      return null;
    }
    return { version: cleanVersion(currentVersion), code: currentCode, items: items, isPostUpdate: false };
  }

  static markSeen(prefs: ReleaseNotesPrefs, currentCode: number): void {
    prefs.lastSeenCode = currentCode;
    prefs.pendingCode = 0;
    prefs.pendingVersion = '';
    prefs.pendingNotes = '';
  }

  static shouldShowAfterUpgrade(lastSeenCode: number, currentCode: number, pendingCode: number,
    firstInstallTimeMs: number, lastUpdateTimeMs: number): boolean {
    if (currentCode <= 0) {
      return false;
    }
    if (lastSeenCode > 0) {
      return currentCode > lastSeenCode;
    }
    return pendingCode === currentCode ||
      (firstInstallTimeMs > 0 && lastUpdateTimeMs - firstInstallTimeMs > 5000);
  }

  static parseNotesLines(raw: string): string[] {
    const items: string[] = [];
    const bullet: RegExp = new RegExp('^([-*•]|[0-9]+[.)])[ \\t\\n\\x0B\\f\\r]+');
    for (const rawLine of raw.split(new RegExp('\\r\\n|[\\r\\n]'))) {
      const line: string = rawLine.trim();
      if (line.length === 0 || line.startsWith('#') || line.startsWith('---') || line.startsWith('```')) {
        continue;
      }
      const item: string = line.replace(bullet, '').split('**').join('').trim();
      if (item.length > 0) {
        items.push(item);
        if (items.length === 8) {
          break;
        }
      }
    }
    return items;
  }

  static resolveItems(version: string, rawManifestNotes: string, isEn: boolean): string[] {
    const manifest: string[] = ReleaseNotesStore.parseNotesLines(rawManifestNotes);
    if (manifest.length > 0) {
      return manifest;
    }
    switch (cleanVersion(version).split('-')[0]) {
      case '1.2.3':
        return isEn ? [
          'Added a quiet post-update release notes card—appears once after upgrading, tap × to dismiss',
          'Hidden the system mouse pointer automatically during fullscreen remote sessions',
          'Tap the version row in Settings → About anytime to revisit current release notes',
        ] : [
          '新增更新后轻量版本说明卡片，仅升级后出现一次，点 × 即可关闭',
          '全屏远程控制时自动隐藏系统鼠标指针，画面更干净',
          '设置页关于栏点击版本号可随时回顾当前版本更新内容',
        ];
      case '1.2.2':
        return isEn ? [
          'Refined morph keyboard bar with 6-dot drag grip, custom shortcuts, and landscape width slider',
          'Improved direct-touch gestures and prevented Control Center from overlapping the capsule',
          'Added interactive Touch Guide animations inside Control Center',
        ] : [
          '键盘快捷栏改为右侧 6 点拖拽把手、全英文键帽，并支持自定义快捷键与横屏宽度调节',
          '优化直触模式手势与控制中心弹窗防遮挡，折叠屏和竖屏不再与胶囊重叠',
          '新增操作指南与触控动画教学，随时可在控制中心查看',
        ];
      default:
        return [];
    }
  }
}
