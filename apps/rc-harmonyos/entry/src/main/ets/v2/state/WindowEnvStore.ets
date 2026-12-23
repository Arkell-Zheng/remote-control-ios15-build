import type { RcPalette } from '../ui/Theme';
import { getRcPalette } from '../ui/Theme';

export type EffectiveLang = 'zh' | 'en';

export interface WindowEnvPatch {
  isDark?: boolean;
  safeTop?: number;
  safeBottom?: number;
  safeLeft?: number;
  safeRight?: number;
  windowWidthVp?: number;
  windowHeightVp?: number;
  langVersion?: number;
  effectiveLang?: EffectiveLang;
  pageVisible?: boolean;
}

function resolveEffectiveLang(appLang: string | undefined, systemLang: string | undefined): EffectiveLang {
  if (appLang === 'en') {
    return 'en';
  }
  if (appLang === 'zh') {
    return 'zh';
  }
  if (systemLang !== undefined && systemLang.length > 0) {
    return systemLang.toLowerCase().startsWith('zh') ? 'zh' : 'en';
  }
  return 'zh';
}

/**
 * ArkUI State Management V2 singleton holding window insets, theme polarity,
 * language version, and page visibility for v2 UI components.
 */
@ObservedV2
export class WindowEnvStore {
  @Trace isDark: boolean = false;
  @Trace safeTop: number = 0;
  @Trace safeBottom: number = 0;
  @Trace safeLeft: number = 0;
  @Trace safeRight: number = 0;
  @Trace windowWidthVp: number = 360;
  @Trace windowHeightVp: number = 780;
  @Trace langVersion: number = 0;
  @Trace effectiveLang: EffectiveLang = 'zh';
  @Trace pageVisible: boolean = true;

  getPalette(): RcPalette {
    return getRcPalette(this.isDark);
  }

  /**
   * Synchronize window/theme/language state from `AppStorage` (populated by EntryAbility)
   * with optional explicit overrides. Only writes changed fields to avoid redundant V2 updates.
   */
  syncFromStorage(patch?: WindowEnvPatch): void {
    const nextDark: boolean = patch?.isDark ?? (AppStorage.get<boolean>('rcIsDark') ?? this.isDark);
    if (this.isDark !== nextDark) {
      this.isDark = nextDark;
    }

    const nextSafeTop: number = patch?.safeTop ?? (AppStorage.get<number>('rcSafeTop') ?? this.safeTop);
    if (this.safeTop !== nextSafeTop) {
      this.safeTop = nextSafeTop;
    }

    const nextSafeBottom: number = patch?.safeBottom ?? (AppStorage.get<number>('rcSafeBottom') ?? this.safeBottom);
    if (this.safeBottom !== nextSafeBottom) {
      this.safeBottom = nextSafeBottom;
    }

    const nextSafeLeft: number = patch?.safeLeft ?? (AppStorage.get<number>('rcSafeLeft') ?? this.safeLeft);
    if (this.safeLeft !== nextSafeLeft) {
      this.safeLeft = nextSafeLeft;
    }

    const nextSafeRight: number = patch?.safeRight ?? (AppStorage.get<number>('rcSafeRight') ?? this.safeRight);
    if (this.safeRight !== nextSafeRight) {
      this.safeRight = nextSafeRight;
    }

    const nextWidth: number = patch?.windowWidthVp ?? (AppStorage.get<number>('rcWindowWidthVp') ?? this.windowWidthVp);
    if (nextWidth > 0 && this.windowWidthVp !== nextWidth) {
      this.windowWidthVp = nextWidth;
    }

    const nextHeight: number = patch?.windowHeightVp ?? (AppStorage.get<number>('rcWindowHeightVp') ?? this.windowHeightVp);
    if (nextHeight > 0 && this.windowHeightVp !== nextHeight) {
      this.windowHeightVp = nextHeight;
    }

    const nextLangVersion: number = patch?.langVersion ?? (AppStorage.get<number>('rcLangVersion') ?? this.langVersion);
    if (this.langVersion !== nextLangVersion) {
      this.langVersion = nextLangVersion;
    }

    const nextLang: EffectiveLang = patch?.effectiveLang ?? resolveEffectiveLang(
      AppStorage.get<string>('rcAppLang'),
      AppStorage.get<string>('rcSystemLang'),
    );
    if (this.effectiveLang !== nextLang) {
      this.effectiveLang = nextLang;
    }

    const nextVisible: boolean = patch?.pageVisible ?? (AppStorage.get<boolean>('rcPageVisible') ?? this.pageVisible);
    if (this.pageVisible !== nextVisible) {
      this.pageVisible = nextVisible;
    }
  }
}

export const windowEnv: WindowEnvStore = new WindowEnvStore();
