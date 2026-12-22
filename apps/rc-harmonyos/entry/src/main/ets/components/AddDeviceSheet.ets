import { remote } from '../core/Remote';
import { clipboardService, haptics } from '../core/Services';
import {
  LiquidGlassSheetContent,
  LiquidIconTile,
  RcSymbols,
  SheetActionButton,
} from '../theme/DesignSystem';
import { MotionParams, SCALE_PRESS_DEFAULT } from '../theme/Motion';
import { isEnglish, localizeNativeMessage, t } from '../theme/Strings';
import { getPalette, RcPalette } from '../theme/Theme';

@Component
export struct AddDeviceSheet {
  @StorageProp('rcIsDark') isDark: boolean = false;
  @StorageProp('rcSafeBottom') safeBottom: number = 0;
  @StorageProp('rcLangVersion') langVersion: number = 0;

  onDismiss: () => void = () => {};
  onOpenScanner: () => void = () => {};
  onCodeSubmitted: (message: string) => void = () => {};

  @State private codeText: string = '';
  @State private inputFocused: boolean = false;
  @State private submitting: boolean = false;
  @State private errorText: string = '';
  @State private feedbackText: string = '';
  @State private scanHeroPressed: boolean = false;

  private palette(): RcPalette {
    return getPalette(this.isDark);
  }

  private async handlePasteFromClipboard(): Promise<void> {
    this.errorText = '';
    this.feedbackText = '';
    const clip = (await clipboardService.readText()).trim();
    if (clip.length === 0) {
      this.errorText = t('add.pasteEmpty');
      return;
    }
    this.codeText = clip;
    this.feedbackText = isEnglish() ? 'Pasted from clipboard' : '已从剪贴板粘贴';
  }

  private handleSubmit(): void {
    const trimmed = this.codeText.trim();
    if (trimmed.length === 0) {
      this.errorText = t('add.pasteEmpty');
      return;
    }
    this.submitting = true;
    this.errorText = '';
    this.feedbackText = '';
    try {
      const raw = remote.pasteCode(trimmed);
      this.submitting = false;
      let ok = false;
      let rawMessage = '';
      if (raw.length > 0 && raw.trim().startsWith('{')) {
        const parsed: Object = JSON.parse(raw) as Object;
        if (parsed !== null && typeof parsed === 'object' && !Array.isArray(parsed)) {
          const rec = parsed as Record<string, Object>;
          ok = rec['ok'] === true;
          rawMessage = typeof rec['message'] === 'string' ? (rec['message'] as string).trim() : '';
        }
      } else {
        rawMessage = raw.trim();
      }
      if (!ok) {
        this.errorText = rawMessage.length > 0 ? localizeNativeMessage(rawMessage) : t('add.pasteError');
        return;
      }
      haptics.success();
      const msg = rawMessage.length > 0 ? localizeNativeMessage(rawMessage) : t('scanner.recognized');
      this.onCodeSubmitted(msg);
      this.onDismiss();
    } catch {
      this.submitting = false;
      this.errorText = t('add.pasteError');
    }
  }

  build() {
    Column() {
      LiquidGlassSheetContent({
        title: t('add.title'),
        onDismiss: () => {
          this.onDismiss();
        },
      }) {
        Column({ space: 12 }) {
          // Scan QR Hero Card
          Row({ space: 12 }) {
            LiquidIconTile({
              symbol: RcSymbols.QR_SCAN,
              tileSize: 40,
              cornerRadius: 11,
            })

            Column({ space: 2 }) {
              Text(t('add.scanTitle'))
                .fontSize(15)
                .fontWeight(600)
                .letterSpacing(-0.15)
                .fontColor(this.palette().label)
                .maxLines(1)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
                .width('100%')

              Text(t('add.scanSubtitle'))
                .fontSize(12.5)
                .fontWeight(FontWeight.Regular)
                .fontColor(this.palette().label2)
                .maxLines(2)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
                .width('100%')
            }
            .layoutWeight(1)
            .alignItems(HorizontalAlign.Start)

            SymbolGlyph(RcSymbols.CHEVRON_RIGHT)
              .fontSize(18)
              .fontColor([this.palette().label3])
              .renderingStrategy(SymbolRenderingStrategy.SINGLE)
          }
          .width('100%')
          .padding({ left: 14, right: 14, top: 13, bottom: 13 })
          .borderRadius(16)
          .backgroundColor(this.palette().bgField)
          .alignItems(VerticalAlign.Center)
          .scale({
            x: this.scanHeroPressed ? SCALE_PRESS_DEFAULT : 1.0,
            y: this.scanHeroPressed ? SCALE_PRESS_DEFAULT : 1.0,
          })
          .animation(MotionParams.liquidPress(this.scanHeroPressed))
          .onTouch((event: TouchEvent) => {
            if (event.type === TouchType.Down) {
              this.scanHeroPressed = true;
            } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
              this.scanHeroPressed = false;
            }
          })
          .onClick(() => {
            haptics.tap();
            this.onOpenScanner();
          })

          Text(t('add.orPaste'))
            .fontSize(12.5)
            .fontWeight(FontWeight.Medium)
            .fontColor(this.palette().label2)
            .width('100%')
            .padding({ left: 2, top: 2 })

          TextInput({
            text: this.codeText,
            placeholder: t('add.placeholder'),
          })
            .width('100%')
            .height(46)
            .borderRadius(14)
            .backgroundColor(this.palette().bgField)
            .border({
              width: this.inputFocused ? 1.5 : 0,
              color: this.inputFocused ? this.palette().accent : '#00000000',
              radius: 14,
            })
            .padding({ left: 14, right: 14 })
            .fontFamily('monospace')
            .fontSize(14)
            .fontColor(this.palette().label)
            .placeholderColor(this.palette().label3)
            .caretColor(this.palette().accent)
            .enterKeyType(EnterKeyType.Done)
            .onFocus(() => {
              this.inputFocused = true;
            })
            .onBlur(() => {
              this.inputFocused = false;
            })
            .onChange((val: string) => {
              this.codeText = val;
              if (this.errorText.length > 0) {
                this.errorText = '';
              }
            })
            .onSubmit(() => {
              this.handleSubmit();
            })

          if (this.errorText.length > 0) {
            Text(this.errorText)
              .fontSize(12.5)
              .fontWeight(FontWeight.Medium)
              .fontColor(this.palette().redText)
              .width('100%')
              .padding({ left: 2 })
          } else if (this.feedbackText.length > 0) {
            Row({ space: 6 }) {
              SymbolGlyph(RcSymbols.CHECK)
                .fontSize(15)
                .fontColor([this.palette().greenText])
                .renderingStrategy(SymbolRenderingStrategy.SINGLE)
              Text(this.feedbackText)
                .fontSize(12.5)
                .fontWeight(FontWeight.Medium)
                .fontColor(this.palette().greenText)
                .layoutWeight(1)
            }
            .width('100%')
            .padding({ left: 2 })
            .alignItems(VerticalAlign.Center)
          }

          Row({ space: 10 }) {
            Column() {
              SheetActionButton({
                text: t('add.pasteClipboard'),
                primary: false,
                onTap: () => {
                  this.handlePasteFromClipboard();
                },
              })
            }
            .layoutWeight(1)

            Column() {
              SheetActionButton({
                text: t('add.btnAdd'),
                primary: true,
                enabledState: this.codeText.trim().length > 0,
                busy: this.submitting,
                onTap: () => {
                  this.handleSubmit();
                },
              })
            }
            .layoutWeight(1)
          }
          .width('100%')
          .padding({ top: 2 })
        }
        .width('100%')
      }
    }
    .width('100%')
    .padding({
      left: 12,
      right: 12,
      top: 14,
      bottom: Math.max(14, this.safeBottom + 14),
    })
    .alignItems(HorizontalAlign.Center)
  }
}
