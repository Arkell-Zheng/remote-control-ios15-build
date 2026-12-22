import { ReleaseNotesPayload } from '../update/ReleaseNotesStore';
import { windowEnv, WindowEnvStore } from '../state/WindowEnvStore';
import { RcStrings, stringsFor } from './AppStrings';
import { HairlineDivider, RcSymbols } from './DesignSystem';
import { MotionParams, SCALE_PRESS_BUTTON } from './Motion';
import { DarkRcPalette, getRcPalette, RcPalette, RcRadii } from './Theme';

@ComponentV2
export struct ReleaseNotesOverlay {
  @Param payload: ReleaseNotesPayload | null = null;
  @Param darkOverlay: boolean = false;
  @Event onDismiss: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private closePressed: boolean = false;
  private env: WindowEnvStore = windowEnv;

  @Computed
  get palette(): RcPalette {
    return this.darkOverlay ? DarkRcPalette : getRcPalette(this.env.isDark);
  }

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  private headerTitle(p: ReleaseNotesPayload): string {
    if (this.strings.isEn) {
      return p.isPostUpdate ? `Updated to v${p.version}` : `What's in v${p.version}`;
    }
    return p.isPostUpdate ? `已更新至 v${p.version}` : `v${p.version} 更新内容`;
  }

  build() {
    if (this.payload !== null) {
      Stack({ alignContent: Alignment.Center }) {
        // Scrim
        Column()
          .width('100%')
          .height('100%')
          .backgroundColor(this.darkOverlay ? '#8F000000' : this.palette.sheetBackdrop)
          .onClick(() => {
            this.onDismiss();
          })

        // Centered frosted card
        Column({ space: 12 }) {
          Row({ space: 12 }) {
            Text(this.headerTitle(this.payload))
              .fontSize(17)
              .fontWeight(FontWeight.Bold)
              .fontColor(this.palette.label)
              .letterSpacing(-0.2)
              .maxLines(2)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
              .layoutWeight(1)

            Stack({ alignContent: Alignment.Center }) {
              SymbolGlyph(RcSymbols.CLOSE)
                .fontSize(14)
                .fontColor([this.palette.label2])
                .renderingStrategy(SymbolRenderingStrategy.SINGLE)
            }
            .width(30)
            .height(30)
            .borderRadius(RcRadii.pill)
            .backgroundColor(this.palette.bgField)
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
              this.onDismiss();
            })
          }
          .width('100%')
          .alignItems(VerticalAlign.Center)

          HairlineDivider({ darkOverlay: this.darkOverlay })

          Scroll() {
            Column({ space: 8 }) {
              ForEach(this.payload.items, (item: string, idx: number) => {
                Row({ space: 8 }) {
                  Text('•')
                    .fontSize(14)
                    .fontWeight(FontWeight.Bold)
                    .fontColor(this.palette.accent)
                    .lineHeight(20)
                  Text(item)
                    .fontSize(14)
                    .fontColor(this.palette.label)
                    .lineHeight(20)
                    .layoutWeight(1)
                }
                .width('100%')
                .alignItems(VerticalAlign.Top)
              }, (item: string, idx: number) => `${idx}_${item}`)
            }
            .width('100%')
          }
          .constraintSize({ maxHeight: 280 })
          .scrollBar(BarState.Auto)
        }
        .width('90%')
        .constraintSize({ maxWidth: 352 })
        .padding({ left: 18, right: 18, top: 16, bottom: 18 })
        .borderRadius(RcRadii.card)
        .clip(true)
        .backdropBlur(28)
        .backgroundColor(this.palette.sheetBg)
        .border({
          width: 0.8,
          color: this.palette.rimHi,
          radius: RcRadii.card,
        })
        .shadow({
          radius: 32,
          color: '#5A000000',
          offsetX: 0,
          offsetY: 12,
        })
        .onClick(() => {
          // Absorb taps inside card surface.
        })
      }
      .width('100%')
      .height('100%')
    }
  }
}
