import { window } from '@kit.ArkUI';
import { getActiveWindow } from '../../entryability/EntryAbility';
import {
  MonitorInfo,
  PhoneDisplaySpec,
  VdisplayPref,
  VDRIVER_FAILED,
  VDRIVER_INSTALLED,
  VDRIVER_INSTALLING,
  vdisplaySpecValid,
} from '../model/Models';
import { windowEnv, WindowEnvStore } from '../state/WindowEnvStore';
import { RcStrings, stringsFor } from './AppStrings';
import {
  HairlineDivider,
  LiquidGlassSheetContent,
  LiquidRowPillButton,
  LiquidSheetButton,
  RcSwitch,
  RcSymbols,
} from './DesignSystem';
import { GlassBackdrop } from './GlassBackdrop';
import { MacNoDisplayHintContent } from './MacHostUi';
import { DarkRcPalette, getRcPalette, RcPalette, RcRadii } from './Theme';

export interface VdisplayResPreset {
  readonly label: string;
  readonly labelEn: string;
  readonly w: number;
  readonly h: number;
}

export const P2ResPresets: Array<VdisplayResPreset> = [
  { label: '720p', labelEn: '720p', w: 1280, h: 720 },
  { label: '1080p', labelEn: '1080p', w: 1920, h: 1080 },
  { label: '2K', labelEn: '2K', w: 2560, h: 1440 },
  { label: '4K', labelEn: '4K', w: 3840, h: 2160 },
  { label: '手机竖', labelEn: 'Phone', w: 1080, h: 2340 },
];

export const P2HzPresets: Array<number> = [60, 90, 120, 144];

@ComponentV2
export struct NoDisplayHintContent {
  @Param vdriverStatus: number = 0;
  @Param vdriverError: string = '';
  @Param hostMac: boolean = false;
  @Param compact: boolean = false;
  @Event onInstallDriver: () => void = () => {};
  @Event onCreateDisplay: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  private env: WindowEnvStore = windowEnv;

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  build() {
    if (this.hostMac) {
      MacNoDisplayHintContent({ compact: this.compact })
    } else {
      Column({ space: this.compact ? 8 : 12 }) {
        SymbolGlyph(RcSymbols.DISPLAY)
          .fontSize(this.compact ? 26 : 34)
          .fontColor(['#CCFFFFFF'])
          .accessibilityLevel('no')

        if (this.vdriverStatus === VDRIVER_INSTALLED) {
          Text(this.strings.vdNoDisplayTitle)
            .fontColor(Color.White)
            .fontSize(this.compact ? 13 : 15)
            .fontWeight(FontWeight.Medium)
            .textAlign(TextAlign.Center)
          LiquidRowPillButton({
            text: this.strings.createVirtualDisplay,
            primary: true,
            darkOverlay: true,
            onAction: () => this.onCreateDisplay(),
            onHaptic: () => this.onHaptic(),
          })
        } else if (this.vdriverStatus === VDRIVER_INSTALLING) {
          LoadingProgress()
            .width(22)
            .height(22)
            .color(Color.White)
          Text(this.strings.vdInstallingDriver)
            .fontColor('#CCFFFFFF')
            .fontSize(this.compact ? 12.5 : 14)
            .textAlign(TextAlign.Center)
        } else if (this.vdriverStatus === VDRIVER_FAILED) {
          Text(this.strings.vdDriverFailed)
            .fontColor('#FFFF8A80')
            .fontSize(this.compact ? 13 : 14.5)
            .fontWeight(FontWeight.Medium)
            .textAlign(TextAlign.Center)
          if (this.vdriverError.length > 0) {
            Text(this.vdriverError)
              .fontColor('#99FFFFFF')
              .fontSize(12)
              .textAlign(TextAlign.Center)
              .maxLines(3)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
          }
          LiquidRowPillButton({
            text: this.strings.retry,
            primary: true,
            darkOverlay: true,
            onAction: () => this.onInstallDriver(),
            onHaptic: () => this.onHaptic(),
          })
        } else {
          Text(this.strings.vdNoDriverTitle)
            .fontColor(Color.White)
            .fontSize(this.compact ? 13 : 15)
            .fontWeight(FontWeight.Medium)
            .textAlign(TextAlign.Center)
          LiquidRowPillButton({
            text: this.strings.vdInstallDriverBtn,
            primary: true,
            darkOverlay: true,
            onAction: () => this.onInstallDriver(),
            onHaptic: () => this.onHaptic(),
          })
        }
      }
      .alignItems(HorizontalAlign.Center)
      .padding({ left: 20, right: 20 })
    }
  }
}

@ComponentV2
struct VdModeSegment {
  @Param label: string = '';
  @Param selected: boolean = false;
  @Param darkOverlay: boolean = false;
  @Event onSelect: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  private env: WindowEnvStore = windowEnv;

  @Computed
  get palette(): RcPalette {
    return this.darkOverlay ? DarkRcPalette : getRcPalette(this.env.isDark);
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      Text(this.label)
        .fontSize(13.5)
        .fontWeight(this.selected ? 600 : FontWeight.Medium)
        .fontColor(this.selected ? this.palette.label : this.palette.label2)
        .maxLines(1)
    }
    .width('100%')
    .height(34)
    .borderRadius(10)
    .backgroundColor(this.selected ? this.palette.segThumb : '#00000000')
    .shadow(
      this.selected
        ? { radius: 4, color: this.palette.segThumbShadow, offsetX: 0, offsetY: 1 }
        : { radius: 0, color: '#00000000', offsetX: 0, offsetY: 0 },
    )
    .onClick(() => {
      this.onHaptic();
      this.onSelect();
    })
  }
}

@ComponentV2
struct VdOptionChip {
  @Param label: string = '';
  @Param selected: boolean = false;
  @Param darkOverlay: boolean = false;
  @Event onSelect: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  private env: WindowEnvStore = windowEnv;

  @Computed
  get palette(): RcPalette {
    return this.darkOverlay ? DarkRcPalette : getRcPalette(this.env.isDark);
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      Text(this.label)
        .fontSize(12.5)
        .fontWeight(this.selected ? 600 : FontWeight.Medium)
        .fontColor(this.selected ? this.palette.onPrimary : this.palette.label)
        .maxLines(1)
    }
    .height(32)
    .padding({ left: 12, right: 12 })
    .borderRadius(RcRadii.chip)
    .backgroundColor(this.selected ? this.palette.accent : this.palette.bgField)
    .onClick(() => {
      this.onHaptic();
      this.onSelect();
    })
  }
}

@ComponentV2
export struct CreateVirtualDisplayOverlay {
  @Param open: boolean = false;
  @Param forNoDisplay: boolean = false;
  @Param pref: VdisplayPref = new VdisplayPref();
  @Param phoneSpec: PhoneDisplaySpec = new PhoneDisplaySpec();
  @Param errorMessage: string | null = null;
  @Param darkOverlay: boolean = false;
  @Param backdrop: GlassBackdrop | undefined = undefined;
  @Event onCreate: (autoMode: boolean, width: number, height: number, hz: number) => void = () => {};
  @Event onDismiss: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private autoMode: boolean = true;
  @Local private widthText: string = '1920';
  @Local private heightText: string = '1080';
  @Local private selectedHz: number = 60;
  private env: WindowEnvStore = windowEnv;
  @Local private overlayHeightVp: number = 0;
  @Local private keyboardHeightVp: number = 0;
  private keyboardWindow: window.Window | undefined = undefined;
  private readonly onKeyboardHeight = (heightPx: number): void => {
    this.keyboardHeightVp = this.getUIContext().px2vp(heightPx);
  };

  aboutToAppear(): void {
    this.syncFromPref();
  }

  @Monitor('open')
  onOpenChange(): void {
    if (this.open) {
      this.syncFromPref();
    }
  }

  private syncFromPref(): void {
    this.autoMode = this.pref.autoMode;
    this.widthText = String(this.pref.customW);
    this.heightText = String(this.pref.customH);
    this.selectedHz = this.pref.customHz;
  }

  @Computed
  get bottomInset(): number {
    // RESIZE already removed part (or all) of the IME; fullscreen NONE removed none.
    const removedHeight = this.env.windowHeightVp - this.overlayHeightVp;
    return Math.max(this.env.safeBottom, this.keyboardHeightVp - Math.max(0, removedHeight));
  }

  @Computed
  get palette(): RcPalette {
    return this.darkOverlay ? DarkRcPalette : getRcPalette(this.env.isDark);
  }

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  @Computed
  get parsedW(): number {
    const n = Number.parseInt(this.widthText.trim(), 10);
    return Number.isFinite(n) ? n : 0;
  }

  @Computed
  get parsedH(): number {
    const n = Number.parseInt(this.heightText.trim(), 10);
    return Number.isFinite(n) ? n : 0;
  }

  @Computed
  get customValid(): boolean {
    return vdisplaySpecValid(this.parsedW, this.parsedH, this.selectedHz);
  }

  @Computed
  get canCreate(): boolean {
    return this.autoMode || this.customValid;
  }

  build() {
    if (this.open) {
      Stack({ alignContent: Alignment.Bottom }) {
        Column()
          .width('100%')
          .height('100%')
          .backgroundColor(this.darkOverlay ? '#8F000000' : this.palette.sheetBackdrop)
          .onClick(() => {
            this.onDismiss();
          })

        Column() {
          LiquidGlassSheetContent({
            title: this.strings.vdModalTitle,
            darkOverlay: this.darkOverlay,
            backdrop: this.backdrop,
            closeAccessibilityText: this.strings.close,
            onDismiss: () => this.onDismiss(),
            onHaptic: () => this.onHaptic(),
          }) {
            // Mode toggle
            Row({ space: 4 }) {
              VdModeSegment({
                label: this.strings.vdModeAuto,
                selected: this.autoMode,
                darkOverlay: this.darkOverlay,
                onSelect: () => {
                  this.autoMode = true;
                },
                onHaptic: () => this.onHaptic(),
              })
                .layoutWeight(1)
              VdModeSegment({
                label: this.strings.vdModeCustom,
                selected: !this.autoMode,
                darkOverlay: this.darkOverlay,
                onSelect: () => {
                  this.autoMode = false;
                },
                onHaptic: () => this.onHaptic(),
              })
                .layoutWeight(1)
            }
            .width('100%')
            .padding(3)
            .borderRadius(12)
            .backgroundColor(this.palette.segTrack)

            if (this.autoMode) {
              Row({ space: 10 }) {
                SymbolGlyph(RcSymbols.DISPLAY)
                  .fontSize(20)
                  .fontColor([this.palette.accent])
                  .renderingStrategy(SymbolRenderingStrategy.SINGLE)
                Column({ space: 2 }) {
                  Text(`${this.phoneSpec.width} × ${this.phoneSpec.height} @ ${this.phoneSpec.hz} Hz`)
                    .fontSize(14.5)
                    .fontWeight(600)
                    .fontColor(this.palette.label)
                  Text(
                    this.strings.isEn
                      ? 'Automatically matches this device resolution and refresh rate'
                      : '自动按本机分辨率与刷新率创建虚拟屏',
                  )
                    .fontSize(12)
                    .fontColor(this.palette.label2)
                }
                .alignItems(HorizontalAlign.Start)
                .layoutWeight(1)
              }
              .width('100%')
              .padding({ left: 14, right: 14, top: 12, bottom: 12 })
              .borderRadius(14)
              .backgroundColor(this.palette.bgField)
            } else {
              Column({ space: 10 }) {
                // Resolution presets
                Scroll() {
                  Row({ space: 8 }) {
                    ForEach(P2ResPresets, (preset: VdisplayResPreset) => {
                      VdOptionChip({
                        label: this.strings.isEn ? preset.labelEn : preset.label,
                        selected: this.parsedW === preset.w && this.parsedH === preset.h,
                        darkOverlay: this.darkOverlay,
                        onSelect: () => {
                          this.widthText = String(preset.w);
                          this.heightText = String(preset.h);
                        },
                        onHaptic: () => this.onHaptic(),
                      })
                    }, (preset: VdisplayResPreset) => `${preset.w}x${preset.h}`)
                  }
                }
                .scrollable(ScrollDirection.Horizontal)
                .scrollBar(BarState.Off)
                .width('100%')

                // Custom W x H inputs
                Row({ space: 8 }) {
                  TextInput({
                    text: this.widthText,
                    placeholder: this.strings.isEn ? 'Width' : '宽',
                  })
                    .type(InputType.Number)
                    .fontSize(14.5)
                    .fontColor(this.palette.label)
                    .placeholderColor(this.palette.label3)
                    .backgroundColor(this.palette.bgField)
                    .borderRadius(12)
                    .height(42)
                    .layoutWeight(1)
                    .onChange((val: string) => {
                      this.widthText = val;
                    })

                  Text('×')
                    .fontSize(15)
                    .fontWeight(FontWeight.Medium)
                    .fontColor(this.palette.label2)

                  TextInput({
                    text: this.heightText,
                    placeholder: this.strings.isEn ? 'Height' : '高',
                  })
                    .type(InputType.Number)
                    .fontSize(14.5)
                    .fontColor(this.palette.label)
                    .placeholderColor(this.palette.label3)
                    .backgroundColor(this.palette.bgField)
                    .borderRadius(12)
                    .height(42)
                    .layoutWeight(1)
                    .onChange((val: string) => {
                      this.heightText = val;
                    })
                }
                .width('100%')
                .alignItems(VerticalAlign.Center)

                // Hz presets
                Row({ space: 8 }) {
                  ForEach(P2HzPresets, (hz: number) => {
                    VdOptionChip({
                      label: `${hz} Hz`,
                      selected: this.selectedHz === hz,
                      darkOverlay: this.darkOverlay,
                      onSelect: () => {
                        this.selectedHz = hz;
                      },
                      onHaptic: () => this.onHaptic(),
                    })
                  }, (hz: number) => String(hz))
                }
                .width('100%')

                if (!this.customValid) {
                  Text(
                    this.strings.isEn
                      ? 'Long side 1280–3840, short side 720–2160, 60–240 Hz'
                      : '长边 1280–3840，短边 720–2160，刷新率 60–240 Hz',
                  )
                    .fontSize(12)
                    .fontColor(this.palette.redText)
                    .width('100%')
                    .padding({ left: 2, right: 2 })
                }
              }
              .width('100%')
            }

            if (this.errorMessage !== null && this.errorMessage.length > 0) {
              Text(this.errorMessage)
                .fontSize(12.5)
                .fontColor(this.palette.redText)
                .width('100%')
                .padding({ left: 2, right: 2 })
            }

            Row({ space: 10 }) {
              Column() {
                LiquidSheetButton({
                  text: this.strings.cancel,
                  primary: false,
                  darkOverlay: this.darkOverlay,
                  onAction: () => this.onDismiss(),
                  onHaptic: () => this.onHaptic(),
                })
              }
              .layoutWeight(1)

              Column() {
                LiquidSheetButton({
                  text: this.strings.vdCreateBtn,
                  primary: true,
                  isEnabled: this.canCreate,
                  darkOverlay: this.darkOverlay,
                  onAction: () => {
                    if (this.autoMode) {
                      this.onCreate(true, this.phoneSpec.width, this.phoneSpec.height, this.phoneSpec.hz);
                    } else if (this.customValid) {
                      const evenW = this.parsedW & ~1;
                      const evenH = this.parsedH & ~1;
                      this.onCreate(false, evenW, evenH, this.selectedHz);
                    }
                  },
                  onHaptic: () => this.onHaptic(),
                })
              }
              .layoutWeight(1)
            }
            .width('100%')
          }
        }
        .width('100%')
        .padding({ left: 12, right: 12, bottom: this.bottomInset + 14 })
      }
      .width('100%')
      .height('100%')
      .onAreaChange((_old: Area, area: Area) => {
        this.overlayHeightVp = Number(area.height);
      })
      .onAppear(() => {
        const win = getActiveWindow();
        if (win !== undefined) {
          win.on('keyboardHeightChange', this.onKeyboardHeight);
          this.keyboardWindow = win;
          this.onKeyboardHeight(win.getWindowAvoidArea(window.AvoidAreaType.TYPE_KEYBOARD).bottomRect.height);
        }
      })
      .onDisAppear(() => {
        this.keyboardWindow?.off('keyboardHeightChange', this.onKeyboardHeight);
        this.keyboardWindow = undefined;
        this.keyboardHeightVp = 0;
      })
    }
  }
}

@ComponentV2
export struct MonitorDpiRow {
  @Param monitor: MonitorInfo | null = null;
  @Param activeDpi: number = 0;
  @Param rememberDpi: boolean = false;
  @Param darkOverlay: boolean = false;
  @Event onSelectDpi: (monitorId: string, dpiPercent: number) => void = () => {};
  @Event onSetRememberDpi: (remember: boolean) => void = () => {};
  @Event onHaptic: () => void = () => {};

  private env: WindowEnvStore = windowEnv;

  @Computed
  get palette(): RcPalette {
    return this.darkOverlay ? DarkRcPalette : getRcPalette(this.env.isDark);
  }

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  @Computed
  get dpiOptions(): Array<number> {
    if (this.monitor === null || this.monitor.dpiSteps.length === 0) {
      return [];
    }
    const out: Array<number> = [0];
    for (let i = 0; i < this.monitor.dpiSteps.length; i++) {
      out.push(this.monitor.dpiSteps[i]);
    }
    return out;
  }

  build() {
    if (this.monitor !== null && this.monitor.id.length > 0 && this.monitor.dpiSteps.length > 0) {
      Column({ space: 8 }) {
        HairlineDivider({ insetStart: 14, insetEnd: 14, darkOverlay: this.darkOverlay })

        Row({ space: 8 }) {
          Text(this.strings.isEn ? 'Display scale' : '当前屏缩放')
            .fontSize(13.5)
            .fontWeight(FontWeight.Medium)
            .fontColor(this.palette.label)
            .layoutWeight(1)

          Text(this.strings.isEn ? 'Remember' : '记住缩放')
            .fontSize(12)
            .fontColor(this.palette.label2)

          RcSwitch({
            checked: this.rememberDpi,
            darkOverlay: this.darkOverlay,
            onCheckedChange: (checked: boolean) => {
              this.onSetRememberDpi(checked);
            },
            onHaptic: () => this.onHaptic(),
          })
        }
        .width('100%')
        .padding({ left: 14, right: 14, top: 4 })
        .alignItems(VerticalAlign.Center)

        Scroll() {
          Row({ space: 8 }) {
            ForEach(this.dpiOptions, (dpi: number) => {
              Stack({ alignContent: Alignment.Center }) {
                Text(dpi === 0 ? (this.strings.isEn ? 'Restore' : '还原') : `${dpi}%`)
                  .fontSize(12.5)
                  .fontWeight(this.activeDpi === dpi ? 600 : FontWeight.Medium)
                  .fontColor(this.activeDpi === dpi ? this.palette.onPrimary : this.palette.label)
                  .maxLines(1)
              }
              .height(32)
              .padding({ left: 12, right: 12 })
              .borderRadius(RcRadii.chip)
              .backgroundColor(this.activeDpi === dpi ? this.palette.accent : this.palette.bgField)
              .onClick(() => {
                this.onHaptic();
                if (this.monitor !== null) {
                  this.onSelectDpi(this.monitor.id, dpi);
                }
              })
            }, (dpi: number) => String(dpi))
          }
          .padding({ left: 14, right: 14 })
        }
        .scrollable(ScrollDirection.Horizontal)
        .scrollBar(BarState.Off)
        .width('100%')
        .padding({ bottom: 10 })
      }
      .width('100%')
    }
  }
}
