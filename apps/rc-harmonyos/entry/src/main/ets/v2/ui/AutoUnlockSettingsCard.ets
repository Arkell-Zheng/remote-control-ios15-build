import { DeviceItem, UnlockVaultMeta } from '../model/Models';
import { windowEnv, WindowEnvStore } from '../state/WindowEnvStore';
import { RcStrings, stringsFor } from './AppStrings';
import {
  HairlineDivider,
  LiquidGlassSheetContent,
  LiquidRowPillButton,
  PillButtonStyle,
  RcSwitch,
  RcSymbols,
} from './DesignSystem';
import { GlassBackdrop } from './GlassBackdrop';
import { DarkRcPalette, getRcPalette, RcPalette } from './Theme';

@ComponentV2
export struct AutoUnlockExpandedContent {
  @Param devices: DeviceItem[] = [];
  @Param vaultMeta: ReadonlyMap<string, UnlockVaultMeta> = new Map<string, UnlockVaultMeta>();
  @Param darkOverlay: boolean = false;
  @Event onSelectDevice: (device: DeviceItem) => void = () => {};
  @Event onSetAuto: (hostId: string, auto: boolean) => void = () => {};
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
  get eligibleComputers(): DeviceItem[] {
    const out: DeviceItem[] = [];
    for (let i = 0; i < this.devices.length; i++) {
      const d = this.devices[i];
      if (d.remembered && d.form !== 'phone' && d.form !== 'tablet') {
        out.push(d);
      }
    }
    return out;
  }

  private subtitleFor(meta: UnlockVaultMeta | undefined): string {
    const isEn = this.strings.isEn;
    if (meta === undefined) {
      return isEn ? 'Not configured' : '未配置';
    }
    const kind = meta.isPin ? 'PIN' : (isEn ? 'Password' : '密码');
    const mode = meta.auto
      ? (isEn ? 'Auto on connect' : '自动解锁')
      : (isEn ? 'Manual only' : '仅手动');
    return `${kind} · ${mode}`;
  }

  build() {
    Column() {
      if (this.eligibleComputers.length === 0) {
        Text(
          this.strings.isEn
            ? 'No paired computers'
            : '暂无已配对电脑',
        )
          .fontSize(12.5)
          .fontColor(this.palette.label2)
          .textAlign(TextAlign.Center)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .width('100%')
          .padding({ left: 16, right: 16, top: 18, bottom: 18 })
      } else {
        ForEach(this.eligibleComputers, (device: DeviceItem, idx: number) => {
          Column() {
            if (idx > 0) {
              HairlineDivider({ insetStart: 16, darkOverlay: this.darkOverlay })
            }
            Row({ space: 12 }) {
              Column({ space: 3 }) {
                Text(device.name)
                  .fontSize(14.5)
                  .fontWeight(FontWeight.Medium)
                  .fontColor(this.palette.label)
                  .maxLines(1)
                  .textOverflow({ overflow: TextOverflow.Ellipsis })
                Text(this.subtitleFor(this.vaultMeta.get(device.id)))
                  .fontSize(12.5)
                  .fontColor(this.palette.label2)
                  .maxLines(1)
                  .textOverflow({ overflow: TextOverflow.Ellipsis })
              }
              .alignItems(HorizontalAlign.Start)
              .layoutWeight(1)

              if (this.vaultMeta.get(device.id) !== undefined) {
                RcSwitch({
                  checked: this.vaultMeta.get(device.id)!.auto,
                  darkOverlay: this.darkOverlay,
                  onCheckedChange: (checked: boolean) => {
                    this.onSetAuto(device.id, checked);
                  },
                  onHaptic: () => this.onHaptic(),
                })
              } else {
                SymbolGlyph(RcSymbols.CHEVRON_RIGHT)
                  .fontSize(18)
                  .fontColor([this.palette.label3])
                  .renderingStrategy(SymbolRenderingStrategy.SINGLE)
              }
            }
            .width('100%')
            .constraintSize({ minHeight: 56 })
            .padding({ left: 16, right: 16, top: 10, bottom: 10 })
            .alignItems(VerticalAlign.Center)
            .onClick(() => {
              this.onHaptic();
              this.onSelectDevice(device);
            })
          }
          .width('100%')
        }, (device: DeviceItem) => device.id)
      }
    }
    .width('100%')
  }
}

@ComponentV2
export struct AutoUnlockCredentialSheet {
  @Param device: DeviceItem | null = null;
  @Param existingMeta: UnlockVaultMeta | null = null;
  @Param darkOverlay: boolean = false;
  @Param backdrop: GlassBackdrop | undefined = undefined;
  @Event onSave: (hostId: string, secret: string, isPin: boolean, auto: boolean) => boolean | Promise<boolean> = () => true;
  @Event onClear: (hostId: string) => void = () => {};
  @Event onDismiss: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private isPin: boolean = true;
  @Local private autoUnlock: boolean = true;
  @Local private secretInput: string = '';
  @Local private saving: boolean = false;
  @Local private saveError: string = '';
  private env: WindowEnvStore = windowEnv;

  aboutToAppear(): void {
    this.syncFromMeta();
  }

  @Monitor('device', 'existingMeta')
  onTargetChanged(): void {
    this.syncFromMeta();
  }

  private syncFromMeta(): void {
    if (this.existingMeta !== null) {
      this.isPin = this.existingMeta.isPin;
      this.autoUnlock = this.existingMeta.auto;
    } else {
      this.isPin = true;
      this.autoUnlock = true;
    }
    this.secretInput = '';
    this.saving = false;
    this.saveError = '';
  }

  @Computed
  get palette(): RcPalette {
    return this.darkOverlay ? DarkRcPalette : getRcPalette(this.env.isDark);
  }

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  private async handleSave(): Promise<void> {
    if (this.device === null || this.secretInput.length === 0 || this.saving) {
      return;
    }
    this.saving = true;
    this.saveError = '';
    try {
      const ok = await Promise.resolve(
        this.onSave(this.device.id, this.secretInput, this.isPin, this.autoUnlock),
      );
      if (ok) {
        this.secretInput = '';
        this.onDismiss();
      } else {
        this.saveError = this.strings.unlockCredSaveFailed;
      }
    } catch {
      this.saveError = this.strings.unlockCredSaveFailed;
    } finally {
      this.saving = false;
    }
  }

  @Builder
  private buildSegment(label: string, selected: boolean, onSelect: () => void): void {
    Stack({ alignContent: Alignment.Center }) {
      Text(label)
        .fontSize(13.5)
        .fontWeight(selected ? 600 : FontWeight.Medium)
        .fontColor(selected ? this.palette.label : this.palette.label2)
        .maxLines(1)
    }
    .layoutWeight(1)
    .height(34)
    .borderRadius(10)
    .backgroundColor(selected ? this.palette.segThumb : '#00000000')
    .shadow(
      selected
        ? { radius: 4, color: this.palette.segThumbShadow, offsetX: 0, offsetY: 1 }
        : { radius: 0, color: '#00000000', offsetX: 0, offsetY: 0 },
    )
    .onClick(() => {
      this.onHaptic();
      onSelect();
    })
  }

  build() {
    if (this.device !== null) {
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
            title: this.device.name,
            darkOverlay: this.darkOverlay,
            backdrop: this.backdrop,
            closeAccessibilityText: this.strings.close,
            onDismiss: () => this.onDismiss(),
            onHaptic: () => this.onHaptic(),
          }) {
            // PIN / Password toggle
            Row({ space: 4 }) {
              this.buildSegment('PIN', this.isPin, () => {
                this.isPin = true;
              })
              this.buildSegment(this.strings.isEn ? 'Password' : '密码', !this.isPin, () => {
                this.isPin = false;
              })
            }
            .width('100%')
            .padding(3)
            .borderRadius(12)
            .backgroundColor(this.palette.segTrack)

            // Credential input
            TextInput({
              text: this.secretInput,
              placeholder: this.isPin
                ? (this.strings.isEn ? 'Enter Windows Hello PIN' : '输入 Windows Hello PIN')
                : (this.strings.isEn ? 'Enter Windows password' : '输入 Windows 登录密码'),
            })
              .type(this.isPin ? InputType.NUMBER_PASSWORD : InputType.Password)
              .showPasswordIcon(true)
              .fontSize(14.5)
              .fontColor(this.palette.label)
              .placeholderColor(this.palette.label3)
              .caretColor(this.palette.accent)
              .backgroundColor(this.palette.bgField)
              .borderRadius(12)
              .border({
                width: 0.75,
                color: this.palette.chipBorder,
                radius: 12,
              })
              .height(46)
              .width('100%')
              .onChange((val: string) => {
                this.secretInput = val.replace(/\n/g, '');
                if (this.saveError.length > 0) {
                  this.saveError = '';
                }
              })

            if (this.saveError.length > 0) {
              Text(this.saveError)
                .fontSize(12)
                .fontColor(this.palette.redText)
                .width('100%')
            }

            // Auto-unlock switch row
            Row({ space: 12 }) {
              Text(this.strings.isEn ? 'Auto-unlock on connect' : '连入时自动解锁')
                .fontSize(14.5)
                .fontWeight(FontWeight.Medium)
                .fontColor(this.palette.label)
                .maxLines(1)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
                .layoutWeight(1)
              RcSwitch({
                checked: this.autoUnlock,
                darkOverlay: this.darkOverlay,
                onCheckedChange: (checked: boolean) => {
                  this.autoUnlock = checked;
                },
                onHaptic: () => this.onHaptic(),
              })
            }
            .width('100%')
            .constraintSize({ minHeight: 40 })
            .alignItems(VerticalAlign.Center)

            // Action buttons (Clear on left when existing, Save on right)
            Row({ space: 10 }) {
              if (this.existingMeta !== null) {
                LiquidRowPillButton({
                  text: this.strings.isEn ? 'Clear' : '清除',
                  pillStyle: PillButtonStyle.Danger,
                  darkOverlay: this.darkOverlay,
                  onAction: () => {
                    if (this.device !== null) {
                      this.onClear(this.device.id);
                    }
                    this.onDismiss();
                  },
                  onHaptic: () => this.onHaptic(),
                })
              }
              Blank()
              LiquidRowPillButton({
                text: this.strings.isEn ? 'Save' : '保存',
                pillStyle: PillButtonStyle.Primary,
                isEnabled: this.secretInput.length > 0 && !this.saving,
                darkOverlay: this.darkOverlay,
                onAction: () => {
                  this.handleSave();
                },
                onHaptic: () => this.onHaptic(),
              })
            }
            .width('100%')
            .alignItems(VerticalAlign.Center)

            // HUKS security footnote (below buttons)
            Text(
              this.strings.isEn
                ? 'Encrypted locally in HUKS. Never uploaded.'
                : '仅经 HUKS 本地加密存储，绝不上传。',
            )
              .fontSize(11.5)
              .fontColor(this.palette.label3)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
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
