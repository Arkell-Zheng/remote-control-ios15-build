import { common } from '@kit.AbilityKit';
import { pasteboard } from '@kit.BasicServicesKit';
import { scanBarcode, scanCore } from '@kit.ScanKit';
import { windowEnv, WindowEnvStore } from '../state/WindowEnvStore';
import { RcStrings, stringsFor } from './AppStrings';
import { LiquidSheetButton, RcSymbols } from './DesignSystem';
import { MotionParams, SCALE_PRESS_BUTTON } from './Motion';
import { extractValidRcCode } from './QrCodeExtract';
import { DarkRcPalette, RcPalette, RcRadii } from './Theme';

enum ScanStatusKind {
  Align = 0,
  Recognized = 1,
  Invalid = 2,
}

@ComponentV2
export struct QrScannerScreen {
  @Param open: boolean = true;
  @Param useInlinePaste: boolean = false;
  @Event onDecodedCode: (code: string) => void = () => {};
  @Event onSwitchToPaste: () => void = () => {};
  @Event onClose: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private statusKind: ScanStatusKind = ScanStatusKind.Align;
  @Local private scanning: boolean = false;
  @Local private manualInput: string = '';
  @Local private closePressed: boolean = false;
  private env: WindowEnvStore = windowEnv;
  private autoLaunched: boolean = false;

  @Computed
  get palette(): RcPalette {
    return DarkRcPalette;
  }

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  @Computed
  get statusText(): string {
    switch (this.statusKind) {
      case ScanStatusKind.Recognized:
        return this.strings.scannerRecognized;
      case ScanStatusKind.Invalid:
        return this.strings.scannerInvalidCode;
      default:
        return this.strings.scannerAlignHint;
    }
  }

  aboutToAppear(): void {
    if (this.open && !this.autoLaunched) {
      this.autoLaunched = true;
      this.startSystemScan();
    }
  }

  @Monitor('open')
  onOpenChanged(): void {
    if (this.open) {
      this.statusKind = ScanStatusKind.Align;
      this.manualInput = '';
      if (!this.autoLaunched) {
        this.autoLaunched = true;
        this.startSystemScan();
      }
    } else {
      this.autoLaunched = false;
      this.scanning = false;
    }
  }

  private async startSystemScan(): Promise<void> {
    if (this.scanning) {
      return;
    }
    this.scanning = true;
    this.statusKind = ScanStatusKind.Align;
    try {
      const hostContext = this.getUIContext().getHostContext() as common.UIAbilityContext | undefined;
      if (hostContext === undefined) {
        this.scanning = false;
        return;
      }
      const options: scanBarcode.ScanOptions = {
        scanTypes: [scanCore.ScanType.QR_CODE],
        enableMultiMode: false,
        enableAlbum: true,
      };
      const result: scanBarcode.ScanResult = await scanBarcode.startScanForResult(hostContext, options);
      const extracted = extractValidRcCode(result.originalValue);
      if (extracted !== null) {
        this.statusKind = ScanStatusKind.Recognized;
        this.onHaptic();
        this.onDecodedCode(extracted);
      } else if (result.originalValue !== undefined && result.originalValue.trim().length > 0) {
        this.statusKind = ScanStatusKind.Invalid;
      }
    } catch {
      // User canceled system scanner or device does not support ScanKit; stay on fallback view.
    } finally {
      this.scanning = false;
    }
  }

  private async pasteFromClipboard(): Promise<void> {
    try {
      const sysBoard = pasteboard.getSystemPasteboard();
      const data = await sysBoard.getData();
      const text = data.getPrimaryText();
      if (text !== undefined && text.trim().length > 0) {
        this.manualInput = text.trim();
        const extracted = extractValidRcCode(this.manualInput);
        if (extracted !== null) {
          this.statusKind = ScanStatusKind.Recognized;
          this.onHaptic();
          this.onDecodedCode(extracted);
        } else {
          this.statusKind = ScanStatusKind.Invalid;
        }
      }
    } catch {
      // Clipboard unavailable or denied.
    }
  }

  private submitManual(): void {
    const extracted = extractValidRcCode(this.manualInput);
    if (extracted !== null) {
      this.statusKind = ScanStatusKind.Recognized;
      this.onHaptic();
      this.onDecodedCode(extracted);
    } else {
      this.statusKind = ScanStatusKind.Invalid;
    }
  }

  build() {
    if (this.open) {
      Column() {
        // Top bar
        Row({ space: 12 }) {
          Text(this.strings.scannerTitle)
            .fontSize(19)
            .fontWeight(FontWeight.Bold)
            .fontColor(this.palette.label)
            .layoutWeight(1)

          Stack({ alignContent: Alignment.Center }) {
            SymbolGlyph(RcSymbols.CLOSE)
              .fontSize(15)
              .fontColor([this.palette.label])
              .renderingStrategy(SymbolRenderingStrategy.SINGLE)
          }
          .width(34)
          .height(34)
          .borderRadius(RcRadii.pill)
          .backgroundColor('#24FFFFFF')
          .accessibilityText(this.strings.close)
          .scale({
            x: this.closePressed ? SCALE_PRESS_BUTTON : 1.0,
            y: this.closePressed ? SCALE_PRESS_BUTTON : 1.0,
          })
          .animation(MotionParams.liquidPress(this.closePressed))
          .onTouch((event: TouchEvent) => {
            if (event.type === TouchType.Down) {
              this.closePressed = true;
            } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
              this.closePressed = false;
            }
          })
          .onClick(() => {
            this.onHaptic();
            this.onClose();
          })
        }
        .width('100%')
        .padding({ left: this.env.safeLeft + 18, right: this.env.safeRight + 18, top: this.env.safeTop + 12, bottom: 12 })
        .alignItems(VerticalAlign.Center)

        // Center scanner card + manual fallback
        Scroll() {
          Column({ space: 18 }) {
            // Reticle hero
            Column({ space: 14 }) {
              Stack({ alignContent: Alignment.Center }) {
                SymbolGlyph(RcSymbols.QR_SCAN)
                  .fontSize(54)
                  .fontColor([
                    this.statusKind === ScanStatusKind.Recognized
                      ? this.palette.green
                      : (this.statusKind === ScanStatusKind.Invalid ? this.palette.red : this.palette.label),
                  ])
                  .renderingStrategy(SymbolRenderingStrategy.SINGLE)
              }
              .width(120)
              .height(120)
              .borderRadius(28)
              .backgroundColor('#1AFFFFFF')
              .border({
                width: 1.5,
                color: this.statusKind === ScanStatusKind.Recognized
                  ? this.palette.green
                  : (this.statusKind === ScanStatusKind.Invalid ? this.palette.red : '#40FFFFFF'),
                radius: 28,
              })

              Text(this.statusText)
                .fontSize(14)
                .fontColor(
                  this.statusKind === ScanStatusKind.Recognized
                    ? this.palette.greenText
                    : (this.statusKind === ScanStatusKind.Invalid ? this.palette.redText : this.palette.label2),
                )
                .textAlign(TextAlign.Center)
                .lineHeight(20)

              LiquidSheetButton({
                text: this.strings.scanHeroTitle,
                primary: true,
                busy: this.scanning,
                darkOverlay: true,
                onAction: () => {
                  this.startSystemScan();
                },
                onHaptic: () => this.onHaptic(),
              })
            }
            .width('100%')
            .padding(20)
            .borderRadius(24)
            .backgroundColor('#14FFFFFF')
            .border({ width: 0.8, color: '#26FFFFFF', radius: 24 })
            .alignItems(HorizontalAlign.Center)

            // Manual paste / input fallback
            Column({ space: 10 }) {
              Text(this.strings.addSheetOr)
                .fontSize(12.5)
                .fontColor(this.palette.label2)
                .width('100%')

              TextInput({
                text: this.manualInput,
                placeholder: this.strings.pastePlaceholder,
              })
                .id('rcQrManualInput')
                .fontSize(14.5)
                .fontColor(this.palette.label)
                .placeholderColor(this.palette.label3)
                .caretColor(this.palette.accent)
                .backgroundColor('#1EFFFFFF')
                .borderRadius(14)
                .border({ width: 0.8, color: '#2EFFFFFF', radius: 14 })
                .height(46)
                .width('100%')
                .onChange((val: string) => {
                  this.manualInput = val;
                  if (this.statusKind === ScanStatusKind.Invalid) {
                    this.statusKind = ScanStatusKind.Align;
                  }
                })
                .onSubmit(() => {
                  this.submitManual();
                })

              Row({ space: 10 }) {
                Column() {
                  PasteButton({
                    icon: PasteIconStyle.LINES,
                    text: PasteDescription.PASTE,
                    buttonType: ButtonType.Normal,
                  })
                    .width('100%')
                    .height(46)
                    .borderRadius(RcRadii.button)
                    .backgroundColor(this.palette.bgField)
                    .fontColor(this.palette.label)
                    .iconColor(this.palette.label)
                    .fontSize(15)
                    .iconSize(16)
                    .onClick((_event: ClickEvent, result: PasteButtonOnClickResult) => {
                      if (result === PasteButtonOnClickResult.SUCCESS) {
                        this.onHaptic();
                        this.pasteFromClipboard();
                      }
                    })
                }
                .layoutWeight(1)

                Column() {
                  LiquidSheetButton({
                    text: this.strings.btnAdd,
                    primary: true,
                    isEnabled: this.manualInput.trim().length > 0,
                    darkOverlay: true,
                    onAction: () => {
                      this.submitManual();
                    },
                    onHaptic: () => this.onHaptic(),
                  })
                }
                .layoutWeight(1)
              }
              .width('100%')
            }
            .width('100%')
            .padding(16)
            .borderRadius(22)
            .backgroundColor('#12FFFFFF')
            .border({ width: 0.8, color: '#20FFFFFF', radius: 22 })

            // Switch to paste sheet link
            LiquidSheetButton({
              text: this.strings.scannerSwitchPaste,
              primary: false,
              darkOverlay: true,
              onAction: () => {
                if (this.useInlinePaste) {
                  this.getUIContext().getFocusController().requestFocus('rcQrManualInput');
                } else {
                  this.onSwitchToPaste();
                }
              },
              onHaptic: () => this.onHaptic(),
            })
          }
          .width('100%')
          .constraintSize({ maxWidth: 440 })
          .padding({ left: 18, right: 18, top: 8, bottom: this.env.safeBottom + 24 })
        }
        .layoutWeight(1)
        .scrollBar(BarState.Off)
      }
      .width('100%')
      .height('100%')
      .backgroundColor('#F20B0D14')
    }
  }
}
