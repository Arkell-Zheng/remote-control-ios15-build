import {
  AppRoot,
  handleAppRootBackPress,
  onAppRootPageHide,
  onAppRootPageShow,
} from '../v2/AppRoot';
import { windowEnv } from '../v2/state/WindowEnvStore';

@Entry
@Component
struct Index {
  @StorageProp('rcIsDark') @Watch('syncEnv') isDark: boolean = false;
  @StorageProp('rcSafeTop') @Watch('syncEnv') safeTop: number = 0;
  @StorageProp('rcSafeBottom') @Watch('syncEnv') safeBottom: number = 0;
  @StorageProp('rcSafeLeft') @Watch('syncEnv') safeLeft: number = 0;
  @StorageProp('rcSafeRight') @Watch('syncEnv') safeRight: number = 0;
  @StorageProp('rcWindowWidthVp') @Watch('syncEnv') windowWidthVp: number = 360;
  @StorageProp('rcWindowHeightVp') @Watch('syncEnv') windowHeightVp: number = 780;
  @StorageProp('rcLangVersion') @Watch('syncEnv') langVersion: number = 0;
  @StorageProp('rcAppLang') @Watch('syncEnv') appLang: string = 'system';
  @StorageProp('rcSystemLang') @Watch('syncEnv') systemLang: string = 'zh';

  private syncEnv(): void {
    windowEnv.syncFromStorage({
      isDark: this.isDark,
      safeTop: this.safeTop,
      safeBottom: this.safeBottom,
      safeLeft: this.safeLeft,
      safeRight: this.safeRight,
      windowWidthVp: this.windowWidthVp,
      windowHeightVp: this.windowHeightVp,
      langVersion: this.langVersion,
    });
  }

  aboutToAppear(): void {
    this.syncEnv();
  }

  onPageShow(): void {
    this.syncEnv();
    onAppRootPageShow();
  }

  onPageHide(): void {
    onAppRootPageHide();
  }

  onBackPress(): boolean {
    return handleAppRootBackPress();
  }

  build() {
    Column() {
      AppRoot()
    }
    .width('100%')
    .height('100%')
  }
}
