import { VirtualGamepadLayoutConfig } from '../input/VirtualGamepadLayout';
import {
  KBM_DEFAULT_PROFILE_ID,
  KbmBlankTapMode,
  KbmCameraMode,
  KbmGyroMode,
  KbmImportErrorCode,
  KbmProfile,
} from '../input/VirtualKbmModels';
import type { KbmImportResult } from '../input/VirtualKbmModels';
import { VirtualKbmTemplates } from '../input/VirtualKbmStore';
import {
  AudioState,
  FeedbackPrefs,
  GDRIVER_FAILED,
  GDRIVER_INSTALLED,
  GDRIVER_INSTALLING,
  GDRIVER_NOT_INSTALLED,
  HapticLevel,
  MAX_VIRTUAL_DISPLAYS,
  MonitorInfo,
  QualityPrefs,
  TouchMode,
  VDRIVER_FAILED,
  VDRIVER_INSTALLED,
  VDRIVER_INSTALLING,
  VdisplayPref,
} from '../model/Models';
import { liveStatsStore, LiveStatsStore } from '../state/LiveStatsStore';
import { windowEnv, WindowEnvStore } from '../state/WindowEnvStore';
import { RcStrings, stringsFor, virtualMonitorOrdinal } from './AppStrings';
import {
  BackArrowIcon,
  FloatingGlass,
  HairlineDivider,
  LiquidRowPillButton,
  PillButtonStyle,
  RcSwitch,
  RcSymbols,
  StatusBadge,
} from './DesignSystem';
import { FeedbackMatrix } from './FeedbackMatrix';
import { GlassBackdrop } from './GlassBackdrop';
import { MorphShortcutCustomizerContent } from './MorphKeyBar';
import { ControlCenterGuidePage } from './OnboardingGuide';
import { DEFAULT_MORPH_WIDTH_PCT, MorphShortcutDef } from './RemoteKeyboardLogic';
import { DarkRcPalette, RcRadii } from './Theme';
import { MonitorDpiRow } from './VirtualDisplayUi';
import { ControlCenterKbmPage, ControlCenterKbmProfilesPage } from './VirtualKbmControlCenter';

export enum ControlCenterPage {
  Root = 'Root',
  Display = 'Display',
  Quality = 'Quality',
  Audio = 'Audio',
  Gamepad = 'Gamepad',
  KeyboardMouse = 'KeyboardMouse',
  KeyboardMouseProfiles = 'KeyboardMouseProfiles',
  Security = 'Security',
  KeyboardShortcuts = 'KeyboardShortcuts',
  TouchFeedback = 'TouchFeedback',
  Guide = 'Guide',
}

interface SegOption {
  readonly key: string;
  readonly label: string;
}

@ComponentV2
struct CcSubHeader {
  @Param title: string = '';
  @Event onBack: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  build() {
    Column() {
      Row({ space: 6 }) {
        Stack({ alignContent: Alignment.Center }) {
          BackArrowIcon({
            tint: DarkRcPalette.label,
            iconSize: 16,
            strokeWidth: 2,
          })
        }
        .width(30)
        .height(30)
        .borderRadius(RcRadii.pill)
        .backgroundColor('#1AFFFFFF')
        .onClick(() => {
          this.onHaptic();
          this.onBack();
        })

        Text(this.title)
          .fontSize(15)
          .fontWeight(FontWeight.Medium)
          .fontColor(DarkRcPalette.label)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .layoutWeight(1)
      }
      .width('100%')
      .padding({ left: 2, right: 4, top: 2, bottom: 8 })
      .alignItems(VerticalAlign.Center)

      HairlineDivider({ darkOverlay: true })
    }
    .width('100%')
  }
}

@ComponentV2
struct CcSectionLabel {
  @Param text: string = '';

  build() {
    Text(this.text)
      .fontSize(11.5)
      .fontWeight(FontWeight.Medium)
      .fontColor(DarkRcPalette.label2)
      .width('100%')
      .padding({ left: 4, right: 4, top: 6, bottom: 2 })
      .maxLines(1)
  }
}

@ComponentV2
struct CcSubHeaderLinkRow {
  @Param leftText: string = '';
  @Param rightText: string = '';
  @Event onRightClick: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  build() {
    Row({ space: 6 }) {
      Text(this.leftText)
        .fontSize(11.5)
        .fontWeight(FontWeight.Medium)
        .fontColor(DarkRcPalette.label2)
        .maxLines(1)

      Blank()

      Row({ space: 2 }) {
        Text(this.rightText)
          .fontSize(11.5)
          .fontWeight(FontWeight.Medium)
          .fontColor(DarkRcPalette.label2)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .constraintSize({ maxWidth: 180 })

        SymbolGlyph(RcSymbols.CHEVRON_RIGHT)
          .fontSize(11)
          .fontColor([DarkRcPalette.label3])
          .renderingStrategy(SymbolRenderingStrategy.SINGLE)
      }
      .alignItems(VerticalAlign.Center)
      .padding({ left: 6, right: 2, top: 2, bottom: 2 })
      .borderRadius(RcRadii.pill)
      .onClick(() => {
        this.onHaptic();
        this.onRightClick();
      })
    }
    .width('100%')
    .padding({ left: 4, right: 2, top: 2, bottom: 2 })
    .alignItems(VerticalAlign.Center)
  }
}

@ComponentV2
struct CcAudioSliderRow {
  @Param label: string = '';
  @Param volume: number = 0;
  @Param active: boolean = true;
  @Param mutedTint: string = '#FFFF9F0A';
  @Event onToggleMute: () => void = () => {};
  @Event onSetVolume: (vol: number) => void = () => {};
  @Event onHaptic: () => void = () => {};

  build() {
    Row({ space: 8 }) {
      Stack({ alignContent: Alignment.Center }) {
        SymbolGlyph(this.active ? RcSymbols.SPEAKER : RcSymbols.SPEAKER_MUTE)
          .fontSize(15)
          .fontColor([this.active ? DarkRcPalette.label : this.mutedTint])
          .renderingStrategy(SymbolRenderingStrategy.SINGLE)
      }
      .width(30)
      .height(30)
      .borderRadius(RcRadii.pill)
      .backgroundColor(this.active ? '#17FFFFFF' : '#10FFFFFF')
      .border({ width: 0.75, color: '#1FFFFFFF' })
      .onClick(() => {
        this.onHaptic();
        this.onToggleMute();
      })

      Column({ space: 2 }) {
        Row() {
          Text(this.label)
            .fontSize(12)
            .fontWeight(FontWeight.Medium)
            .fontColor(DarkRcPalette.label)
            .maxLines(1)
          Blank()
          Text(`${this.volume}%`)
            .fontSize(11.5)
            .fontWeight(FontWeight.Medium)
            .fontColor(DarkRcPalette.label2)
            .fontFamily('monospace')
        }
        .width('100%')

        Slider({
          value: this.volume,
          min: 0,
          max: 100,
          step: 1,
          style: SliderStyle.OutSet,
        })
          .width('100%')
          .height(22)
          .trackColor('#33FFFFFF')
          .selectedColor(this.active ? '#FFFFFFFF' : '#66FFFFFF')
          .onChange((v: number, mode: SliderChangeMode) => {
            if (mode === SliderChangeMode.Begin && Math.round(v) === Math.round(this.volume)) {
              return;
            }
            this.onSetVolume(Math.round(v));
          })
      }
      .layoutWeight(1)
    }
    .width('100%')
    .padding({ left: 4, right: 4, top: 2, bottom: 2 })
    .alignItems(VerticalAlign.Center)
  }
}

@ComponentV2
struct CcNavRow {
  @Param icon: Resource | undefined = undefined;
  @Param title: string = '';
  @Param subtitle: string = '';
  @Param valueText: string = '';
  @Param valueAccent: boolean = false;
  @Event onTap: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  build() {
    Row({ space: 10 }) {
      if (this.icon !== undefined) {
        Stack({ alignContent: Alignment.Center }) {
          SymbolGlyph(this.icon)
            .fontSize(16)
            .fontColor([DarkRcPalette.label])
            .renderingStrategy(SymbolRenderingStrategy.SINGLE)
        }
        .width(28)
        .height(28)
        .borderRadius(8)
        .backgroundColor('#14FFFFFF')
      }

      Column({ space: 2 }) {
        Text(this.title)
          .fontSize(13.5)
          .fontWeight(FontWeight.Medium)
          .fontColor(DarkRcPalette.label)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })

        if (this.subtitle.length > 0) {
          Text(this.subtitle)
            .fontSize(11)
            .fontColor(DarkRcPalette.label2)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
        }
      }
      .layoutWeight(1)
      .alignItems(HorizontalAlign.Start)

      if (this.valueText.length > 0) {
        Text(this.valueText)
          .fontSize(12)
          .fontWeight(this.valueAccent ? FontWeight.Medium : FontWeight.Regular)
          .fontColor(this.valueAccent ? DarkRcPalette.accent : DarkRcPalette.label2)
          .maxLines(1)
      }

      SymbolGlyph(RcSymbols.CHEVRON_RIGHT)
        .fontSize(13)
        .fontColor([DarkRcPalette.label3])
        .renderingStrategy(SymbolRenderingStrategy.SINGLE)
    }
    .width('100%')
    .padding({ left: 8, right: 8, top: 9, bottom: 9 })
    .borderRadius(RcRadii.tile)
    .onClick(() => {
      this.onHaptic();
      this.onTap();
    })
  }
}

@ComponentV2
struct CcToggleRow {
  @Param title: string = '';
  @Param subtitle: string = '';
  @Param checked: boolean = false;
  @Param isEnabled: boolean = true;
  @Event onCheckedChange: (next: boolean) => void = () => {};
  @Event onHaptic: () => void = () => {};

  build() {
    Row({ space: 10 }) {
      Column({ space: 2 }) {
        Text(this.title)
          .fontSize(13.5)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.isEnabled ? DarkRcPalette.label : DarkRcPalette.label3)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })

        if (this.subtitle.length > 0) {
          Text(this.subtitle)
            .fontSize(11)
            .fontColor(DarkRcPalette.label2)
            .maxLines(2)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
        }
      }
      .layoutWeight(1)
      .alignItems(HorizontalAlign.Start)

      RcSwitch({
        checked: this.checked,
        darkOverlay: true,
        onCheckedChange: (next: boolean) => {
          if (this.isEnabled) {
            this.onCheckedChange(next);
          }
        },
        onHaptic: () => this.onHaptic(),
      })
        .opacity(this.isEnabled ? 1 : 0.45)
        .enabled(this.isEnabled)
    }
    .width('100%')
    .padding({ left: 8, right: 8, top: 8, bottom: 8 })
    .alignItems(VerticalAlign.Center)
  }
}

@ComponentV2
struct CcSegmentedBar {
  @Param options: SegOption[] = [];
  @Param selectedKey: string = '';
  @Event onSelect: (key: string) => void = () => {};
  @Event onHaptic: () => void = () => {};

  build() {
    Row({ space: 3 }) {
      ForEach(this.options, (opt: SegOption) => {
        Stack({ alignContent: Alignment.Center }) {
          Text(opt.label)
            .fontSize(11.5)
            .fontWeight(this.selectedKey === opt.key ? FontWeight.Medium : FontWeight.Normal)
            .fontColor(this.selectedKey === opt.key ? '#FF141519' : DarkRcPalette.label)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
        }
        .layoutWeight(1)
        .height(30)
        .borderRadius(RcRadii.pill)
        .backgroundColor(this.selectedKey === opt.key ? '#F2FFFFFF' : Color.Transparent)
        .onClick(() => {
          if (this.selectedKey !== opt.key) {
            this.onHaptic();
            this.onSelect(opt.key);
          }
        })
      }, (opt: SegOption) => opt.key)
    }
    .width('100%')
    .padding(3)
    .borderRadius(RcRadii.pill)
    .backgroundColor(DarkRcPalette.segTrack)
  }
}

@ComponentV2
struct CcSliderRow {
  @Param label: string = '';
  @Param valueText: string = '';
  @Param value: number = 0;
  @Param minVal: number = 0;
  @Param maxVal: number = 100;
  @Param stepVal: number = 1;
  @Param isEnabled: boolean = true;
  @Event onValueChange: (next: number) => void = () => {};

  build() {
    Column({ space: 4 }) {
      Row() {
        Text(this.label)
          .fontSize(12.5)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.isEnabled ? DarkRcPalette.label : DarkRcPalette.label3)
        Blank()
        Text(this.valueText)
          .fontSize(12)
          .fontWeight(FontWeight.Medium)
          .fontColor(DarkRcPalette.label2)
          .fontFamily('monospace')
      }
      .width('100%')

      Slider({
        value: this.value,
        min: this.minVal,
        max: this.maxVal,
        step: this.stepVal,
        style: SliderStyle.OutSet,
      })
        .width('100%')
        .trackColor('#33FFFFFF')
        .selectedColor('#FFFFFFFF')
        .enabled(this.isEnabled)
        .opacity(this.isEnabled ? 1 : 0.45)
        .onChange((v: number, mode: SliderChangeMode) => {
          if (mode === SliderChangeMode.Begin && Math.round(v) === Math.round(this.value)) {
            return;
          }
          this.onValueChange(v);
        })
    }
    .width('100%')
    .padding({ left: 8, right: 8, top: 4, bottom: 4 })
  }
}

/**
 * Fullscreen Control Center popover — 1:1 ArkUI V2 port of Android `FullscreenControlCenter.kt`.
 *
 * Covers all 11 subpages: Root, Display, Quality, Audio, Gamepad, KeyboardMouse,
 * KeyboardMouseProfiles, Security, KeyboardShortcuts, TouchFeedback, and Guide.
 */
@ComponentV2
export struct FullscreenControlCenter {
  @Param visible: boolean = false;
  @Param initialPage: ControlCenterPage = ControlCenterPage.Root;
  @Param backdrop: GlassBackdrop | undefined = undefined;

  // Session & host metadata
  @Param deviceName: string = '';
  @Param vpnDegraded: boolean = false;
  @Param hostMac: boolean = false;
  @Param touchMode: TouchMode = TouchMode.Trackpad;
  @Param nativeMultiTouch: boolean = false;
  @Param hostSupportsMultiTouch: boolean = false;
  @Param hasOwnRelay: boolean = false;
  @Param edgeAutoHide: boolean = true;
  @Param canCaptureMouse: boolean = false;

  // Displays
  @Param monitors: ReadonlyArray<MonitorInfo> = [];
  @Param currentMonitorIndex: number = 0;
  @Param vdriverStatus: number = 0;
  @Param vdisplayPref: VdisplayPref = new VdisplayPref();
  @Param sessionMonitorDpi: Map<string, number> = new Map<string, number>();

  // Quality & Audio
  @Param quality: QualityPrefs = new QualityPrefs();
  @Param audio: AudioState = new AudioState();

  // Security & Privacy
  @Param privacyScreen: boolean = false;
  @Param privacyAllowed: boolean = false;
  @Param pendingPrivacy: boolean | null = null;
  @Param privacyNotice: string = '';
  @Param remoteLocked: boolean = false;
  @Param remoteCanUnlock: boolean = false;
  @Param canVaultUnlock: boolean = false;

  // Feedback
  @Param feedbackPrefs: FeedbackPrefs = new FeedbackPrefs();

  // Virtual Gamepad
  @Param virtualGamepadOpen: boolean = false;
  @Param gamepadDriverStatus: number = -1;
  @Param gamepadLayout: VirtualGamepadLayoutConfig = VirtualGamepadLayoutConfig.defaultLandscape();

  // Virtual KBM
  @Param virtualKbmOpen: boolean = false;
  @Param kbmProfiles: KbmProfile[] = VirtualKbmTemplates.builtinProfiles();
  @Param kbmActiveProfile: KbmProfile = VirtualKbmTemplates.defaultProfile();
  @Param kbmActiveProfileId: string = KBM_DEFAULT_PROFILE_ID;
  @Param gyroSupported: boolean = false;

  // Morph Keyboard Shortcuts
  @Param morphOrder: ReadonlyArray<string> = [];
  @Param morphCustomKeys: ReadonlyArray<MorphShortcutDef> = [];
  @Param morphWidthPct: number = DEFAULT_MORPH_WIDTH_PCT;

  // Callbacks
  @Event onDismiss: () => void = () => {};
  @Event onDisconnect: () => void = () => {};
  @Event onSelectMonitor: (index: number) => void = () => {};
  @Event onSetMonitorDpi: (monitorId: string, dpiPercent: number) => void = () => {};
  @Event onSetRememberMonitorDpi: (remember: boolean) => void = () => {};
  @Event onOpenCreateDisplay: () => void = () => {};
  @Event onCloseVirtualDisplay: (slot: number) => void = () => {};
  @Event onInstallVirtualDriver: () => void = () => {};
  @Event onUpdateQuality: (next: QualityPrefs) => void = () => {};
  @Event onSetRelayOnly: (relayOnly: boolean) => void = () => {};
  @Event onSetShowStatsHud: (show: boolean) => void = () => {};
  @Event onToggleAudioEnabled: () => void = () => {};
  @Event onSetAudioVolume: (vol: number) => void = () => {};
  @Event onToggleHostAudioMute: () => void = () => {};
  @Event onSetHostAudioVolume: (vol: number) => void = () => {};
  @Event onSetAudioOptions: (channels: number, lossless: boolean) => void = () => {};
  @Event onSetPrivacyScreen: (enabled: boolean) => void = () => {};
  @Event onSetAutoPrivacy: (enabled: boolean) => void = () => {};
  @Event onSetPrivacyOverlay: (overlay: boolean) => void = () => {};
  @Event onSetLockOnDisconnect: (enabled: boolean) => void = () => {};
  @Event onUnlockWithVault: () => void = () => {};
  @Event onOpenUnlockDialog: () => void = () => {};
  @Event onSendCtrlAltDel: () => void = () => {};
  @Event onSendForceQuitMac: () => void = () => {};
  @Event onSetNativeMultiTouch: (enabled: boolean) => void = () => {};
  @Event onSetEdgeAutoHide: (enabled: boolean) => void = () => {};
  @Event onCaptureMouse: () => void = () => {};
  @Event onUpdateFeedbackPrefs: (next: FeedbackPrefs) => void = () => {};
  @Event onPreviewHaptic: (level: HapticLevel) => void = () => {};
  @Event onSetVirtualGamepadOpen: (open: boolean) => void = () => {};
  @Event onOpenGamepadEditor: () => void = () => {};
  @Event onUpdateGamepadLayout: (next: VirtualGamepadLayoutConfig) => void = () => {};
  @Event onInstallGamepadDriver: () => void = () => {};
  @Event onSetVirtualKbmOpen: (open: boolean) => void = () => {};
  @Event onOpenKbmEditor: () => void = () => {};
  @Event onKbmCameraModeChange: (mode: KbmCameraMode) => void = () => {};
  @Event onKbmBlankTapModeChange: (mode: KbmBlankTapMode) => void = () => {};
  @Event onKbmSensitivityChange: (value: number) => void = () => {};
  @Event onKbmOpacityChange: (value: number) => void = () => {};
  @Event onKbmGyroModeChange: (mode: KbmGyroMode) => void = () => {};
  @Event onKbmGyroSensitivityChange: (value: number) => void = () => {};
  @Event onSelectKbmProfile: (id: string) => void = () => {};
  @Event onDuplicateKbmProfile: (id: string) => void = () => {};
  @Event onRenameKbmProfile: (id: string, name: string) => void = () => {};
  @Event onDeleteKbmProfile: (id: string) => void = () => {};
  @Event onResetKbmBuiltin: (id: string) => void = () => {};
  @Event onExportKbmShareCode: (profile: KbmProfile) => void = () => {};
  @Event onImportKbmShareCode: (code: string) => KbmImportResult = (): KbmImportResult => ({
    ok: false,
    code: KbmImportErrorCode.INVALID_JSON,
  });
  @Event onMorphAddCustomKey: (def: MorphShortcutDef) => void = () => {};
  @Event onMorphDeleteCustomKey: (id: string) => void = () => {};
  @Event onMorphWidthPctChange: (pct: number) => void = () => {};
  @Event onMorphOrderChange: (nextOrder: string[]) => void = () => {};
  @Event onMorphResetDefault: () => void = () => {};
  @Event onReplayTutorials: () => void = () => {};
  @Event onShowToast: (message: string) => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private page: ControlCenterPage = ControlCenterPage.Root;
  private readonly env: WindowEnvStore = windowEnv;
  private readonly stats: LiveStatsStore = liveStatsStore;

  @Monitor('visible', 'initialPage')
  onVisibilityChanged(): void {
    if (this.visible) {
      this.page = this.initialPage;
    }
  }

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  @Computed
  get resolvedDeviceTitle(): string {
    const trimmed: string = this.deviceName.trim();
    if (trimmed.length > 0) {
      return trimmed;
    }
    return this.strings.isEn ? 'Computer' : '电脑';
  }

  @Computed
  get activeMonitor(): MonitorInfo | null {
    for (let i = 0; i < this.monitors.length; i++) {
      if (this.monitors[i].index === this.currentMonitorIndex) {
        return this.monitors[i];
      }
    }
    return this.monitors.length > 0 ? this.monitors[0] : null;
  }

  @Computed
  get virtualDisplayCount(): number {
    let count: number = 0;
    for (let i = 0; i < this.monitors.length; i++) {
      if (this.monitors[i].isVirtual) {
        count++;
      }
    }
    return count;
  }

  @Computed
  get canCreateVirtualDisplay(): boolean {
    return !this.hostMac &&
      this.vdriverStatus === VDRIVER_INSTALLED &&
      this.virtualDisplayCount < MAX_VIRTUAL_DISPLAYS;
  }

  @Computed
  get monitorSegmentOptions(): SegOption[] {
    const result: SegOption[] = [];
    let virtN = 0;
    for (let i = 0; i < this.monitors.length; i++) {
      const m: MonitorInfo = this.monitors[i];
      if (m.isVirtual) {
        virtN++;
      }
      result.push({
        key: `${m.index}`,
        label: this.strings.monitorTitle(m.index, m.primary, m.isVirtual, virtN),
      });
    }
    return result;
  }

  @Computed
  get canUseNativeMultiTouch(): boolean {
    return this.touchMode === TouchMode.Direct && this.hostSupportsMultiTouch;
  }

  @Computed
  get activeMonitorDpi(): number {
    const mon: MonitorInfo | null = this.activeMonitor;
    if (mon === null) {
      return 0;
    }
    const sessionVal: number | undefined = this.sessionMonitorDpi.get(mon.id);
    if (sessionVal !== undefined && sessionVal > 0) {
      return sessionVal;
    }
    return mon.dpiPercent;
  }

  @Computed
  get popoverWidth(): number {
    const maxW: number = Math.max(280, this.env.windowWidthVp - this.env.safeLeft - this.env.safeRight - 24);
    return Math.min(344, maxW);
  }

  @Computed
  get popoverMaxHeight(): number {
    const availH: number = Math.max(0, this.env.windowHeightVp - this.env.safeTop - this.env.safeBottom - 36);
    return Math.min(580, availH);
  }

  private qualitySummary(): string {
    const s: RcStrings = this.strings;
    const resText: string =
      this.quality.resPreset === 0
        ? s.fsAuto
        : (this.quality.resPreset === 1 ? s.fsNative : `${this.quality.resPreset}p`);
    const fpsText: string = this.quality.fpsPreset === 0 ? s.fsAuto : `${this.quality.fpsPreset}fps`;
    return `${resText} · ${fpsText}`;
  }

  private updateQualityPatch(
    resPreset?: number,
    fpsPreset?: number,
    mbpsPreset?: number,
    yuv444?: boolean,
  ): void {
    this.onUpdateQuality(
      new QualityPrefs({
        resPreset: resPreset !== undefined ? resPreset : this.quality.resPreset,
        fpsPreset: fpsPreset !== undefined ? fpsPreset : this.quality.fpsPreset,
        mbpsPreset: mbpsPreset !== undefined ? mbpsPreset : this.quality.mbpsPreset,
        yuv444: yuv444 !== undefined ? yuv444 : this.quality.yuv444,
        relayOnly: this.quality.relayOnly,
        showStatsHud: this.quality.showStatsHud,
      }),
    );
  }

  private isFeedbackPrefsDefault(): boolean {
    const p: FeedbackPrefs = this.feedbackPrefs;
    const d: FeedbackPrefs = new FeedbackPrefs();
    return p.trackpadRipple === d.trackpadRipple &&
      p.trackpadHoldRing === d.trackpadHoldRing &&
      p.trackpadHaptic === d.trackpadHaptic &&
      p.directRipple === d.directRipple &&
      p.directHoldRing === d.directHoldRing &&
      p.directHaptic === d.directHaptic &&
      p.nativeTouchHaptic === d.nativeTouchHaptic &&
      p.keyboardWheelHaptic === d.keyboardWheelHaptic &&
      p.uiHaptic === d.uiHaptic &&
      p.showScrollWheel === d.showScrollWheel &&
      p.showPanWheel === d.showPanWheel &&
      p.threeFingerAutoIme === d.threeFingerAutoIme &&
      p.tapTextAutoIme === d.tapTextAutoIme;
  }

  private nativeMultiTouchSubtitle(): string {
    if (this.touchMode !== TouchMode.Direct) {
      return this.strings.isEn ? 'Direct mode only' : '仅直触模式可用';
    }
    if (!this.hostSupportsMultiTouch) {
      return this.strings.isEn
        ? 'Requires a supported Windows host and input permission'
        : '需要支持此功能的 Windows 被控端和输入权限';
    }
    return this.strings.isEn ? 'Pass multi-touch · locked at 1:1' : '多指直传远程，画面锁定 1:1';
  }

  @Builder
  private buildRootPage() {
    Scroll() {
      Column({ space: 6 }) {
        // 1. Top header row: green status dot + device name + live fps · rttMs + VPN hint
        Row({ space: 8 }) {
          Column()
            .width(7)
            .height(7)
            .borderRadius(4)
            .backgroundColor(DarkRcPalette.green)

          Text(this.resolvedDeviceTitle)
            .fontSize(14)
            .fontWeight(FontWeight.Medium)
            .fontColor(DarkRcPalette.label)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
            .layoutWeight(1)

          Text(`${this.stats.fps} fps · ${this.stats.rttMs} ms`)
            .fontSize(11)
            .fontColor(DarkRcPalette.label2)
            .fontFamily('monospace')
            .maxLines(1)
        }
        .width('100%')
        .padding({ left: 4, right: 4, top: 2, bottom: 2 })
        .alignItems(VerticalAlign.Center)

        if (this.vpnDegraded) {
          Text(this.strings.fsVpnDegradeHint)
            .fontSize(11)
            .lineHeight(15)
            .fontColor(DarkRcPalette.warnText)
            .width('100%')
            .padding({ left: 4, right: 4, bottom: 2 })
        }

        HairlineDivider({ darkOverlay: true })

        // 2. Current Display section: "当前显示" + "管理 ›" + segmented monitor switcher + "+" button
        CcSubHeaderLinkRow({
          leftText: this.strings.fsCurrentDisplay,
          rightText: this.strings.fsManage,
          onRightClick: () => {
            this.page = ControlCenterPage.Display;
          },
          onHaptic: () => this.onHaptic(),
        })

        Row({ space: 6 }) {
          if (this.monitors.length > 0) {
            Column() {
              CcSegmentedBar({
                options: this.monitorSegmentOptions,
                selectedKey: `${this.activeMonitor !== null ? this.activeMonitor.index : this.currentMonitorIndex}`,
                onSelect: (k: string) => this.onSelectMonitor(Number(k)),
                onHaptic: () => this.onHaptic(),
              })
            }
            .layoutWeight(1)
          } else {
            Text(this.strings.vdNoDisplayTitle)
              .fontSize(12)
              .fontColor(DarkRcPalette.label2)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
              .layoutWeight(1)
              .padding({ left: 4 })
          }

          if (!this.hostMac) {
            Stack({ alignContent: Alignment.Center }) {
              SymbolGlyph(RcSymbols.PLUS)
                .fontSize(15)
                .fontColor([DarkRcPalette.label])
                .renderingStrategy(SymbolRenderingStrategy.SINGLE)
            }
            .width(34)
            .height(34)
            .borderRadius(RcRadii.pill)
            .backgroundColor(this.canCreateVirtualDisplay ? '#17FFFFFF' : '#0DFFFFFF')
            .border({ width: 0.75, color: '#1FFFFFFF' })
            .opacity(this.canCreateVirtualDisplay ? 1 : 0.45)
            .enabled(this.canCreateVirtualDisplay)
            .onClick(() => {
              if (this.canCreateVirtualDisplay) {
                this.onHaptic();
                this.onDismiss();
                this.onOpenCreateDisplay();
              }
            })
          }
        }
        .width('100%')
        .padding({ left: 2, right: 2, bottom: 2 })
        .alignItems(VerticalAlign.Center)

        // 3. Native Multi-Touch toggle (non-Mac)
        if (!this.hostMac) {
          HairlineDivider({ darkOverlay: true })

          CcToggleRow({
            title: this.strings.isEn ? 'Native multi-touch' : '原生多点触控',
            subtitle: this.nativeMultiTouchSubtitle(),
            checked: this.canUseNativeMultiTouch && this.nativeMultiTouch,
            isEnabled: this.canUseNativeMultiTouch,
            onCheckedChange: (next: boolean) => this.onSetNativeMultiTouch(next),
            onHaptic: () => this.onHaptic(),
          })
        }

        HairlineDivider({ darkOverlay: true })

        // 4. Audio section: "声音" + statusSummary link + dual volume sliders
        CcSubHeaderLinkRow({
          leftText: this.strings.fsAudio,
          rightText: this.audio.statusSummary,
          onRightClick: () => {
            this.page = ControlCenterPage.Audio;
          },
          onHaptic: () => this.onHaptic(),
        })

        CcAudioSliderRow({
          label: this.strings.fsHostSpeaker,
          volume: this.audio.displayHostVolume,
          active: this.audio.displayHostVolume > 0,
          mutedTint: '#FFFF9F0A',
          onToggleMute: () => this.onToggleHostAudioMute(),
          onSetVolume: (v: number) => this.onSetHostAudioVolume(v),
          onHaptic: () => this.onHaptic(),
        })

        CcAudioSliderRow({
          label: this.strings.fsStreamToPhone,
          volume: this.audio.displayVolume,
          active: this.audio.enabled && this.audio.volume > 0,
          mutedTint: DarkRcPalette.label2,
          onToggleMute: () => this.onToggleAudioEnabled(),
          onSetVolume: (v: number) => this.onSetAudioVolume(v),
          onHaptic: () => this.onHaptic(),
        })

        HairlineDivider({ darkOverlay: true })

        // 5. Frequent subpages (exact Android order)
        CcNavRow({
          icon: RcSymbols.SETTINGS,
          title: this.strings.fsNavQualityTitle,
          subtitle: this.strings.fsNavQualitySub,
          valueText: this.qualitySummary(),
          onTap: () => {
            this.page = ControlCenterPage.Quality;
          },
          onHaptic: () => this.onHaptic(),
        })

        CcNavRow({
          icon: RcSymbols.SHIELD,
          title: this.strings.fsNavSecurityTitle,
          subtitle: this.strings.fsNavSecuritySub,
          valueText: this.privacyScreen ? this.strings.fsPrivacyOnShort : this.strings.fsSystemControlShort,
          valueAccent: this.privacyScreen,
          onTap: () => {
            this.page = ControlCenterPage.Security;
          },
          onHaptic: () => this.onHaptic(),
        })

        if (!this.hostMac) {
          CcNavRow({
            icon: RcSymbols.GAMEPAD,
            title: this.strings.fsNavGamepadTitle,
            subtitle: this.strings.fsNavGamepadSub,
            valueText: this.virtualGamepadOpen ? this.strings.fsStateOn : this.strings.fsStateOff,
            valueAccent: this.virtualGamepadOpen,
            onTap: () => {
              this.page = ControlCenterPage.Gamepad;
            },
            onHaptic: () => this.onHaptic(),
          })
        }

        CcNavRow({
          icon: RcSymbols.KEYBOARD,
          title: this.strings.kbmStrings.title,
          subtitle: this.strings.kbmStrings.subtitle,
          valueText: this.virtualKbmOpen ? this.strings.kbmStrings.stateOn : this.strings.kbmStrings.stateOff,
          valueAccent: this.virtualKbmOpen,
          onTap: () => {
            this.page = ControlCenterPage.KeyboardMouse;
          },
          onHaptic: () => this.onHaptic(),
        })

        HairlineDivider({ darkOverlay: true })

        // 6. Low-frequency preferences & guide (exact Android order)
        CcNavRow({
          icon: RcSymbols.KEYBOARD,
          title: this.strings.isEn ? 'Keyboard Shortcuts' : '自定义键盘快捷键',
          subtitle: this.strings.isEn ? 'Drag to reorder · add or remove keys' : '拖拽排序 · 增删按键',
          valueText: this.strings.isEn ? `${this.morphOrder.length} keys` : `${this.morphOrder.length} 键`,
          onTap: () => {
            this.page = ControlCenterPage.KeyboardShortcuts;
          },
          onHaptic: () => this.onHaptic(),
        })

        if (this.canCaptureMouse) {
          CcNavRow({
            icon: RcSymbols.TOUCHPAD,
            title: this.strings.isEn ? 'Game mouse' : '游戏鼠标',
            subtitle: this.strings.isEn
              ? "Auto-switches for most games; enable manually if camera won't turn"
              : '大部分游戏自动切换；仅在视角转不动时手动开启',
            valueText: this.strings.isEn ? 'Capture' : '启用',
            onTap: () => {
              this.onDismiss();
              this.onCaptureMouse();
            },
            onHaptic: () => this.onHaptic(),
          })
        }

        CcToggleRow({
          title: this.strings.isEn ? 'Edge Pill Auto-Hide' : '胶囊贴边缩为光条',
          subtitle: this.strings.isEn
            ? 'Fold into a light bar at screen edges; tap to expand'
            : '拖到屏幕边缘自动藏成光条，轻触弹回',
          checked: this.edgeAutoHide,
          onCheckedChange: (next: boolean) => this.onSetEdgeAutoHide(next),
          onHaptic: () => this.onHaptic(),
        })

        CcNavRow({
          icon: RcSymbols.TOUCHPAD,
          title: this.strings.secTouchFeedback,
          subtitle: this.strings.fbNavSubtitle,
          valueText: this.isFeedbackPrefsDefault()
            ? (this.strings.isEn ? 'Default' : '默认')
            : (this.strings.isEn ? 'Custom' : '已自定义'),
          onTap: () => {
            this.page = ControlCenterPage.TouchFeedback;
          },
          onHaptic: () => this.onHaptic(),
        })

        CcNavRow({
          icon: RcSymbols.TOUCHPAD,
          title: this.strings.isEn ? 'Gesture & UI Guide' : '操作指南',
          subtitle: this.hostMac
            ? (this.strings.isEn ? 'Touch gestures · keyboard · Mac keys' : '手势说明 · 键盘自定义 · Mac 按键')
            : (this.strings.isEn ? 'Touch gestures · keyboard · gamepad' : '手势说明 · 键盘自定义 · 手柄'),
          valueText: this.touchMode === TouchMode.Direct
            ? (this.strings.isEn ? 'Direct' : '直触')
            : (this.strings.isEn ? 'Trackpad' : '触控板'),
          onTap: () => {
            this.page = ControlCenterPage.Guide;
          },
          onHaptic: () => this.onHaptic(),
        })
      }
      .width('100%')
      .padding({ bottom: 4 })
    }
    .scrollBar(BarState.Off).align(Alignment.Top)
    .layoutWeight(1)
  }

  @Builder
  private buildDisplayPage() {
    Column({ space: 6 }) {
      CcSubHeader({
        title: this.hostMac ? this.strings.fsNavDisplayTitleMac : this.strings.fsNavDisplayTitle,
        onBack: () => {
          this.page = ControlCenterPage.Root;
        },
        onHaptic: () => this.onHaptic(),
      })

      Scroll() {
        Column({ space: 8 }) {
          CcSectionLabel({ text: this.strings.fsAllDisplays })

          ForEach(this.monitors.slice(), (mon: MonitorInfo, idx: number) => {
            Row({ space: 8 }) {
              Column({ space: 2 }) {
                Row({ space: 6 }) {
                  Text(this.strings.monitorTitle(mon.index, mon.primary, mon.isVirtual, virtualMonitorOrdinal(this.monitors, idx)))
                    .fontSize(13)
                    .fontWeight(FontWeight.Medium)
                    .fontColor(DarkRcPalette.label)
                    .maxLines(1)
                    .textOverflow({ overflow: TextOverflow.Ellipsis })

                  if (mon.index === this.currentMonitorIndex) {
                    StatusBadge({
                      text: this.strings.fsCurrentBadge,
                      tone: 'direct',
                      compact: true,
                      showDot: false,
                      darkOverlay: true,
                    })
                  }

                  if (this.strings.monitorKind(mon.kind).length > 0) {
                    StatusBadge({
                      text: this.strings.monitorKind(mon.kind),
                      tone: 'neutral',
                      compact: true,
                      showDot: false,
                      darkOverlay: true,
                    })
                  }
                }
                .alignItems(VerticalAlign.Center)

                Text(`${mon.width}×${mon.height} · ${mon.hz}Hz${mon.scaleLabel}`)
                  .fontSize(11)
                  .fontColor(DarkRcPalette.label2)
                  .maxLines(1)
              }
              .layoutWeight(1)
              .alignItems(HorizontalAlign.Start)

              if (mon.index !== this.currentMonitorIndex) {
                LiquidRowPillButton({
                  text: this.strings.fsSwitch,
                  pillStyle: PillButtonStyle.Primary,
                  darkOverlay: true,
                  onAction: () => this.onSelectMonitor(mon.index),
                  onHaptic: () => this.onHaptic(),
                })
              }

              if (mon.isVirtual) {
                LiquidRowPillButton({
                  text: this.strings.fsRemove,
                  pillStyle: PillButtonStyle.Danger,
                  darkOverlay: true,
                  onAction: () => this.onCloseVirtualDisplay(mon.slot),
                  onHaptic: () => this.onHaptic(),
                })
              }
            }
            .width('100%')
            .padding({ left: 10, right: 8, top: 8, bottom: 8 })
            .borderRadius(RcRadii.tile)
            .backgroundColor(mon.index === this.currentMonitorIndex ? '#1E0A84FF' : '#12FFFFFF')
          }, (mon: MonitorInfo, idx: number) => `mon_${mon.index}_${mon.id}_${mon.width}x${mon.height}_${mon.hz}_${mon.dpiPercent}_${mon.primary ? 1 : 0}_${mon.isVirtual ? 1 : 0}_${mon.slot}_v${virtualMonitorOrdinal(this.monitors, idx)}`)

          if (this.activeMonitor !== null && this.activeMonitor.dpiSteps.length > 0) {
            HairlineDivider({ darkOverlay: true })
            MonitorDpiRow({
              monitor: this.activeMonitor,
              activeDpi: this.activeMonitorDpi,
              rememberDpi: this.vdisplayPref.rememberMonitorDpi,
              darkOverlay: true,
              onSelectDpi: (monitorId: string, dpi: number) => this.onSetMonitorDpi(monitorId, dpi),
              onSetRememberDpi: (remember: boolean) => this.onSetRememberMonitorDpi(remember),
              onHaptic: () => this.onHaptic(),
            })
          }

          if (!this.hostMac) {
            HairlineDivider({ darkOverlay: true })
            if (this.vdriverStatus === VDRIVER_INSTALLED) {
              Row() {
                LiquidRowPillButton({
                  text: this.strings.createVirtualDisplay,
                  pillStyle: PillButtonStyle.Primary,
                  isEnabled: this.virtualDisplayCount < MAX_VIRTUAL_DISPLAYS,
                  darkOverlay: true,
                  onAction: () => {
                    this.onDismiss();
                    this.onOpenCreateDisplay();
                  },
                  onHaptic: () => this.onHaptic(),
                })
              }
              .width('100%')
              .padding({ left: 6, right: 6, top: 4 })
            } else {
              Row({ space: 8 }) {
                Text(
                  this.vdriverStatus === VDRIVER_INSTALLING
                    ? this.strings.vdInstallingDriver
                    : (this.vdriverStatus === VDRIVER_FAILED
                      ? this.strings.vdDriverFailed
                      : this.strings.vdNoDriverTitle),
                )
                  .fontSize(12)
                  .fontColor(DarkRcPalette.label2)
                  .layoutWeight(1)

                if (this.vdriverStatus !== VDRIVER_INSTALLING) {
                  LiquidRowPillButton({
                    text: this.strings.vdInstallDriverBtn,
                    pillStyle: PillButtonStyle.Primary,
                    darkOverlay: true,
                    onAction: () => this.onInstallVirtualDriver(),
                    onHaptic: () => this.onHaptic(),
                  })
                }
              }
              .width('100%')
              .padding({ left: 8, right: 8, top: 4 })
              .alignItems(VerticalAlign.Center)
            }
          }
        }
        .width('100%')
        .padding({ bottom: 8 })
      }
      .scrollBar(BarState.Off).align(Alignment.Top)
      .layoutWeight(1)
    }
    .width('100%')
    .layoutWeight(1)
  }

  @Builder
  private buildQualityPage() {
    Column({ space: 6 }) {
      CcSubHeader({
        title: this.strings.fsNavQualityTitle,
        onBack: () => {
          this.page = ControlCenterPage.Root;
        },
        onHaptic: () => this.onHaptic(),
      })

      Scroll() {
        Column({ space: 8 }) {
          CcSectionLabel({ text: this.strings.fsResolution })
          CcSegmentedBar({
            options: [
              { key: '0', label: this.strings.fsAuto },
              { key: '1', label: this.strings.fsNative },
              { key: '1440', label: '1440p' },
              { key: '1080', label: '1080p' },
              { key: '720', label: '720p' },
            ],
            selectedKey: `${this.quality.resPreset}`,
            onSelect: (k: string) => this.updateQualityPatch(Number(k), undefined, undefined, undefined),
            onHaptic: () => this.onHaptic(),
          })

          CcSectionLabel({ text: this.strings.fsFps })
          CcSegmentedBar({
            options: [
              { key: '0', label: this.strings.fsAuto },
              { key: '30', label: '30' },
              { key: '60', label: '60' },
              { key: '90', label: '90' },
              { key: '120', label: '120' },
              { key: '144', label: '144' },
            ],
            selectedKey: `${this.quality.fpsPreset}`,
            onSelect: (k: string) => this.updateQualityPatch(undefined, Number(k), undefined, undefined),
            onHaptic: () => this.onHaptic(),
          })

          CcSectionLabel({ text: this.strings.fsBitrateLimit })
          CcSegmentedBar({
            options: [
              { key: '0', label: this.strings.fsAuto },
              { key: '2', label: '2M' },
              { key: '5', label: '5M' },
              { key: '10', label: '10M' },
              { key: '20', label: '20M' },
              { key: '40', label: '40M' },
              { key: '80', label: '80M' },
            ],
            selectedKey: `${this.quality.mbpsPreset}`,
            onSelect: (k: string) => this.updateQualityPatch(undefined, undefined, Number(k), undefined),
            onHaptic: () => this.onHaptic(),
          })

          CcSectionLabel({ text: this.strings.fsChromaTitle })
          CcSegmentedBar({
            options: [
              { key: '420', label: this.strings.fsChromaSave },
              { key: '444', label: this.strings.fsChromaSharp },
            ],
            selectedKey: this.quality.yuv444 ? '444' : '420',
            onSelect: (k: string) => this.updateQualityPatch(undefined, undefined, undefined, k === '444'),
            onHaptic: () => this.onHaptic(),
          })

          HairlineDivider({ darkOverlay: true })

          if (this.hasOwnRelay) {
            CcToggleRow({
              title: this.strings.fsRelayOnlyTitle,
              subtitle: this.strings.fsRelayOnlySub,
              checked: this.quality.relayOnly,
              onCheckedChange: (next: boolean) => this.onSetRelayOnly(next),
              onHaptic: () => this.onHaptic(),
            })
          }

          CcToggleRow({
            title: this.strings.fsShowStatsHudTitle,
            checked: this.quality.showStatsHud,
            onCheckedChange: (next: boolean) => this.onSetShowStatsHud(next),
            onHaptic: () => this.onHaptic(),
          })
        }
        .width('100%')
        .padding({ bottom: 8 })
      }
      .scrollBar(BarState.Off).align(Alignment.Top)
      .layoutWeight(1)
    }
    .width('100%')
    .layoutWeight(1)
  }

  @Builder
  private buildAudioPage() {
    Column({ space: 6 }) {
      CcSubHeader({
        title: this.strings.fsAudioSubTitle,
        onBack: () => {
          this.page = ControlCenterPage.Root;
        },
        onHaptic: () => this.onHaptic(),
      })

      Scroll() {
        Column({ space: 8 }) {
          CcSectionLabel({ text: this.strings.fsAudioCodec })
          CcSegmentedBar({
            options: [
              { key: 'opus', label: this.strings.fsAudioStd },
              { key: 'pcm', label: this.strings.fsAudioLosslessShort },
            ],
            selectedKey: this.audio.lossless ? 'pcm' : 'opus',
            onSelect: (k: string) => this.onSetAudioOptions(this.audio.channels, k === 'pcm'),
            onHaptic: () => this.onHaptic(),
          })

          CcSectionLabel({ text: this.strings.fsAudioChannel })
          CcSegmentedBar({
            options: [
              { key: '2', label: this.strings.fsStereo },
              { key: '1', label: this.strings.fsMono },
            ],
            selectedKey: `${this.audio.channels === 1 ? 1 : 2}`,
            onSelect: (k: string) => this.onSetAudioOptions(Number(k), this.audio.lossless),
            onHaptic: () => this.onHaptic(),
          })
        }
        .width('100%')
        .padding({ bottom: 8 })
      }
      .scrollBar(BarState.Off).align(Alignment.Top)
      .layoutWeight(1)
    }
    .width('100%')
    .layoutWeight(1)
  }

  @Builder
  private buildGamepadPage() {
    Column({ space: 6 }) {
      CcSubHeader({
        title: this.strings.fsNavGamepadTitle,
        onBack: () => {
          this.page = ControlCenterPage.Root;
        },
        onHaptic: () => this.onHaptic(),
      })

      Scroll() {
        Column({ space: 8 }) {
          CcToggleRow({
            title: this.strings.fsShowGamepad,
            subtitle: this.strings.fsShowGamepadSub,
            checked: this.virtualGamepadOpen,
            onCheckedChange: (next: boolean) => this.onSetVirtualGamepadOpen(next),
            onHaptic: () => this.onHaptic(),
          })

          Row({ space: 8 }) {
            Column({ space: 2 }) {
              Text(this.strings.fsEditGamepadLayout)
                .fontSize(13)
                .fontWeight(FontWeight.Medium)
                .fontColor(DarkRcPalette.label)
              Text(this.strings.fsEditGamepadLayoutHint)
                .fontSize(11)
                .fontColor(DarkRcPalette.label2)
                .maxLines(2)
            }
            .layoutWeight(1)
            .alignItems(HorizontalAlign.Start)

            LiquidRowPillButton({
              text: this.strings.isEn ? 'Edit' : '调整',
              pillStyle: PillButtonStyle.Primary,
              darkOverlay: true,
              onAction: () => {
                this.onDismiss();
                this.onOpenGamepadEditor();
              },
              onHaptic: () => this.onHaptic(),
            })
          }
          .width('100%')
          .padding({ left: 8, right: 8, top: 4, bottom: 4 })
          .alignItems(VerticalAlign.Center)

          CcSliderRow({
            label: this.strings.fsGpOpacity,
            valueText: `${Math.round(this.gamepadLayout.alpha * 100)}%`,
            value: Math.round(this.gamepadLayout.alpha * 100),
            minVal: 15,
            maxVal: 100,
            stepVal: 5,
            onValueChange: (v: number) => this.onUpdateGamepadLayout(this.gamepadLayout.withAlpha(v / 100)),
          })

          CcSliderRow({
            label: this.strings.fsGpGameRumble,
            valueText: `${Math.round(this.gamepadLayout.rumbleStrength * 100)}%`,
            value: Math.round(this.gamepadLayout.rumbleStrength * 100),
            minVal: 0,
            maxVal: 100,
            stepVal: 10,
            onValueChange: (v: number) => this.onUpdateGamepadLayout(this.gamepadLayout.withRumbleStrength(v / 100)),
          })

          CcSectionLabel({ text: this.strings.fsGpButtonHaptic })
          CcSegmentedBar({
            options: [
              { key: HapticLevel.OFF, label: this.strings.isEn ? 'Off' : '关' },
              { key: HapticLevel.LIGHT, label: this.strings.isEn ? 'Light' : '轻' },
              { key: HapticLevel.MEDIUM, label: this.strings.isEn ? 'Med' : '中' },
              { key: HapticLevel.STRONG, label: this.strings.isEn ? 'Strong' : '强' },
            ],
            selectedKey: this.gamepadLayout.controls.values().next().value?.hapticLevel ?? HapticLevel.MEDIUM,
            onSelect: (k: string) => {
              const level: HapticLevel =
                k === HapticLevel.OFF
                  ? HapticLevel.OFF
                  : (k === HapticLevel.LIGHT
                    ? HapticLevel.LIGHT
                    : (k === HapticLevel.STRONG ? HapticLevel.STRONG : HapticLevel.MEDIUM));
              this.onPreviewHaptic(level);
              this.onUpdateGamepadLayout(this.gamepadLayout.withAllHaptics(level));
            },
          })

          CcToggleRow({
            title: this.strings.isEn ? 'Pure Gamepad Mode' : '纯手柄防误触',
            subtitle: this.strings.isEn
              ? 'Ignore touches outside gamepad controls'
              : '锁定画面空白区域，避免游戏中误触鼠标',
            checked: this.gamepadLayout.pureGamepadMode,
            onCheckedChange: (next: boolean) => {
              this.onUpdateGamepadLayout(this.gamepadLayout.copy({ pureGamepadMode: next }));
            },
            onHaptic: () => this.onHaptic(),
          })

          if (!this.hostMac) {
            HairlineDivider({ darkOverlay: true })
            Row({ space: 8 }) {
              Column({ space: 2 }) {
                Text(this.strings.fsGpDriverTitle)
                  .fontSize(13)
                  .fontWeight(FontWeight.Medium)
                  .fontColor(DarkRcPalette.label)
                Text(
                  this.gamepadDriverStatus === GDRIVER_INSTALLED
                    ? this.strings.fsGpDriverReadySub
                    : (this.gamepadDriverStatus === GDRIVER_INSTALLING
                      ? this.strings.fsGpDriverInstallingSub
                      : (this.gamepadDriverStatus === GDRIVER_FAILED
                        ? this.strings.fsGpDriverFailedSub
                        : (this.gamepadDriverStatus === GDRIVER_NOT_INSTALLED
                          ? this.strings.fsGpDriverMissingSub
                          : this.strings.fsGpDriverUnknownSub))),
                )
                  .fontSize(11)
                  .fontColor(DarkRcPalette.label2)
                  .maxLines(2)
              }
              .layoutWeight(1)
              .alignItems(HorizontalAlign.Start)

              if (this.gamepadDriverStatus === GDRIVER_INSTALLED) {
                StatusBadge({
                  text: this.strings.fsGpDriverReadyBadge,
                  tone: 'online',
                  compact: true,
                  showDot: false,
                  darkOverlay: true,
                })
              } else if (this.gamepadDriverStatus !== GDRIVER_INSTALLING) {
                LiquidRowPillButton({
                  text: this.strings.btnInstallGamepadDriver,
                  pillStyle: PillButtonStyle.Primary,
                  darkOverlay: true,
                  onAction: () => this.onInstallGamepadDriver(),
                  onHaptic: () => this.onHaptic(),
                })
              }
            }
            .width('100%')
            .padding({ left: 8, right: 8, top: 4 })
            .alignItems(VerticalAlign.Center)
          }
        }
        .width('100%')
        .padding({ bottom: 8 })
      }
      .scrollBar(BarState.Off).align(Alignment.Top)
      .layoutWeight(1)
    }
    .width('100%')
    .layoutWeight(1)
  }

  @Builder
  private buildSecurityPage() {
    Column({ space: 6 }) {
      CcSubHeader({
        title: this.strings.fsNavSecurityTitle,
        onBack: () => {
          this.page = ControlCenterPage.Root;
        },
        onHaptic: () => this.onHaptic(),
      })

      Scroll() {
        Column({ space: 8 }) {
          CcToggleRow({
            title: this.strings.privacyScreen,
            subtitle: !this.privacyAllowed
              ? this.strings.privacyNoPerm
              : (this.pendingPrivacy !== null
                ? (this.pendingPrivacy ? this.strings.privacyStarting : this.strings.privacyStopping)
                : (this.privacyScreen ? this.strings.privacyOnDesc : this.strings.privacyOffDesc)),
            checked: this.pendingPrivacy !== null ? this.pendingPrivacy : this.privacyScreen,
            isEnabled: this.privacyAllowed && this.pendingPrivacy === null,
            onCheckedChange: (next: boolean) => this.onSetPrivacyScreen(next),
            onHaptic: () => this.onHaptic(),
          })

          if (!this.hostMac) {
            CcSectionLabel({ text: this.strings.isEn ? 'Privacy Mode' : '隐私屏方式' })
            CcSegmentedBar({
              options: [
                { key: 'blackout', label: this.strings.isEn ? 'True Blackout' : '真熄屏' },
                { key: 'overlay', label: this.strings.isEn ? 'Screen Curtain' : '黑幕遮挡' },
              ],
              selectedKey: this.vdisplayPref.privacyOverlay ? 'overlay' : 'blackout',
              onSelect: (k: string) => this.onSetPrivacyOverlay(k === 'overlay'),
              onHaptic: () => this.onHaptic(),
            })
          }

          CcToggleRow({
            title: this.strings.privacyAutoEnable,
            checked: this.vdisplayPref.autoPrivacy,
            isEnabled: this.privacyAllowed,
            onCheckedChange: (next: boolean) => this.onSetAutoPrivacy(next),
            onHaptic: () => this.onHaptic(),
          })

          CcToggleRow({
            title: this.strings.lockOnDisconnect,
            subtitle: this.privacyScreen
              ? this.strings.fsPrivacyForcedLockSub
              : (this.hostMac ? this.strings.fsLockOnDiscMacSub : this.strings.fsLockOnDiscNormalSub),
            checked: this.privacyScreen || this.vdisplayPref.lockOnDisconnect,
            isEnabled: !this.privacyScreen,
            onCheckedChange: (next: boolean) => this.onSetLockOnDisconnect(next),
            onHaptic: () => this.onHaptic(),
          })

          HairlineDivider({ darkOverlay: true })

          if (this.remoteLocked && this.remoteCanUnlock) {
            Row({ space: 8 }) {
              Text(this.strings.isEn ? 'Remote host is locked' : '远端电脑已锁屏或屏保')
                .fontSize(12.5)
                .fontColor(DarkRcPalette.warnText)
                .layoutWeight(1)

              LiquidRowPillButton({
                text: this.canVaultUnlock
                  ? (this.strings.isEn ? 'Unlock' : '一键解锁')
                  : (this.strings.isEn ? 'Unlock' : '输入密码'),
                pillStyle: PillButtonStyle.Primary,
                darkOverlay: true,
                onAction: () => {
                  if (this.canVaultUnlock) {
                    this.onUnlockWithVault();
                  } else {
                    this.onOpenUnlockDialog();
                  }
                },
                onHaptic: () => this.onHaptic(),
              })
            }
            .width('100%')
            .padding({ left: 8, right: 8, top: 4, bottom: 4 })
            .alignItems(VerticalAlign.Center)
          }

          Row({ space: 8 }) {
            Column({ space: 2 }) {
              Text(this.hostMac ? this.strings.fsForceQuitMac : this.strings.fsSendCtrlAltDel)
                .fontSize(13)
                .fontWeight(FontWeight.Medium)
                .fontColor(DarkRcPalette.label)
              if (!this.hostMac) {
                Text(this.strings.fsSecurityScreenHint)
                  .fontSize(11)
                  .fontColor(DarkRcPalette.label2)
                  .maxLines(2)
              }
            }
            .layoutWeight(1)
            .alignItems(HorizontalAlign.Start)

            LiquidRowPillButton({
              text: this.strings.isEn ? 'Send' : '发送',
              pillStyle: PillButtonStyle.Secondary,
              darkOverlay: true,
              onAction: () => {
                if (this.hostMac) {
                  this.onSendForceQuitMac();
                } else {
                  this.onSendCtrlAltDel();
                }
              },
              onHaptic: () => this.onHaptic(),
            })
          }
          .width('100%')
          .padding({ left: 8, right: 8, top: 4, bottom: 4 })
          .alignItems(VerticalAlign.Center)

          Row({ space: 10 }) {
            Text(this.strings.fsDisconnectRemote)
              .fontSize(13.5)
              .fontWeight(FontWeight.Medium)
              .fontColor(DarkRcPalette.redText)
              .maxLines(1)
              .layoutWeight(1)

            SymbolGlyph(RcSymbols.POWER)
              .fontSize(16)
              .fontColor([DarkRcPalette.redText])
              .renderingStrategy(SymbolRenderingStrategy.SINGLE)
          }
          .width('100%')
          .padding({ left: 12, right: 12, top: 10, bottom: 10 })
          .borderRadius(RcRadii.tile)
          .backgroundColor(DarkRcPalette.redTint)
          .border({ width: 0.75, color: '#33FF453A' })
          .alignItems(VerticalAlign.Center)
          .onClick(() => {
            this.onHaptic();
            this.onDismiss();
            this.onDisconnect();
          })
        }
        .width('100%')
        .padding({ bottom: 8 })
      }
      .scrollBar(BarState.Off).align(Alignment.Top)
      .layoutWeight(1)
    }
    .width('100%')
    .layoutWeight(1)
  }

  build() {
    if (this.visible) {
      Stack({ alignContent: Alignment.Center }) {
        // Scrim to dismiss popover when tapping outside
        Column()
          .width('100%')
          .height('100%')
          .backgroundColor('#66000000')
          .onClick(() => {
            this.onHaptic();
            this.onDismiss();
          })

        Column() {
          FloatingGlass({
            cornerRadius: RcRadii.sheet,
            darkOverlay: true,
            elevation: 20,
            backdrop: this.backdrop,
          }) {
            Column() {
            if (this.page === ControlCenterPage.Root) {
              this.buildRootPage()
            } else if (this.page === ControlCenterPage.Display) {
              this.buildDisplayPage()
            } else if (this.page === ControlCenterPage.Quality) {
              this.buildQualityPage()
            } else if (this.page === ControlCenterPage.Audio) {
              this.buildAudioPage()
            } else if (this.page === ControlCenterPage.Gamepad) {
              this.buildGamepadPage()
            } else if (this.page === ControlCenterPage.KeyboardMouse) {
              ControlCenterKbmPage({
                isEnabled: this.virtualKbmOpen,
                activeProfile: this.kbmActiveProfile,
                gyroSupported: this.gyroSupported,
                backdrop: this.backdrop !== undefined ? this.backdrop : null,
                onBack: () => {
                  this.page = ControlCenterPage.Root;
                },
                onToggleEnabled: (enabled: boolean) => this.onSetVirtualKbmOpen(enabled),
                onOpenProfiles: () => {
                  this.page = ControlCenterPage.KeyboardMouseProfiles;
                },
                onOpenEditor: () => {
                  this.onDismiss();
                  this.onOpenKbmEditor();
                },
                onCameraModeChange: (mode: KbmCameraMode) => this.onKbmCameraModeChange(mode),
                onBlankTapModeChange: (mode: KbmBlankTapMode) => this.onKbmBlankTapModeChange(mode),
                onSensitivityChange: (value: number) => this.onKbmSensitivityChange(value),
                onOpacityChange: (value: number) => this.onKbmOpacityChange(value),
                onGyroModeChange: (mode: KbmGyroMode) => this.onKbmGyroModeChange(mode),
                onGyroSensitivityChange: (value: number) => this.onKbmGyroSensitivityChange(value),
                onHaptic: () => this.onHaptic(),
              })
            } else if (this.page === ControlCenterPage.KeyboardMouseProfiles) {
              ControlCenterKbmProfilesPage({
                profiles: this.kbmProfiles,
                activeProfileId: this.kbmActiveProfileId,
                backdrop: this.backdrop !== undefined ? this.backdrop : null,
                onBack: () => {
                  this.page = ControlCenterPage.KeyboardMouse;
                },
                onSelectProfile: (id: string) => this.onSelectKbmProfile(id),
                onDuplicateProfile: (id: string) => this.onDuplicateKbmProfile(id),
                onRenameProfile: (id: string, name: string) => this.onRenameKbmProfile(id, name),
                onDeleteProfile: (id: string) => this.onDeleteKbmProfile(id),
                onResetBuiltin: (id: string) => this.onResetKbmBuiltin(id),
                onExportShareCode: (profile: KbmProfile) => this.onExportKbmShareCode(profile),
                onImportShareCode: (code: string): KbmImportResult => this.onImportKbmShareCode(code),
                onHaptic: () => this.onHaptic(),
              })
            } else if (this.page === ControlCenterPage.Security) {
              this.buildSecurityPage()
            } else if (this.page === ControlCenterPage.KeyboardShortcuts) {
              MorphShortcutCustomizerContent({
                order: this.morphOrder,
                customKeys: this.morphCustomKeys,
                widthPct: this.morphWidthPct,
                macHost: this.hostMac,
                onAddCustomKey: (def: MorphShortcutDef) => this.onMorphAddCustomKey(def),
                onDeleteCustomKey: (id: string) => this.onMorphDeleteCustomKey(id),
                onWidthPctChange: (pct: number) => this.onMorphWidthPctChange(pct),
                onBack: () => {
                  this.page = ControlCenterPage.Root;
                },
                onOrderChange: (nextOrder: string[]) => this.onMorphOrderChange(nextOrder),
                onResetDefault: () => this.onMorphResetDefault(),
                onShowToast: (msg: string) => this.onShowToast(msg),
                onHaptic: () => this.onHaptic(),
              })
            } else if (this.page === ControlCenterPage.TouchFeedback) {
              Column({ space: 6 }) {
                CcSubHeader({
                  title: this.strings.secTouchFeedback,
                  onBack: () => {
                    this.page = ControlCenterPage.Root;
                  },
                  onHaptic: () => this.onHaptic(),
                })
                Scroll() {
                  FeedbackMatrix({
                    prefs: this.feedbackPrefs,
                    darkOverlay: true,
                    onChange: (next: FeedbackPrefs) => this.onUpdateFeedbackPrefs(next),
                    onPreviewHaptic: (level: HapticLevel) => this.onPreviewHaptic(level),
                    onHaptic: () => this.onHaptic(),
                  })
                }
                .scrollBar(BarState.Off).align(Alignment.Top)
                .layoutWeight(1)
              }
              .width('100%')
              .layoutWeight(1)
            } else if (this.page === ControlCenterPage.Guide) {
              Column({ space: 6 }) {
                CcSubHeader({
                  title: this.strings.isEn ? 'Gesture Guide' : '手势说明',
                  onBack: () => {
                    this.page = ControlCenterPage.Root;
                  },
                  onHaptic: () => this.onHaptic(),
                })
                Scroll() {
                  ControlCenterGuidePage({
                    activeMode: this.touchMode,
                    hostMac: this.hostMac,
                    darkOverlay: true,
                    onReplayTutorials: () => {
                      this.onDismiss();
                      this.onReplayTutorials();
                    },
                    onHaptic: () => this.onHaptic(),
                  })
                }
                .scrollBar(BarState.Off).align(Alignment.Top)
                .layoutWeight(1)
              }
              .width('100%')
              .layoutWeight(1)
            }
          }
            .width(this.popoverWidth)
            .height(
              this.page === ControlCenterPage.KeyboardShortcuts || this.page === ControlCenterPage.KeyboardMouse
                ? this.popoverMaxHeight
                : undefined,
            )
            .constraintSize({ maxHeight: this.popoverMaxHeight })
            .padding({ left: 12, right: 12, top: 10, bottom: 10 })
          }
        }
        .onClick(() => {
          // Consume taps inside the popover so they do not dismiss via the scrim
        })
      }
      .width('100%')
      .height('100%')
    }
  }
}
