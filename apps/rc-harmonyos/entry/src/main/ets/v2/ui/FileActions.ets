import { DeviceItem } from '../model/Models';
import { windowEnv, WindowEnvStore } from '../state/WindowEnvStore';
import { RcStrings, stringsFor } from './AppStrings';
import {
  DeviceFormIcon,
  HairlineDivider,
  LiquidGlassGroup,
  LiquidGlassSheetContent,
  LiquidIconTile,
  LiquidRowPillButton,
  LiquidSheetButton,
  RcSymbols,
  StatusDot,
} from './DesignSystem';
import { GlassBackdrop } from './GlassBackdrop';
import { MotionParams, SCALE_PRESS_BUTTON } from './Motion';
import { argbToCssRgba, DarkRcPalette, getRcPalette, RcPalette, RcRadii } from './Theme';

const MAX_TRANSFER_TEXT_BYTES: number = 65536;
const CONSENT_TIMEOUT_MS: number = 30000;

export interface FileOfferItem {
  readonly peer: string;
  readonly batch: string;
  readonly count: number;
  readonly textCount: number;
  readonly bytes: number;
  readonly confirm: boolean;
  readonly textPreview?: string;
}

export interface ReceivedTextItem {
  readonly id: string;
  readonly peer: string;
  readonly text: string;
  readonly isLink: boolean;
}

export interface ReceivedFileItem {
  readonly name: string;
  readonly uri: string;
  readonly size?: number;
}

export interface SharedTransferItems {
  readonly text: string | null;
  readonly files: string[];
}

export function utf8ByteLength(str: string): number {
  let bytes = 0;
  for (let i = 0; i < str.length; i++) {
    const code = str.charCodeAt(i);
    if (code < 0x80) {
      bytes += 1;
    } else if (code < 0x800) {
      bytes += 2;
    } else if (code >= 0xd800 && code <= 0xdbff && i + 1 < str.length) {
      const next = str.charCodeAt(i + 1);
      if (next >= 0xdc00 && next <= 0xdfff) {
        bytes += 4;
        i += 1;
      } else {
        bytes += 3;
      }
    } else {
      bytes += 3;
    }
  }
  return bytes;
}

export function validTransferText(text: string): boolean {
  if (text.trim().length === 0) {
    return false;
  }
  return utf8ByteLength(text) <= MAX_TRANSFER_TEXT_BYTES;
}

export function formatFileSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) {
    return '0 B';
  }
  if (bytes < 1024) {
    return `${Math.round(bytes)} B`;
  }
  const kb = bytes / 1024;
  if (kb < 1024) {
    return `${kb.toFixed(kb >= 100 ? 0 : 1)} KB`;
  }
  const mb = kb / 1024;
  if (mb < 1024) {
    return `${mb.toFixed(mb >= 100 ? 0 : 1)} MB`;
  }
  const gb = mb / 1024;
  return `${gb.toFixed(gb >= 100 ? 0 : 2)} GB`;
}

function resolvePeerName(devices: DeviceItem[], peerId: string): string {
  for (let i = 0; i < devices.length; i++) {
    if (devices[i].id === peerId) {
      return devices[i].name;
    }
  }
  return peerId.slice(0, 8);
}

@ComponentV2
struct SmallDismissButton {
  @Param accessibilityLabel: string = '关闭';
  @Param darkOverlay: boolean = false;
  @Event onDismiss: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private pressed: boolean = false;
  private env: WindowEnvStore = windowEnv;

  @Computed
  get palette(): RcPalette {
    return this.darkOverlay ? DarkRcPalette : getRcPalette(this.env.isDark);
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      SymbolGlyph(RcSymbols.CLOSE)
        .fontSize(12)
        .fontColor([this.palette.label2])
        .renderingStrategy(SymbolRenderingStrategy.SINGLE)
    }
    .width(26)
    .height(26)
    .borderRadius(RcRadii.pill)
    .backgroundColor(this.palette.bgField)
    .accessibilityText(this.accessibilityLabel)
    .scale({
      x: this.pressed ? SCALE_PRESS_BUTTON : 1.0,
      y: this.pressed ? SCALE_PRESS_BUTTON : 1.0,
    })
    .animation(MotionParams.liquidPress(this.pressed))
    .onTouch((event: TouchEvent) => {
      if (event.type === TouchType.Down) {
        this.pressed = true;
      } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
        this.pressed = false;
      }
    })
    .onClick(() => {
      this.onHaptic();
      this.onDismiss();
    })
  }
}

@ComponentV2
export struct SendTextDialog {
  @Param targetName: string | null = null;
  @Param darkOverlay: boolean = false;
  @Param backdrop: GlassBackdrop | undefined = undefined;
  @Event onSend: (text: string) => boolean = () => true;
  @Event onDismiss: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private draft: string = '';
  @Local private fieldFocused: boolean = false;
  private env: WindowEnvStore = windowEnv;

  @Monitor('targetName')
  onTargetChanged(): void {
    if (this.targetName !== null) {
      this.draft = '';
      this.fieldFocused = false;
    }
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
  get isValid(): boolean {
    return validTransferText(this.draft);
  }

  @Computed
  get isInvalid(): boolean {
    return this.draft.trim().length > 0 && !this.isValid;
  }

  build() {
    if (this.targetName !== null) {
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
            title: this.strings.textSendTo(this.targetName),
            darkOverlay: this.darkOverlay,
            backdrop: this.backdrop,
            closeAccessibilityText: this.strings.close,
            onDismiss: () => this.onDismiss(),
            onHaptic: () => this.onHaptic(),
          }) {
            TextArea({
              text: this.draft,
              placeholder: this.strings.textInputPlaceholder,
            })
              .fontSize(15)
              .fontColor(this.palette.label)
              .placeholderColor(this.palette.label3)
              .caretColor(this.palette.accent)
              .backgroundColor(this.palette.bgField)
              .borderRadius(14)
              .border({
                width: this.isInvalid || this.fieldFocused ? 1.5 : 0.8,
                color: this.isInvalid
                  ? this.palette.red
                  : (this.fieldFocused ? this.palette.accent : this.palette.separator),
                radius: 14,
              })
              .width('100%')
              .constraintSize({ minHeight: 88, maxHeight: 160 })
              .onFocus(() => {
                this.fieldFocused = true;
              })
              .onBlur(() => {
                this.fieldFocused = false;
              })
              .onChange((val: string) => {
                this.draft = val;
              })

            if (this.isInvalid) {
              Text(this.strings.textInvalid)
                .fontSize(12.5)
                .fontColor(this.palette.redText)
                .width('100%')
                .padding({ left: 4, right: 4 })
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
                  text: this.strings.textSend,
                  primary: true,
                  isEnabled: this.isValid,
                  darkOverlay: this.darkOverlay,
                  onAction: () => {
                    if (this.onSend(this.draft)) {
                      this.draft = '';
                      this.onDismiss();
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
        .padding({ left: 12, right: 12, bottom: this.env.safeBottom + 14 })
      }
      .width('100%')
      .height('100%')
    }
  }
}

@ComponentV2
export struct TextPreviewSheet {
  @Param item: ReceivedTextItem | null = null;
  @Param devices: DeviceItem[] = [];
  @Param darkOverlay: boolean = false;
  @Event onCopy: (item: ReceivedTextItem) => void = () => {};
  @Event onOpenLink: (item: ReceivedTextItem) => void = () => {};
  @Event onDismiss: () => void = () => {};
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

  build() {
    if (this.item !== null) {
      Stack({ alignContent: Alignment.Center }) {
        Column()
          .width('100%')
          .height('100%')
          .backgroundColor(this.darkOverlay ? '#8F000000' : this.palette.sheetBackdrop)
          .onClick(() => {
            this.onDismiss();
          })

        Column({ space: 14 }) {
          Row({ space: 12 }) {
            LiquidIconTile({
              darkOverlay: this.darkOverlay,
              symbol: this.item.isLink ? RcSymbols.WIFI : RcSymbols.CLIPBOARD,
              tint: this.palette.label,
              tileSize: 38,
              cornerRadius: 11,
            })

            Column({ space: 2 }) {
              Text(this.strings.textFrom(resolvePeerName(this.devices, this.item.peer)))
                .fontSize(16.5)
                .fontWeight(FontWeight.Bold)
                .fontColor(this.palette.label)
                .maxLines(1)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
              Text(this.strings.textPreviewTitle)
                .fontSize(12)
                .fontColor(this.palette.label2)
                .maxLines(1)
            }
            .alignItems(HorizontalAlign.Start)
            .layoutWeight(1)

            SmallDismissButton({
              accessibilityLabel: this.strings.close,
              darkOverlay: this.darkOverlay,
              onDismiss: () => this.onDismiss(),
              onHaptic: () => this.onHaptic(),
            })
          }
          .width('100%')
          .alignItems(VerticalAlign.Center)

          Scroll() {
            Text(this.item.text)
              .fontSize(14.5)
              .fontColor(this.palette.label)
              .lineHeight(21)
              .copyOption(CopyOptions.LocalDevice)
              .width('100%')
          }
          .width('100%')
          .constraintSize({ minHeight: 64, maxHeight: 220 })
          .padding(14)
          .borderRadius(14)
          .backgroundColor(this.darkOverlay ? '#22FFFFFF' : this.palette.bgField)
          .border({ width: 0.6, color: this.palette.separator, radius: 14 })

          Row({ space: 10 }) {
            if (this.item.isLink) {
              Column() {
                LiquidSheetButton({
                  text: this.strings.copyBtn,
                  primary: false,
                  darkOverlay: this.darkOverlay,
                  onAction: () => {
                    if (this.item !== null) {
                      this.onCopy(this.item);
                    }
                  },
                  onHaptic: () => this.onHaptic(),
                })
              }
              .layoutWeight(1)

              Column() {
                LiquidSheetButton({
                  text: this.strings.textOpenLink,
                  primary: true,
                  darkOverlay: this.darkOverlay,
                  onAction: () => {
                    if (this.item !== null) {
                      this.onOpenLink(this.item);
                    }
                  },
                  onHaptic: () => this.onHaptic(),
                })
              }
              .layoutWeight(1)
            } else {
              Column() {
                LiquidSheetButton({
                  text: this.strings.close,
                  primary: false,
                  darkOverlay: this.darkOverlay,
                  onAction: () => this.onDismiss(),
                  onHaptic: () => this.onHaptic(),
                })
              }
              .layoutWeight(1)

              Column() {
                LiquidSheetButton({
                  text: this.strings.copyBtn,
                  primary: true,
                  darkOverlay: this.darkOverlay,
                  onAction: () => {
                    if (this.item !== null) {
                      this.onCopy(this.item);
                    }
                  },
                  onHaptic: () => this.onHaptic(),
                })
              }
              .layoutWeight(1)
            }
          }
          .width('100%')
        }
        .width('92%')
        .constraintSize({ maxWidth: 460 })
        .padding(18)
        .borderRadius(24)
        .clip(true)
        .backdropBlur(28)
        .backgroundColor(this.palette.isDark ? '#F51C1D24' : '#FAFFFFFF')
        .border({ width: 1, color: this.palette.rimHi, radius: 24 })
        .shadow({
          radius: 32,
          color: this.palette.isDark ? '#9E000000' : '#3D19243E',
          offsetX: 0,
          offsetY: 12,
        })
        .onClick(() => {
          // Absorb taps inside modal.
        })
      }
      .width('100%')
      .height('100%')
    }
  }
}

@ComponentV2
export struct FileReceiveConsent {
  @Param offer: FileOfferItem | null = null;
  @Param device: DeviceItem | null = null;
  @Param darkOverlay: boolean = false;
  @Event onAccept: (peer: string, offer: FileOfferItem) => void = () => {};
  @Event onDecline: (peer: string, offer: FileOfferItem) => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private progress: number = 1.0;
  private env: WindowEnvStore = windowEnv;
  private timerId: number = -1;
  private startedAt: number = 0;

  @Computed
  get palette(): RcPalette {
    return this.darkOverlay ? DarkRcPalette : getRcPalette(this.env.isDark);
  }

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  @Computed
  get isOpen(): boolean {
    return this.offer !== null && this.device !== null && this.offer.confirm;
  }

  aboutToAppear(): void {
    this.syncCountdown();
  }

  aboutToDisappear(): void {
    this.stopCountdown();
  }

  @Monitor('offer', 'device')
  onOfferChanged(): void {
    this.syncCountdown();
  }

  private stopCountdown(): void {
    if (this.timerId >= 0) {
      clearInterval(this.timerId);
      this.timerId = -1;
    }
  }

  private syncCountdown(): void {
    this.stopCountdown();
    if (!this.isOpen) {
      this.progress = 1.0;
      return;
    }
    this.progress = 1.0;
    this.startedAt = Date.now();
    this.timerId = setInterval(() => {
      if (!this.isOpen || this.offer === null) {
        this.stopCountdown();
        return;
      }
      const elapsed = Date.now() - this.startedAt;
      const frac = Math.max(0, 1 - elapsed / CONSENT_TIMEOUT_MS);
      this.progress = frac;
      if (frac <= 0) {
        const peer = this.offer.peer;
        const currentOffer = this.offer;
        this.stopCountdown();
        this.onDecline(peer, currentOffer);
      }
    }, 100);
  }

  build() {
    if (this.isOpen && this.offer !== null && this.device !== null) {
      Stack({ alignContent: Alignment.Center }) {
        Column()
          .width('100%')
          .height('100%')
          .backgroundColor(this.darkOverlay ? '#8F000000' : this.palette.sheetBackdrop)
          .onClick(() => {
            if (this.offer !== null) {
              this.onDecline(this.offer.peer, this.offer);
            }
          })

        Column({ space: 12 }) {
          Row({ space: 12 }) {
            if (this.offer.textCount > 0 && this.offer.count === this.offer.textCount) {
              LiquidIconTile({
                darkOverlay: this.darkOverlay,
                symbol: RcSymbols.CLIPBOARD,
                tint: this.palette.label,
                tileSize: 40,
                cornerRadius: 11,
              })
            } else {
              DeviceFormIcon({
                darkOverlay: this.darkOverlay,
                form: this.device.form,
                offline: false,
                asking: false,
                remembered: this.device.remembered,
              })
            }

            Column({ space: 2 }) {
              Text(this.offer.textCount > 0 ? this.strings.textFrom(this.device.name) : this.strings.fileReceiveTitle)
                .fontSize(17)
                .fontWeight(FontWeight.Bold)
                .fontColor(this.palette.label)
                .maxLines(2)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
              if (this.offer.count > this.offer.textCount) {
                Text(
                  this.strings.filePendingSummary(
                    this.device.name,
                    this.offer.count,
                    formatFileSize(this.offer.bytes),
                  ),
                )
                  .fontSize(13)
                  .fontColor(this.palette.label2)
                  .maxLines(2)
                  .textOverflow({ overflow: TextOverflow.Ellipsis })
              }
            }
            .alignItems(HorizontalAlign.Start)
            .layoutWeight(1)
          }
          .width('100%')
          .alignItems(VerticalAlign.Center)

          if (this.offer.textPreview !== undefined && this.offer.textPreview.trim().length > 0) {
            Column() {
              Text(this.offer.textPreview)
                .fontSize(14)
                .fontColor(this.palette.label)
                .lineHeight(20)
                .maxLines(4)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
                .width('100%')
            }
            .width('100%')
            .padding({ left: 14, right: 14, top: 11, bottom: 11 })
            .borderRadius(14)
            .backgroundColor(this.darkOverlay ? '#22FFFFFF' : this.palette.bgField)
            .border({ width: 0.6, color: this.palette.separator, radius: 14 })
          }

          Column({ space: 5 }) {
            Stack({ alignContent: Alignment.Start }) {
              Column()
                .width('100%')
                .height(3)
                .borderRadius(RcRadii.pill)
                .backgroundColor(this.palette.separator)
              Column()
                .width(`${Math.round(this.progress * 100)}%`)
                .height(3)
                .borderRadius(RcRadii.pill)
                .backgroundColor(argbToCssRgba(this.palette.accent, 0.72))
            }
            .width('100%')
            .height(3)

            Text(this.strings.fileConfirmCountdown)
              .fontSize(11.5)
              .fontColor(this.palette.label3)
          }
          .alignItems(HorizontalAlign.Start)
          .width('100%')

          Row({ space: 10 }) {
            Column() {
              LiquidSheetButton({
                text: this.strings.cancel,
                primary: false,
                darkOverlay: this.darkOverlay,
                onAction: () => {
                  if (this.offer !== null) {
                    this.onDecline(this.offer.peer, this.offer);
                  }
                },
                onHaptic: () => this.onHaptic(),
              })
            }
            .layoutWeight(1)

            Column() {
              LiquidSheetButton({
                text: this.strings.fileReceive,
                primary: true,
                darkOverlay: this.darkOverlay,
                onAction: () => {
                  if (this.offer !== null) {
                    this.onAccept(this.offer.peer, this.offer);
                  }
                },
                onHaptic: () => this.onHaptic(),
              })
            }
            .layoutWeight(1)
          }
          .width('100%')
        }
        .width('92%')
        .constraintSize({ maxWidth: 440 })
        .padding(18)
        .borderRadius(24)
        .clip(true)
        .backdropBlur(28)
        .backgroundColor(this.palette.isDark ? '#F51C1D24' : '#FAFFFFFF')
        .border({ width: 1, color: this.palette.rimHi, radius: 24 })
        .shadow({
          radius: 32,
          color: this.palette.isDark ? '#9E000000' : '#3D19243E',
          offsetX: 0,
          offsetY: 12,
        })
        .onClick(() => {
          // Absorb taps inside modal.
        })
      }
      .width('100%')
      .height('100%')
    }
  }
}

@ComponentV2
export struct FileShareTarget {
  @Param shared: SharedTransferItems | null = null;
  @Param devices: DeviceItem[] = [];
  @Param localDeviceId: string = '';
  @Param initError: string | null = null;
  @Param darkOverlay: boolean = false;
  @Param backdrop: GlassBackdrop | undefined = undefined;
  @Event onSendText: (deviceId: string, text: string) => void = () => {};
  @Event onSendFiles: (deviceId: string, files: string[]) => void = () => {};
  @Event onTriggerScan: () => void = () => {};
  @Event onDismiss: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private scanning: boolean = true;
  private env: WindowEnvStore = windowEnv;
  private scanTimer: number = -1;

  @Computed
  get palette(): RcPalette {
    return this.darkOverlay ? DarkRcPalette : getRcPalette(this.env.isDark);
  }

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  @Computed
  get isLandscape(): boolean {
    return this.env.windowWidthVp > this.env.windowHeightVp;
  }

  @Computed
  get centeredModal(): boolean {
    return this.isLandscape || this.darkOverlay;
  }

  @Computed
  get ready(): boolean {
    return this.localDeviceId.length > 0;
  }

  @Computed
  get computers(): DeviceItem[] {
    const out: DeviceItem[] = [];
    for (let i = 0; i < this.devices.length; i++) {
      const d = this.devices[i];
      if (d.isOnline && d.form !== 'phone' && d.form !== 'tablet') {
        out.push(d);
      }
    }
    return out;
  }

  aboutToAppear(): void {
    this.restartScanTimer();
  }

  aboutToDisappear(): void {
    this.clearScanTimer();
  }

  @Monitor('shared', 'localDeviceId')
  onSharedChanged(): void {
    if (this.shared !== null) {
      this.scanning = true;
      this.restartScanTimer();
    } else {
      this.clearScanTimer();
    }
  }

  private clearScanTimer(): void {
    if (this.scanTimer >= 0) {
      clearTimeout(this.scanTimer);
      this.scanTimer = -1;
    }
  }

  private restartScanTimer(): void {
    this.clearScanTimer();
    if (this.shared === null || !this.ready || !this.scanning) {
      return;
    }
    this.scanTimer = setTimeout(() => {
      this.scanTimer = -1;
      this.scanning = false;
    }, 1500);
  }

  @Builder
  private buildShareBody(current: SharedTransferItems): void {
    Column({ space: 12 }) {
      if (current.text !== null && current.text.trim().length > 0) {
        Column() {
          Text(current.text)
            .fontSize(13.5)
            .fontColor(this.palette.label)
            .lineHeight(19)
            .maxLines(2)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
            .width('100%')
        }
        .width('100%')
        .padding({ left: 14, right: 14, top: 10, bottom: 10 })
        .borderRadius(14)
        .backgroundColor(this.darkOverlay ? '#22FFFFFF' : this.palette.bgField)
        .border({ width: 0.6, color: this.palette.separator, radius: 14 })
      }

      if (this.computers.length > 0) {
        Text(this.strings.fileChooseDeviceHint)
          .fontSize(12)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.palette.label2)
          .width('100%')
          .padding({ left: 4, right: 4 })
      }

      LiquidGlassGroup({ cornerRadius: 18, darkOverlay: this.darkOverlay }) {
        if (this.computers.length === 0) {
          Stack({ alignContent: Alignment.Center }) {
            if (this.initError !== null) {
              Text(this.strings.initFailedPrefix + this.initError)
                .fontSize(13)
                .fontColor(this.palette.redText)
            } else if (this.scanning) {
              Row({ space: 10 }) {
                StatusDot({ color: this.palette.label2, breathing: true, dotSize: 7 })
                Text(this.strings.scanningLanEmpty)
                  .fontSize(13.5)
                  .fontColor(this.palette.label2)
              }
              .alignItems(VerticalAlign.Center)
            } else {
              Text(this.strings.fileOffline)
                .fontSize(13.5)
                .fontColor(this.palette.label2)
            }
          }
          .width('100%')
          .padding({ left: 16, right: 16, top: 20, bottom: 20 })
        } else {
          Scroll() {
            Column() {
              ForEach(this.computers, (device: DeviceItem, idx: number) => {
                Column() {
                  if (idx > 0) {
                    HairlineDivider({ insetStart: 66, darkOverlay: this.darkOverlay })
                  }
                  Row({ space: 12 }) {
                    DeviceFormIcon({
                      darkOverlay: this.darkOverlay,
                      form: device.form,
                      offline: false,
                      asking: false,
                      remembered: device.remembered,
                    })
                    Column({ space: 2 }) {
                      Text(device.name)
                        .fontSize(15)
                        .fontWeight(600)
                        .fontColor(this.palette.label)
                        .maxLines(1)
                        .textOverflow({ overflow: TextOverflow.Ellipsis })
                      Text(device.shortId)
                        .fontSize(12)
                        .fontColor(this.palette.label2)
                        .maxLines(1)
                        .textOverflow({ overflow: TextOverflow.Ellipsis })
                    }
                    .alignItems(HorizontalAlign.Start)
                    .layoutWeight(1)

                    SymbolGlyph(RcSymbols.CHEVRON_RIGHT)
                      .fontSize(16)
                      .fontColor([this.palette.label3])
                      .renderingStrategy(SymbolRenderingStrategy.SINGLE)
                  }
                  .width('100%')
                  .padding({ left: 14, right: 14, top: 11, bottom: 11 })
                  .alignItems(VerticalAlign.Center)
                  .onClick(() => {
                    this.onHaptic();
                    if (current.text !== null) {
                      this.onSendText(device.id, current.text);
                    } else {
                      this.onSendFiles(device.id, current.files);
                    }
                    this.onDismiss();
                  })
                }
                .width('100%')
              }, (device: DeviceItem) => device.id)
            }
            .width('100%')
          }
          .constraintSize({ maxHeight: this.isLandscape ? 180 : 280 })
          .scrollBar(BarState.Auto)
        }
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
            text: this.strings.fileRefresh,
            primary: true,
            isEnabled: this.ready && !this.scanning,
            busy: this.ready && this.scanning && this.computers.length === 0,
            darkOverlay: this.darkOverlay,
            onAction: () => {
              this.scanning = true;
              this.onTriggerScan();
              this.restartScanTimer();
            },
            onHaptic: () => this.onHaptic(),
          })
        }
        .layoutWeight(1)
      }
      .width('100%')
    }
    .width('100%')
  }

  build() {
    if (this.shared !== null) {
      Stack({ alignContent: this.centeredModal ? Alignment.Center : Alignment.Bottom }) {
        Column()
          .width('100%')
          .height('100%')
          .backgroundColor(this.darkOverlay ? '#8F000000' : this.palette.sheetBackdrop)
          .onClick(() => {
            this.onDismiss();
          })

        if (this.centeredModal) {
          Column({ space: 12 }) {
            Row({ space: 12 }) {
              Text(
                this.shared.text !== null
                  ? this.strings.textChooseTarget
                  : this.strings.fileSendTo(this.shared.files.length),
              )
                .fontSize(18)
                .fontWeight(FontWeight.Bold)
                .fontColor(this.palette.label)
                .maxLines(2)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
                .layoutWeight(1)

              SmallDismissButton({
                accessibilityLabel: this.strings.close,
                darkOverlay: this.darkOverlay,
                onDismiss: () => this.onDismiss(),
                onHaptic: () => this.onHaptic(),
              })
            }
            .width('100%')
            .alignItems(VerticalAlign.Center)

            this.buildShareBody(this.shared)
          }
          .width('92%')
          .constraintSize({ maxWidth: 460 })
          .padding(18)
          .borderRadius(24)
          .clip(true)
          .backdropBlur(28)
          .backgroundColor(this.palette.isDark ? '#F51C1D24' : '#FAFFFFFF')
          .border({ width: 1, color: this.palette.rimHi, radius: 24 })
          .shadow({
            radius: 32,
            color: this.palette.isDark ? '#9E000000' : '#3D19243E',
            offsetX: 0,
            offsetY: 12,
          })
          .onClick(() => {
            // Absorb taps inside modal.
          })
        } else {
          Column() {
            LiquidGlassSheetContent({
              title: this.shared.text !== null
                ? this.strings.textChooseTarget
                : this.strings.fileSendTo(this.shared.files.length),
              darkOverlay: false,
              backdrop: this.backdrop,
              closeAccessibilityText: this.strings.close,
              onDismiss: () => this.onDismiss(),
              onHaptic: () => this.onHaptic(),
            }) {
              this.buildShareBody(this.shared!)
            }
          }
          .width('100%')
          .padding({ left: 12, right: 12, bottom: this.env.safeBottom + 14 })
        }
      }
      .width('100%')
      .height('100%')
    }
  }
}

interface VisiblePendingOffer {
  readonly offer: FileOfferItem;
  readonly device: DeviceItem;
}

@ComponentV2
export struct FilePendingRows {
  @Param devices: DeviceItem[] = [];
  @Param pendingOffers: FileOfferItem[] = [];
  @Param receivingPeers: ReadonlySet<string> = new Set<string>();
  @Param receivedTexts: ReceivedTextItem[] = [];
  @Param lastReceivedFile: ReceivedFileItem | null = null;
  @Param darkOverlay: boolean = false;
  @Event onPreviewText: (item: ReceivedTextItem) => void = () => {};
  @Event onUseText: (item: ReceivedTextItem, open: boolean) => void = () => {};
  @Event onDismissText: (item: ReceivedTextItem) => void = () => {};
  @Event onReceiveFiles: (peer: string, offer: FileOfferItem) => void = () => {};
  @Event onDeclineFiles: (peer: string, offer: FileOfferItem) => void = () => {};
  @Event onOpenFile: (file: ReceivedFileItem) => void = () => {};
  @Event onDismissLastFile: () => void = () => {};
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
  get visiblePending(): VisiblePendingOffer[] {
    const out: VisiblePendingOffer[] = [];
    for (let i = 0; i < this.pendingOffers.length; i++) {
      const offer = this.pendingOffers[i];
      if (offer.confirm || (offer.count === offer.textCount && this.receivingPeers.has(offer.peer))) {
        continue;
      }
      let matched: DeviceItem | null = null;
      for (let j = 0; j < this.devices.length; j++) {
        if (this.devices[j].id === offer.peer && this.devices[j].isOnline) {
          matched = this.devices[j];
          break;
        }
      }
      if (matched !== null) {
        out.push({ offer: offer, device: matched });
      }
    }
    return out;
  }

  @Computed
  get hasAnyRow(): boolean {
    return this.receivedTexts.length > 0 || this.visiblePending.length > 0 || this.lastReceivedFile !== null;
  }

  build() {
    if (this.hasAnyRow) {
      Column({ space: 7 }) {
        Text(this.strings.fileIncomingSection)
          .fontSize(12.5)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.palette.label2)
          .width('100%')
          .padding({ left: 14, right: 14 })

        LiquidGlassGroup({ cornerRadius: RcRadii.card }) {
          ForEach(this.receivedTexts, (item: ReceivedTextItem, idx: number) => {
            Column() {
              if (idx > 0) {
                HairlineDivider({ insetStart: 66, darkOverlay: this.darkOverlay })
              }
              Column({ space: 10 }) {
                Row({ space: 12 }) {
                  LiquidIconTile({
                    symbol: item.isLink ? RcSymbols.WIFI : RcSymbols.CLIPBOARD,
                    tint: this.palette.label,
                    tileSize: 40,
                    cornerRadius: 11,
                  })
                  Column({ space: 2 }) {
                    Text(this.strings.textFrom(resolvePeerName(this.devices, item.peer)))
                      .fontSize(14.5)
                      .fontWeight(600)
                      .fontColor(this.palette.label)
                      .maxLines(1)
                      .textOverflow({ overflow: TextOverflow.Ellipsis })
                    Text(item.text)
                      .fontSize(13.5)
                      .fontColor(this.palette.label2)
                      .lineHeight(18.5)
                      .maxLines(2)
                      .textOverflow({ overflow: TextOverflow.Ellipsis })
                    Text(this.strings.textTapToPreview)
                      .fontSize(11.5)
                      .fontColor(this.palette.label3)
                  }
                  .alignItems(HorizontalAlign.Start)
                  .layoutWeight(1)
                  .onClick(() => {
                    this.onHaptic();
                    this.onPreviewText(item);
                  })

                  SmallDismissButton({
                    accessibilityLabel: this.strings.close,
                    darkOverlay: this.darkOverlay,
                    onDismiss: () => this.onDismissText(item),
                    onHaptic: () => this.onHaptic(),
                  })
                }
                .width('100%')
                .alignItems(VerticalAlign.Top)

                Row({ space: 8 }) {
                  if (item.isLink) {
                    LiquidRowPillButton({
                      text: this.strings.textOpenLink,
                      primary: true,
                      darkOverlay: this.darkOverlay,
                      onAction: () => this.onUseText(item, true),
                      onHaptic: () => this.onHaptic(),
                    })
                    LiquidRowPillButton({
                      text: this.strings.copyBtn,
                      primary: false,
                      darkOverlay: this.darkOverlay,
                      onAction: () => this.onUseText(item, false),
                      onHaptic: () => this.onHaptic(),
                    })
                  } else {
                    LiquidRowPillButton({
                      text: this.strings.copyBtn,
                      primary: true,
                      darkOverlay: this.darkOverlay,
                      onAction: () => this.onUseText(item, false),
                      onHaptic: () => this.onHaptic(),
                    })
                  }
                }
                .width('100%')
                .padding({ left: 52 })
              }
              .width('100%')
              .padding({ left: 14, right: 12, top: 12, bottom: 12 })
            }
            .width('100%')
          }, (item: ReceivedTextItem) => item.id)

          ForEach(this.visiblePending, (entry: VisiblePendingOffer, idx: number) => {
            Column() {
              if (idx > 0 || this.receivedTexts.length > 0) {
                HairlineDivider({ insetStart: 66, darkOverlay: this.darkOverlay })
              }
              Column({ space: 10 }) {
                Row({ space: 12 }) {
                  LiquidIconTile({
                    symbol: RcSymbols.FILE,
                    tint: this.palette.label,
                    tileSize: 40,
                    cornerRadius: 11,
                  })
                  Column({ space: 2 }) {
                    Text(entry.device.name)
                      .fontSize(14.5)
                      .fontWeight(600)
                      .fontColor(this.palette.label)
                      .maxLines(1)
                      .textOverflow({ overflow: TextOverflow.Ellipsis })
                    Text(
                      this.strings.filePendingSummary(
                        entry.device.name,
                        entry.offer.count,
                        formatFileSize(entry.offer.bytes),
                      ),
                    )
                      .fontSize(13)
                      .fontColor(this.palette.label2)
                      .maxLines(2)
                      .textOverflow({ overflow: TextOverflow.Ellipsis })
                  }
                  .alignItems(HorizontalAlign.Start)
                  .layoutWeight(1)

                  SmallDismissButton({
                    accessibilityLabel: this.strings.close,
                    darkOverlay: this.darkOverlay,
                    onDismiss: () => this.onDeclineFiles(entry.offer.peer, entry.offer),
                    onHaptic: () => this.onHaptic(),
                  })
                }
                .width('100%')
                .alignItems(VerticalAlign.Top)

                Row({ space: 8 }) {
                  LiquidRowPillButton({
                    text: this.receivingPeers.has(entry.offer.peer) ? this.strings.fileRunning : this.strings.fileReceive,
                    primary: true,
                    isEnabled: !this.receivingPeers.has(entry.offer.peer),
                    darkOverlay: this.darkOverlay,
                    onAction: () => this.onReceiveFiles(entry.offer.peer, entry.offer),
                    onHaptic: () => this.onHaptic(),
                  })
                }
                .width('100%')
                .padding({ left: 52 })
              }
              .width('100%')
              .padding({ left: 14, right: 12, top: 12, bottom: 12 })
            }
            .width('100%')
          }, (entry: VisiblePendingOffer) =>
            `${entry.offer.peer}_${entry.offer.batch}_${entry.offer.count}_${entry.offer.bytes}_${entry.offer.textCount}`)

          if (this.lastReceivedFile !== null) {
            Column() {
              if (this.receivedTexts.length > 0 || this.visiblePending.length > 0) {
                HairlineDivider({ insetStart: 66, darkOverlay: this.darkOverlay })
              }
              Column({ space: 10 }) {
                Row({ space: 12 }) {
                  LiquidIconTile({
                    symbol: RcSymbols.FILE,
                    tint: this.palette.label,
                    tileSize: 40,
                    cornerRadius: 11,
                  })
                  Column({ space: 2 }) {
                    Text(this.strings.fileComplete)
                      .fontSize(12)
                      .fontColor(this.palette.label2)
                      .maxLines(1)
                    Text(this.strings.fileReceived(this.lastReceivedFile.name))
                      .fontSize(14.5)
                      .fontWeight(600)
                      .fontColor(this.palette.label)
                      .maxLines(2)
                      .textOverflow({ overflow: TextOverflow.Ellipsis })
                  }
                  .alignItems(HorizontalAlign.Start)
                  .layoutWeight(1)

                  SmallDismissButton({
                    accessibilityLabel: this.strings.close,
                    darkOverlay: this.darkOverlay,
                    onDismiss: () => this.onDismissLastFile(),
                    onHaptic: () => this.onHaptic(),
                  })
                }
                .width('100%')
                .alignItems(VerticalAlign.Top)

                Row({ space: 8 }) {
                  LiquidRowPillButton({
                    text: this.lastReceivedFile.name.toLowerCase().endsWith('.hap')
                      ? this.strings.fileInstall
                      : this.strings.fileOpen,
                    primary: true,
                    darkOverlay: this.darkOverlay,
                    onAction: () => {
                      if (this.lastReceivedFile !== null) {
                        this.onOpenFile(this.lastReceivedFile);
                      }
                    },
                    onHaptic: () => this.onHaptic(),
                  })
                }
                .width('100%')
                .padding({ left: 52 })
              }
              .width('100%')
              .padding({ left: 14, right: 12, top: 12, bottom: 12 })
            }
            .width('100%')
          }
        }
      }
      .width('100%')
    }
  }
}

@ComponentV2
export struct IncomingTextBanner {
  @Param item: ReceivedTextItem | null = null;
  @Param devices: DeviceItem[] = [];
  @Param darkOverlay: boolean = false;
  @Event onPreview: (item: ReceivedTextItem) => void = () => {};
  @Event onAction: (item: ReceivedTextItem) => void = () => {};
  @Event onDismiss: (item: ReceivedTextItem) => void = () => {};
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

  build() {
    if (this.item !== null) {
      Row({ space: 10 }) {
        LiquidIconTile({
          darkOverlay: this.darkOverlay,
          symbol: this.item.isLink ? RcSymbols.WIFI : RcSymbols.CLIPBOARD,
          tint: this.palette.label,
          tileSize: 34,
          cornerRadius: 10,
        })

        Column({ space: 1 }) {
          Text(this.strings.textFrom(resolvePeerName(this.devices, this.item.peer)))
            .fontSize(13)
            .fontWeight(600)
            .fontColor(this.palette.label)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
          Text(this.item.text)
            .fontSize(12)
            .fontColor(this.palette.label2)
            .lineHeight(16)
            .maxLines(2)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
        }
        .alignItems(HorizontalAlign.Start)
        .layoutWeight(1)
        .onClick(() => {
          this.onHaptic();
          if (this.item !== null) {
            this.onPreview(this.item);
          }
        })

        LiquidRowPillButton({
          text: this.item.isLink ? this.strings.textOpenLink : this.strings.copyBtn,
          primary: true,
          darkOverlay: this.darkOverlay,
          onAction: () => {
            if (this.item !== null) {
              this.onAction(this.item);
            }
          },
          onHaptic: () => this.onHaptic(),
        })

        SmallDismissButton({
          accessibilityLabel: this.strings.close,
          darkOverlay: this.darkOverlay,
          onDismiss: () => {
            if (this.item !== null) {
              this.onDismiss(this.item);
            }
          },
          onHaptic: () => this.onHaptic(),
        })
      }
      .width('100%')
      .constraintSize({ maxWidth: 440 })
      .padding({ left: 12, right: 10, top: 10, bottom: 10 })
      .alignItems(VerticalAlign.Center)
      .borderRadius(RcRadii.card)
      .clip(true)
      .backdropBlur(24)
      .backgroundColor(this.palette.isDark ? '#F51C1D24' : '#FAFFFFFF')
      .border({ width: 1, color: this.palette.rimHi, radius: RcRadii.card })
      .shadow({
        radius: 20,
        color: this.palette.isDark ? '#9E000000' : '#3D19243E',
        offsetX: 0,
        offsetY: 8,
      })
    }
  }
}
