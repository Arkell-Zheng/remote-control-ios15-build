import { AbilityConstant, common, Configuration, ConfigurationConstant, UIAbility, Want } from '@kit.AbilityKit';
import { preferences } from '@kit.ArkData';
import { display, KeyboardAvoidMode, UIContext, window } from '@kit.ArkUI';
import { i18n } from '@kit.LocalizationKit';
import { hilog } from '@kit.PerformanceAnalysisKit';
import * as core from 'libentry.so';
import { AppLang, setAppLanguage, syncSystemLanguage } from '../theme/Strings';

const LOG_DOMAIN = 0x0000;
const LOG_TAG = 'RemoteControl';
const PREFS_STORE_NAME = 'rc_app_prefs';
const PREFS_KEY_JSON = 'prefs_json';

export type OrientationMode = 'portrait' | 'landscape' | 'auto';
export type ThemePreference = 'system' | 'light' | 'dark';

interface BootPrefsSnapshot {
  themeMode: ThemePreference;
  language: AppLang;
}

let activeMainWindow: window.Window | undefined = undefined;
let activeAbilityContext: common.UIAbilityContext | undefined = undefined;

function detectSystemLanguage(lang?: string): string {
  try {
    const raw = (lang && lang.length > 0 ? lang : i18n.System.getSystemLanguage()).toLowerCase();
    return raw.startsWith('zh') ? 'zh' : 'en';
  } catch {
    return 'zh';
  }
}

function readBootPrefsSync(context: common.UIAbilityContext): BootPrefsSnapshot {
  let themeMode: ThemePreference = 'system';
  let language: AppLang = 'system';
  try {
    const store: preferences.Preferences = preferences.getPreferencesSync(context, { name: PREFS_STORE_NAME });
    const raw: preferences.ValueType = store.getSync(PREFS_KEY_JSON, '');
    if (typeof raw === 'string' && raw.length > 0) {
      const parsed: Object = JSON.parse(raw) as Object;
      if (parsed !== null && typeof parsed === 'object' && !Array.isArray(parsed)) {
        const obj: Record<string, Object> = parsed as Record<string, Object>;
        const tm: Object = obj['themeMode'];
        if (tm === 'dark') {
          themeMode = 'dark';
        } else if (tm === 'light') {
          themeMode = 'light';
        } else if (tm === 'system') {
          themeMode = 'system';
        }
        const lg: Object = obj['language'];
        if (lg === 'en') {
          language = 'en';
        } else if (lg === 'zh') {
          language = 'zh';
        } else if (lg === 'system') {
          language = 'system';
        }
      }
    }
  } catch {
    // Fall back to default 'system' preferences if store is unreadable on cold launch.
  }
  return { themeMode: themeMode, language: language };
}

export function resolveEffectiveDark(themeMode: string, systemDark: boolean): boolean {
  if (themeMode === 'dark') {
    return true;
  }
  if (themeMode === 'light') {
    return false;
  }
  return systemDark;
}

export function getActiveWindow(): window.Window | undefined {
  return activeMainWindow;
}

export function getActiveAbilityContext(): common.UIAbilityContext | undefined {
  return activeAbilityContext;
}

export function syncSystemBarAppearance(isDark: boolean): void {
  const win = activeMainWindow;
  if (!win) {
    return;
  }
  const contentColor = isDark ? '#F5F5F7' : '#1D1D1F';
  const props: window.SystemBarProperties = {
    statusBarColor: '#00000000',
    navigationBarColor: '#00000000',
    statusBarContentColor: contentColor,
    navigationBarContentColor: contentColor,
  };
  try {
    win.setWindowSystemBarProperties(props).catch(() => {
      hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Could not update system bar properties.');
    });
  } catch {
    hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Could not request system bar properties.');
  }
}

export function applyThemeMode(mode: ThemePreference): void {
  AppStorage.setOrCreate('rcThemeMode', mode);
  const systemDark = AppStorage.get<boolean>('rcSystemDark') ?? false;
  const effectiveDark = resolveEffectiveDark(mode, systemDark);
  AppStorage.setOrCreate('rcIsDark', effectiveDark);
  syncSystemBarAppearance(effectiveDark);

  const ctx = activeAbilityContext;
  if (!ctx) {
    return;
  }
  let colorMode = ConfigurationConstant.ColorMode.COLOR_MODE_NOT_SET;
  if (mode === 'dark') {
    colorMode = ConfigurationConstant.ColorMode.COLOR_MODE_DARK;
  } else if (mode === 'light') {
    colorMode = ConfigurationConstant.ColorMode.COLOR_MODE_LIGHT;
  }
  try {
    ctx.getApplicationContext().setColorMode(colorMode);
  } catch {
    hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Could not update application color mode.');
  }
}

export function setPreferredOrientation(mode: OrientationMode): void {
  const win = activeMainWindow;
  if (!win) {
    return;
  }
  let orientation = window.Orientation.AUTO_ROTATION_RESTRICTED;
  if (mode === 'portrait') {
    orientation = window.Orientation.PORTRAIT;
  } else if (mode === 'landscape') {
    orientation = window.Orientation.AUTO_ROTATION_LANDSCAPE;
  }
  try {
    win.setPreferredOrientation(orientation).catch(() => {
      hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Could not set preferred window orientation.');
    });
  } catch {
    hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Could not request preferred window orientation.');
  }
}

export function setSystemBarVisible(visible: boolean): void {
  const win = activeMainWindow;
  if (!win) {
    return;
  }
  const bars: Array<'status' | 'navigation'> = visible ? ['status', 'navigation'] : [];
  try {
    win.setWindowSystemBarEnable(bars).catch(() => {
      hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Could not toggle system bar visibility.');
    });
  } catch {
    hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Could not request system bar visibility.');
  }
}

export default class EntryAbility extends UIAbility {
  private mainWindow: window.Window | undefined = undefined;
  private uiContext: UIContext | undefined = undefined;
  private mainWindowAttached: boolean = false;

  private avoidAreaListener = (data: window.AvoidAreaOptions): void => {
    if (
      data.type === window.AvoidAreaType.TYPE_SYSTEM ||
      data.type === window.AvoidAreaType.TYPE_NAVIGATION_INDICATOR ||
      data.type === window.AvoidAreaType.TYPE_CUTOUT
    ) {
      this.syncSafeAreas();
    }
  };

  private windowSizeListener = (size: window.Size): void => {
    this.syncWindowSize(size.width, size.height);
    this.syncSafeAreas();
  };

  private pxToVp(px: number): number {
    if (!Number.isFinite(px) || px <= 0) {
      return 0;
    }
    try {
      if (this.uiContext) {
        return Math.max(0, this.uiContext.px2vp(px));
      }
    } catch {
      // Fall back to default display density when UIContext is unavailable.
    }
    try {
      const density = display.getDefaultDisplaySync().densityPixels;
      if (density > 0) {
        return Math.max(0, px / density);
      }
    } catch {
      // Ignore display query failures.
    }
    return 0;
  }

  private syncWindowSize(widthPx: number, heightPx: number): void {
    const wVp = this.pxToVp(widthPx);
    const hVp = this.pxToVp(heightPx);
    if (wVp > 0) {
      AppStorage.setOrCreate('rcWindowWidthVp', Math.max(1, wVp));
    }
    if (hVp > 0) {
      AppStorage.setOrCreate('rcWindowHeightVp', Math.max(1, hVp));
    }
  }

  private syncWindowProperties(): void {
    const win = this.mainWindow;
    if (!win) {
      return;
    }
    try {
      const rect = win.getWindowProperties().windowRect;
      this.syncWindowSize(rect.width, rect.height);
    } catch {
      hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Could not read window properties.');
    }
  }

  private syncSafeAreas(): void {
    const win = this.mainWindow;
    if (!win) {
      return;
    }
    try {
      const systemArea = win.getWindowAvoidArea(window.AvoidAreaType.TYPE_SYSTEM);
      const navArea = win.getWindowAvoidArea(window.AvoidAreaType.TYPE_NAVIGATION_INDICATOR);
      const cutoutArea = win.getWindowAvoidArea(window.AvoidAreaType.TYPE_CUTOUT);

      const systemTop = this.pxToVp(systemArea.topRect.height);
      const systemBottom = this.pxToVp(systemArea.bottomRect.height);
      const systemLeft = this.pxToVp(systemArea.leftRect.width);
      const systemRight = this.pxToVp(systemArea.rightRect.width);

      const navBottom = this.pxToVp(navArea.bottomRect.height);

      const cutoutTop = this.pxToVp(cutoutArea.topRect.height);
      const cutoutBottom = this.pxToVp(cutoutArea.bottomRect.height);
      const cutoutLeft = this.pxToVp(cutoutArea.leftRect.width);
      const cutoutRight = this.pxToVp(cutoutArea.rightRect.width);

      AppStorage.setOrCreate('rcSafeTop', Math.max(systemTop, cutoutTop));
      AppStorage.setOrCreate('rcSafeBottom', Math.max(navBottom, systemBottom, cutoutBottom));
      AppStorage.setOrCreate('rcSafeLeft', Math.max(systemLeft, cutoutLeft));
      AppStorage.setOrCreate('rcSafeRight', Math.max(systemRight, cutoutRight));
    } catch {
      hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Could not read window avoid areas.');
    }
  }

  private syncColorMode(colorMode: ConfigurationConstant.ColorMode | undefined): void {
    const systemDark = colorMode === ConfigurationConstant.ColorMode.COLOR_MODE_DARK;
    AppStorage.setOrCreate('rcSystemDark', systemDark);
    const themeMode = AppStorage.get<string>('rcThemeMode') ?? 'system';
    const effectiveDark = resolveEffectiveDark(themeMode, systemDark);
    AppStorage.setOrCreate('rcIsDark', effectiveDark);
    syncSystemBarAppearance(effectiveDark);
  }

  private attachMainWindow(win: window.Window): void {
    if (this.mainWindow === win && this.mainWindowAttached) {
      return;
    }
    this.mainWindow = win;
    activeMainWindow = win;
    this.mainWindowAttached = true;

    try {
      win.setWindowLayoutFullScreen(true).then(() => {
        this.syncWindowProperties();
        this.syncSafeAreas();
        const isDark = AppStorage.get<boolean>('rcIsDark') ?? false;
        syncSystemBarAppearance(isDark);
      }).catch(() => {
        hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Could not enable full-screen window layout.');
      });
    } catch {
      hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Could not request full-screen window layout.');
    }

    try {
      win.on('avoidAreaChange', this.avoidAreaListener);
    } catch {
      hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Could not register avoidAreaChange listener.');
    }

    try {
      win.on('windowSizeChange', this.windowSizeListener);
    } catch {
      hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Could not register windowSizeChange listener.');
    }

    this.syncWindowProperties();
    this.syncSafeAreas();
  }

  onCreate(_want: Want, _launchParam: AbilityConstant.LaunchParam): void {
    activeAbilityContext = this.context;

    // Load persisted theme & language synchronously before first frame to avoid light/dark flash.
    const bootPrefs = readBootPrefsSync(this.context);
    const systemDark = this.context.config.colorMode === ConfigurationConstant.ColorMode.COLOR_MODE_DARK;
    AppStorage.setOrCreate('rcSystemDark', systemDark);
    applyThemeMode(bootPrefs.themeMode);

    syncSystemLanguage(detectSystemLanguage(this.context.config.language));
    setAppLanguage(bootPrefs.language);
  }

  onForeground(): void {
    try {
      core.onForeground();
    } catch {
      // Native engine may not be initialized yet on cold launch.
    }
  }

  onBackground(): void {
    try {
      core.onBackground();
    } catch {
      // Native engine may not be initialized yet.
    }
  }

  onDestroy(): void {
    activeAbilityContext = undefined;
  }

  onConfigurationUpdate(newConfig: Configuration): void {
    if (newConfig.colorMode !== undefined) {
      this.syncColorMode(newConfig.colorMode);
    }
    if (newConfig.language !== undefined) {
      syncSystemLanguage(detectSystemLanguage(newConfig.language));
    }
  }

  onWindowStageCreate(stage: window.WindowStage): void {
    AppStorage.setOrCreate('rcSafeTop', 0);
    AppStorage.setOrCreate('rcSafeBottom', 0);
    AppStorage.setOrCreate('rcSafeLeft', 0);
    AppStorage.setOrCreate('rcSafeRight', 0);
    AppStorage.setOrCreate('rcWindowWidthVp', 0);
    AppStorage.setOrCreate('rcWindowHeightVp', 0);

    try {
      this.attachMainWindow(stage.getMainWindowSync());
    } catch {
      hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Could not acquire main window.');
    }

    stage.loadContent('pages/Index', (error) => {
      if (error.code) {
        hilog.error(LOG_DOMAIN, LOG_TAG, 'Page load failed: %{public}d', error.code);
        return;
      }
      try {
        const mainWindow = this.mainWindow ?? stage.getMainWindowSync();
        const uiContext = mainWindow.getUIContext();
        this.uiContext = uiContext;
        uiContext.setKeyboardAvoidMode(KeyboardAvoidMode.RESIZE);
        this.attachMainWindow(mainWindow);
      } catch {
        hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Could not configure keyboard avoid mode.');
      }
      this.syncWindowProperties();
      this.syncSafeAreas();
      const isDark = AppStorage.get<boolean>('rcIsDark') ?? false;
      syncSystemBarAppearance(isDark);
    });
  }

  onWindowStageDestroy(): void {
    if (this.mainWindow) {
      if (this.mainWindowAttached) {
        try {
          this.mainWindow.off('avoidAreaChange', this.avoidAreaListener);
        } catch {
          // Ignore listener cleanup errors during teardown.
        }
        try {
          this.mainWindow.off('windowSizeChange', this.windowSizeListener);
        } catch {
          // Ignore listener cleanup errors during teardown.
        }
      }
      if (activeMainWindow === this.mainWindow) {
        activeMainWindow = undefined;
      }
      this.mainWindow = undefined;
    }
    this.mainWindowAttached = false;
    this.uiContext = undefined;
  }
}
