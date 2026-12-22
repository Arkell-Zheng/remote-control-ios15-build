import { DeviceInfo } from '../core/Models';
import { haptics } from '../core/Services';
import {
  DeviceFormIcon,
  HairlineDivider,
  RcSymbols,
  SectionCard,
  StatusDot,
} from '../theme/DesignSystem';
import { MotionParams, SCALE_PRESS_PILL } from '../theme/Motion';
import { isEnglish, localizeNativeMessage, t } from '../theme/Strings';
import { getPalette, RC_RADII, RcPalette } from '../theme/Theme';

@Component
struct RowPillButton {
  @StorageProp('rcIsDark') isDark: boolean = false;
  @Prop text: string = '';
  @Prop symbol: Resource | undefined = undefined;
  @Prop primary: boolean = false;
  @Prop enabledState: boolean = true;
  onTap: () => void = () => {};

  @State private pressed: boolean = false;

  private palette(): RcPalette {
    return getPalette(this.isDark);
  }

  build() {
    Row({ space: 4 }) {
      if (this.symbol !== undefined) {
        SymbolGlyph(this.symbol)
          .fontSize(13.5)
          .fontColor([this.primary ? this.palette().onPrimary : this.palette().label])
          .renderingStrategy(SymbolRenderingStrategy.SINGLE)
      }
      Text(this.text)
        .fontSize(12)
        .fontWeight(600)
        .fontColor(this.primary ? this.palette().onPrimary : this.palette().label)
        .maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
    }
    .height(26)
    .padding({ left: 10, right: 10 })
    .alignItems(VerticalAlign.Center)
    .justifyContent(FlexAlign.Center)
    .borderRadius(RC_RADII.pill)
    .clip(true)
    .linearGradient({
      angle: 180,
      colors: this.primary
        ? [
          [this.palette().primaryTop, 0.0],
          [this.palette().primaryBottom, 1.0],
        ]
        : [
          [this.palette().bgField, 0.0],
          [this.palette().bgField, 1.0],
        ],
    })
    .opacity(this.enabledState ? 1.0 : 0.45)
    .scale({
      x: this.pressed && this.enabledState ? SCALE_PRESS_PILL : 1.0,
      y: this.pressed && this.enabledState ? SCALE_PRESS_PILL : 1.0,
    })
    .animation(MotionParams.liquidPress(this.pressed))
    .responseRegion({ x: 0, y: -9, width: '100%', height: 44 })
    .enabled(this.enabledState)
    .onTouch((event: TouchEvent) => {
      if (!this.enabledState) {
        return;
      }
      if (event.type === TouchType.Down) {
        this.pressed = true;
      } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
        this.pressed = false;
      }
    })
    .onClick(() => {
      if (this.enabledState) {
        haptics.tap();
        this.onTap();
      }
    })
  }
}

@Component
export struct DeviceRow {
  @StorageProp('rcIsDark') isDark: boolean = false;
  @StorageProp('rcLangVersion') langVersion: number = 0;

  @Prop @Watch('onDeviceChanged') device: DeviceInfo = {
    id: '',
    name: '',
    form: 'desktop',
    status: 'offline',
    path: '',
    rttMs: 0,
    remembered: false,
    ask: '',
    error: '',
    isOnline: false,
  };
  @Prop isCardLayout: boolean = false;
  @Prop isOfflineSection: boolean = false;

  onConnect: (device: DeviceInfo) => void = () => {};
  onRemember: (device: DeviceInfo) => void = () => {};
  onForget: (device: DeviceInfo) => void = () => {};
  onAgree: (device: DeviceInfo) => void = () => {};
  onRefuse: (device: DeviceInfo) => void = () => {};
  onCancelAsk: (device: DeviceInfo) => void = () => {};
  onRetry: (device: DeviceInfo) => void = () => {};
  onRename: (device: DeviceInfo, alias: string) => void = () => {};
  onSendFiles: (device: DeviceInfo) => void = () => {};
  onSendText: (device: DeviceInfo) => void = () => {};

  @State private menuOpen: boolean = false;
  @State private renaming: boolean = false;
  @State private renameDraft: string = '';
  @State private rowPressed: boolean = false;
  @State private askPulse: number = 0.72;

  private mounted: boolean = false;
  private pulseStartTimer: number = -1;

  aboutToDisappear(): void {
    this.mounted = false;
    this.clearPulseTimer();
  }

  private clearPulseTimer(): void {
    if (this.pulseStartTimer >= 0) {
      clearTimeout(this.pulseStartTimer);
      this.pulseStartTimer = -1;
    }
  }

  private onDeviceChanged(): void {
    this.syncAskPulse();
  }

  private syncAskPulse(): void {
    this.clearPulseTimer();
    if (!this.mounted) {
      return;
    }
    if (this.isAskIn()) {
      this.askPulse = 0.72;
      this.pulseStartTimer = setTimeout(() => {
        this.pulseStartTimer = -1;
        if (!this.mounted || !this.isAskIn()) {
          return;
        }
        try {
          this.getUIContext().animateTo(
            {
              duration: 1450,
              curve: Curve.EaseInOut,
              iterations: -1,
              playMode: PlayMode.Alternate,
            },
            () => {
              this.askPulse = 1.0;
            },
          );
        } catch {
          this.askPulse = 1.0;
        }
      }, 16);
    } else {
      this.askPulse = 0.72;
    }
  }

  private palette(): RcPalette {
    return getPalette(this.isDark);
  }

  private isAskIn(): boolean {
    return this.device.ask === 'in';
  }

  private isAskOut(): boolean {
    return this.device.ask === 'out';
  }

  private isOnline(): boolean {
    return this.device.isOnline || this.device.status === 'online';
  }

  private isOffline(): boolean {
    return !this.isOnline() && this.device.status === 'offline' && !this.isAskIn() && !this.isAskOut();
  }

  private isChecking(): boolean {
    return this.device.status === 'checking' || this.device.status === 'connecting';
  }

  private isUnreachable(): boolean {
    return this.device.status === 'unreachable';
  }

  private isRefused(): boolean {
    return this.device.status === 'refused';
  }

  private canConnect(): boolean {
    return this.isOnline() && !this.isAskIn() && !this.renaming;
  }

  private canSendContent(): boolean {
    const f = this.device.form.toLowerCase();
    return f !== 'phone' && f !== 'tablet';
  }

  private canRememberInMenu(): boolean {
    return !this.device.remembered && this.isOnline() && !this.isAskIn() && !this.isAskOut();
  }

  private canRecheck(): boolean {
    return !this.isAskIn() && !this.isAskOut();
  }

  private canRemove(): boolean {
    return this.device.remembered || !this.isOnline();
  }

  private showStatusDot(): boolean {
    if (this.isAskIn() || this.isAskOut() || this.isChecking() || this.isUnreachable() || this.isRefused()) {
      return true;
    }
    if (this.isOnline()) {
      return true;
    }
    return false;
  }

  private statusDotColor(): string {
    const c = this.palette();
    if (this.isAskIn() || this.isAskOut() || this.isChecking()) {
      return c.warn;
    }
    if (this.isUnreachable() || this.isRefused()) {
      return c.red;
    }
    if (this.isOnline()) {
      if (this.device.path === 'public') {
        return c.warn;
      }
      return c.green;
    }
    return c.label3;
  }

  private statusDotBreathing(): boolean {
    return this.isAskIn() || this.isAskOut() || this.isChecking();
  }

  private statusTextColor(): string {
    const c = this.palette();
    if (this.isAskIn()) {
      return c.warnText;
    }
    if (this.isUnreachable() || this.isRefused()) {
      return c.redText;
    }
    return c.label2;
  }

  private statusLabel(): string {
    if (this.isAskIn()) {
      return t('devices.statusAsking');
    }
    if (this.isAskOut()) {
      return t('devices.statusSentRemember');
    }
    if (this.isChecking()) {
      return t('devices.statusChecking');
    }
    if (this.isRefused()) {
      if (this.device.error.trim().length > 0) {
        return localizeNativeMessage(this.device.error.trim());
      }
      return t('devices.statusRefused');
    }
    if (this.isUnreachable()) {
      if (this.device.error.trim().length > 0) {
        return localizeNativeMessage(this.device.error.trim());
      }
      return t('devices.statusUnreachable');
    }
    if (this.isOnline()) {
      const rttSuffix = this.device.rttMs > 0 ? ` · ${Math.round(this.device.rttMs)} ms` : '';
      const p = this.device.path.toLowerCase();
      if (p === 'lan' || p === 'lan_direct') {
        return `${t('devices.statusLanDirect')}${rttSuffix}`;
      }
      if (p === 'direct' || p === 'p2p') {
        return `${t('devices.statusDirect')}${rttSuffix}`;
      }
      if (p === 'relay' || p === 'public') {
        return `${t('devices.statusRelay')}${rttSuffix}`;
      }
      return `${t('devices.statusLan')}${rttSuffix}`;
    }
    return t('devices.statusOffline');
  }

  private beginRename(): void {
    this.menuOpen = false;
    this.renameDraft = this.device.name;
    this.renaming = true;
  }

  private commitRename(): void {
    if (!this.renaming) {
      return;
    }
    const nextName = this.renameDraft.trim();
    this.renaming = false;
    if (nextName !== this.device.name) {
      this.onRename(this.device, nextName);
    }
  }

  private cancelRename(): void {
    this.renaming = false;
    this.renameDraft = this.device.name;
  }

  @Builder
  private sendTileBuilder(symbol: Resource, label: string, enabled: boolean, action: () => void): void {
    Column({ space: 4 }) {
      SymbolGlyph(symbol)
        .fontSize(21)
        .fontColor([enabled ? this.palette().label : this.palette().label3])
        .renderingStrategy(SymbolRenderingStrategy.SINGLE)
      Text(label)
        .fontSize(13)
        .fontWeight(FontWeight.Medium)
        .fontColor(enabled ? this.palette().label : this.palette().label3)
        .maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
    }
    .layoutWeight(1)
    .padding({ top: 9, bottom: 9, left: 6, right: 6 })
    .borderRadius(12)
    .backgroundColor(this.palette().bgField)
    .alignItems(HorizontalAlign.Center)
    .justifyContent(FlexAlign.Center)
    .opacity(enabled ? 1.0 : 0.45)
    .enabled(enabled)
    .onClick(() => {
      if (!enabled) {
        return;
      }
      haptics.tap();
      this.menuOpen = false;
      action();
    })
  }

  @Builder
  private menuRowBuilder(symbol: Resource, label: string, destructive: boolean, action: () => void): void {
    Row({ space: 11 }) {
      SymbolGlyph(symbol)
        .fontSize(18)
        .fontColor([destructive ? this.palette().redText : this.palette().label])
        .renderingStrategy(SymbolRenderingStrategy.SINGLE)
      Text(label)
        .fontSize(14.5)
        .fontWeight(FontWeight.Medium)
        .fontColor(destructive ? this.palette().redText : this.palette().label)
        .maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .layoutWeight(1)
    }
    .width('100%')
    .height(42)
    .padding({ left: 12, right: 12 })
    .borderRadius(12)
    .alignItems(VerticalAlign.Center)
    .onClick(() => {
      haptics.tap();
      this.menuOpen = false;
      action();
    })
  }

  @Builder
  private moreMenuPopupBuilder(): void {
    Column({ space: 2 }) {
      if (this.canSendContent()) {
        Row({ space: 6 }) {
          this.sendTileBuilder(RcSymbols.FILE, t('files.send'), this.isOnline(), () => {
            this.onSendFiles(this.device);
          })
          this.sendTileBuilder(RcSymbols.CLIPBOARD, t('text.tile'), this.isOnline(), () => {
            this.onSendText(this.device);
          })
        }
        .width('100%')
        .padding({ left: 2, right: 2, top: 2, bottom: 2 })

        Column() {
          HairlineDivider()
        }
        .width('100%')
        .padding({ left: 10, right: 10, top: 4, bottom: 4 })
      }

      this.menuRowBuilder(RcSymbols.CLIPBOARD, t('devices.menuRename'), false, () => {
        this.beginRename();
      })

      if (this.canRememberInMenu()) {
        this.menuRowBuilder(RcSymbols.SHIELD, t('devices.btnRemember'), false, () => {
          this.onRemember(this.device);
        })
      }

      if (this.isAskOut()) {
        this.menuRowBuilder(RcSymbols.CLOSE, isEnglish() ? 'Cancel Request' : '取消请求', false, () => {
          this.onCancelAsk(this.device);
        })
      }

      if (this.canRecheck()) {
        this.menuRowBuilder(RcSymbols.REFRESH, t('devices.menuRecheck'), false, () => {
          this.onRetry(this.device);
        })
      }

      if (this.canRemove()) {
        Column() {
          HairlineDivider()
        }
        .width('100%')
        .padding({ left: 10, right: 10, top: 4, bottom: 4 })

        this.menuRowBuilder(
          RcSymbols.CLOSE,
          this.device.remembered ? t('devices.menuForget') : t('devices.menuRemove'),
          true,
          () => {
            this.onForget(this.device);
          },
        )
      }
    }
    .width(228)
    .padding(6)
    .borderRadius(18)
    .clip(true)
    .linearGradient({
      angle: 180,
      colors: this.isDark
        ? [
          ['#F5252730', 0.0],
          ['#F01B1C23', 1.0],
        ]
        : [
          ['#FCFFFFFF', 0.0],
          ['#F7F7F8FC', 1.0],
        ],
    })
    .border({
      width: 0.9,
      color: this.palette().popBorder,
      radius: 18,
    })
    .shadow({
      radius: 20,
      color: this.isDark ? '#70000000' : '#2619233A',
      offsetX: 0,
      offsetY: 8,
    })
  }

  @Builder
  private inlineRenameBuilder(): void {
    Row({ space: 4 }) {
      TextInput({ text: this.renameDraft })
        .layoutWeight(1)
        .height(28)
        .borderRadius(8)
        .backgroundColor(this.palette().bgField)
        .border({
          width: 1.2,
          color: this.palette().label3,
          radius: 8,
        })
        .padding({ left: 7, right: 7, top: 0, bottom: 0 })
        .fontSize(15)
        .fontWeight(600)
        .fontColor(this.palette().label)
        .caretColor(this.palette().accent)
        .defaultFocus(true)
        .enterKeyType(EnterKeyType.Done)
        .onChange((val: string) => {
          this.renameDraft = val.replace(/\n/g, '');
        })
        .onSubmit(() => {
          this.commitRename();
        })
        .onBlur(() => {
          this.commitRename();
        })

      Stack({ alignContent: Alignment.Center }) {
        SymbolGlyph(RcSymbols.CLOSE)
          .fontSize(14)
          .fontColor([this.palette().label2])
          .renderingStrategy(SymbolRenderingStrategy.SINGLE)
      }
      .width(26)
      .height(26)
      .borderRadius(13)
      .backgroundColor(this.palette().bgField)
      .accessibilityText(t('common.cancel'))
      .onClick(() => {
        haptics.tap();
        this.cancelRename();
      })
    }
    .width('100%')
    .alignItems(VerticalAlign.Center)
  }

  @Builder
  private moreButtonBuilder(): void {
    Stack({ alignContent: Alignment.Center }) {
      Row({ space: 3 }) {
        Circle({ width: 3.2, height: 3.2 })
          .fill(this.palette().label2)
        Circle({ width: 3.2, height: 3.2 })
          .fill(this.palette().label2)
        Circle({ width: 3.2, height: 3.2 })
          .fill(this.palette().label2)
      }
      .alignItems(VerticalAlign.Center)
    }
    .width(32)
    .height(32)
    .borderRadius(16)
    .backgroundColor(this.menuOpen ? this.palette().bgField : '#00000000')
    .responseRegion({ x: -6, y: -6, width: 44, height: 44 })
    .accessibilityText(t('capsule.more'))
    .onClick(() => {
      haptics.tap();
      this.menuOpen = !this.menuOpen;
    })
    .bindPopup(this.menuOpen, {
      builder: this.moreMenuPopupBuilder,
      placement: Placement.BottomRight,
      enableArrow: false,
      popupColor: '#00000000',
      mask: false,
      autoCancel: true,
      onStateChange: (e) => {
        if (!e.isVisible) {
          this.menuOpen = false;
        }
      },
    })
  }

  @Builder
  private rightControlsBuilder(): void {
    Row({ space: 4 }) {
      if (this.isAskIn()) {
        Row({ space: 6 }) {
          RowPillButton({
            text: t('devices.btnRefuse'),
            primary: false,
            onTap: () => {
              this.onRefuse(this.device);
            },
          })
          RowPillButton({
            text: t('devices.btnAgree'),
            primary: true,
            onTap: () => {
              this.onAgree(this.device);
            },
          })
        }
        .alignItems(VerticalAlign.Center)
      } else if (this.isAskOut()) {
        RowPillButton({
          text: t('common.cancel'),
          primary: false,
          onTap: () => {
            this.onCancelAsk(this.device);
          },
        })
      } else if (this.isUnreachable() || this.isRefused()) {
        RowPillButton({
          text: t('common.retry'),
          symbol: RcSymbols.REFRESH,
          primary: false,
          onTap: () => {
            this.onRetry(this.device);
          },
        })
      } else if (!this.device.remembered && this.isOnline()) {
        RowPillButton({
          text: t('devices.btnRemember'),
          primary: false,
          onTap: () => {
            this.onRemember(this.device);
          },
        })
      }

      if (!this.isAskIn()) {
        this.moreButtonBuilder()
      }
    }
    .alignItems(VerticalAlign.Center)
  }

  @Builder
  private rowInnerBuilder(): void {
    Stack({ alignContent: Alignment.Start }) {
      if (this.isAskIn()) {
        Row()
          .width('100%')
          .height('100%')
          .linearGradient({
            angle: 90,
            colors: [
              [this.palette().askGradA, 0.0],
              [this.palette().askGradB, 0.55],
              [this.palette().askGradC, 1.0],
            ],
          })
          .opacity(this.askPulse)
          .hitTestBehavior(HitTestMode.None)

        Column() {
          Row()
            .width(3)
            .layoutWeight(1)
            .borderRadius(2)
            .backgroundColor(this.palette().warn)
            .opacity(this.askPulse)
        }
        .height('100%')
        .padding({ top: 10, bottom: 10 })
        .hitTestBehavior(HitTestMode.None)
      }

      Row({ space: 13 }) {
        DeviceFormIcon({
          form: this.device.form,
          offline: this.isOffline(),
          asking: this.isAskIn(),
          remembered: this.device.remembered,
        })

        Column({ space: 2 }) {
          if (this.renaming) {
            this.inlineRenameBuilder()
          } else {
            Text(this.device.name.length > 0 ? this.device.name : this.device.id)
              .fontSize(15.5)
              .fontWeight(600)
              .letterSpacing(-0.15)
              .fontColor(this.isOffline() ? this.palette().label2 : this.palette().label)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
              .width('100%')
          }

          Row({ space: 6 }) {
            if (this.showStatusDot()) {
              StatusDot({
                color: this.statusDotColor(),
                breathing: this.statusDotBreathing(),
                dotSize: 7,
              })
            }
            Text(this.statusLabel())
              .fontSize(12.5)
              .fontWeight(FontWeight.Regular)
              .fontColor(this.statusTextColor())
              .maxLines(this.isRefused() && this.device.error.length > 0 ? 2 : 1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
              .layoutWeight(1)
          }
          .width('100%')
          .alignItems(VerticalAlign.Center)
        }
        .layoutWeight(1)
        .alignItems(HorizontalAlign.Start)

        if (!this.renaming) {
          this.rightControlsBuilder()
        }
      }
      .width('100%')
      .constraintSize({ minHeight: 64 })
      .padding({ left: 15, right: 12, top: 10, bottom: 10 })
      .alignItems(VerticalAlign.Center)
    }
    .width('100%')
    .backgroundColor(this.rowPressed && this.canConnect() ? this.palette().accentTint : '#00000000')
    .onAppear(() => {
      this.mounted = true;
      this.syncAskPulse();
    })
    .onTouch((event: TouchEvent) => {
      if (!this.canConnect()) {
        return;
      }
      if (event.type === TouchType.Down) {
        this.rowPressed = true;
      } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
        this.rowPressed = false;
      }
    })
    .onClick(() => {
      if (this.canConnect()) {
        haptics.tap();
        this.onConnect(this.device);
      }
    })
  }

  build() {
    if (this.isCardLayout) {
      Column() {
        SectionCard({
          cornerRadius: 20,
          muted: this.isOfflineSection,
        }) {
          this.rowInnerBuilder()
        }
      }
      .width('100%')
    } else {
      this.rowInnerBuilder()
    }
  }
}
