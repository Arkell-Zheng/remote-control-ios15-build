import { common, Want } from '@kit.AbilityKit';
import { pasteboard } from '@kit.BasicServicesKit';
import { DeviceItem, OwnRelay } from '../model/Models';
import { rcAppStore, RcAppStore } from '../state/RcAppStore';
import { windowEnv, WindowEnvStore } from '../state/WindowEnvStore';
import { ReleaseNotesPayload } from '../update/ReleaseNotesStore';
import { RcStrings, stringsFor } from './AppStrings';
import {
  AmbientWallpaperBackground,
  DeviceFormIcon,
  GearIcon,
  HairlineDivider,
  LiquidGlassGroup,
  LiquidGlassSheetContent,
  LiquidIconTile,
  LiquidNavCircleButton,
  LiquidRowPillButton,
  LiquidSheetButton,
  RcMediaIcons,
  RcSymbols,
  SectionHeader,
  StatusBadge,
  StatusDot,
} from './DesignSystem';
import {
  FileOfferItem,
  FilePendingRows,
  FileReceiveConsent,
  FileShareTarget,
  IncomingTextBanner,
  ReceivedFileItem,
  ReceivedTextItem,
  SendTextDialog,
  TextPreviewSheet,
} from './FileActions';
import { createGlassBackdrop, GlassBackdrop } from './GlassBackdrop';
import { MotionParams, SCALE_PRESS_BUTTON } from './Motion';
import { ControlCenterGuidePage, OnboardingStore } from './OnboardingGuide';
import { QrScannerScreen } from './QrScannerScreen';
import { ReleaseNotesOverlay } from './ReleaseNotesOverlay';
import { argbToCssRgba, getRcPalette, RcPalette, RcRadii } from './Theme';

const NOOP_OPEN_LINK: (item: ReceivedTextItem) => void = (_item: ReceivedTextItem): void => {};

function isComputerForm(form: string): boolean {
  const lower = form.toLowerCase();
  return lower !== 'phone' && lower !== 'tablet';
}

function resolveStatusDotColor(device: DeviceItem, p: RcPalette): string {
  if (device.ask === 'in') {
    return p.warn;
  }
  if (device.ask === 'out') {
    return p.warn;
  }
  switch (device.status) {
    case 'online':
      return device.path === 'relay' ? p.warn : p.green;
    case 'checking':
      return p.label2;
    case 'unreachable':
    case 'refused':
      return p.red;
    default:
      return p.label3;
  }
}

function resolveStatusTextColor(device: DeviceItem, p: RcPalette): string {
  if (device.ask === 'in') {
    return p.warnText;
  }
  if (device.status === 'unreachable' || device.status === 'refused') {
    return p.redText;
  }
  return p.label2;
}

function resolveStatusText(device: DeviceItem, s: RcStrings): string {
  if (device.ask === 'in') {
    return s.statusAsking;
  }
  if (device.ask === 'out') {
    return s.statusSentRemember;
  }
  if (device.status === 'checking') {
    return s.statusChecking;
  }
  if (device.status === 'unreachable') {
    return device.error.length > 0 ? s.localizeNativeMessage(device.error) : s.statusUnreachable;
  }
  if (device.status === 'refused') {
    return device.error.length > 0 ? s.localizeNativeMessage(device.error) : s.statusRefused;
  }
  if (device.status === 'offline') {
    return s.statusOffline;
  }
  let base = s.statusDirect;
  if (device.path === 'relay') {
    base = s.statusRelay;
  } else if (device.onLan) {
    base = s.statusLanDirect;
  } else if (device.path === 'public') {
    base = s.statusTryingDirect;
  }
  if (device.rttMs > 0) {
    return `${base} · ${device.rttMs} ms`;
  }
  return base;
}

const EMPTY_DEVICE: DeviceItem = new DeviceItem({
  id: '',
  shortId: '',
  name: '',
  form: '',
  status: 'offline',
  rttMs: 0,
  path: 'direct',
  onLan: false,
  remembered: false,
  hasSelfHostedRelay: false,
  ask: 'none',
  error: '',
});

@ComponentV2
struct DeviceRow {
  @Param device: DeviceItem = EMPTY_DEVICE;
  @Param isRenaming: boolean = false;
  @Param renameDraft: string = '';
  @Param showDivider: boolean = false;
  @Event onConnect: (device: DeviceItem) => void = () => {};
  @Event onAgree: (id: string) => void = () => {};
  @Event onRefuse: (id: string) => void = () => {};
  @Event onCancelAsk: (id: string) => void = () => {};
  @Event onRemember: (id: string) => void = () => {};
  @Event onRetry: (id: string) => void = () => {};
  @Event onForget: (id: string) => void = () => {};
  @Event onStartRename: (device: DeviceItem) => void = () => {};
  @Event onSendFiles: (device: DeviceItem) => void = () => {};
  @Event onSendText: (device: DeviceItem) => void = () => {};
  @Event onRenameDraftChange: (val: string) => void = () => {};
  @Event onCommitRename: (id: string, name: string) => void = () => {};
  @Event onCancelRename: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private morePressed: boolean = false;
  @Local private menuOpen: boolean = false;
  private env: WindowEnvStore = windowEnv;

  @Computed
  get palette(): RcPalette {
    return getRcPalette(this.env.isDark);
  }

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  @Computed
  get isAskIn(): boolean {
    return this.device.ask === 'in';
  }

  @Computed
  get isOffline(): boolean {
    return this.device.status === 'offline' && !this.isAskIn;
  }

  @Computed
  get canConnect(): boolean {
    return !this.isRenaming && this.device.isOnline && this.device.ask === 'none';
  }

  @Computed
  get canRecheck(): boolean {
    return this.device.status === 'offline' ||
      this.device.status === 'unreachable' ||
      this.device.status === 'refused';
  }

  @Computed
  get canRemove(): boolean {
    return this.device.remembered || this.canRecheck;
  }

  @Computed
  get canRememberInMenu(): boolean {
    return !this.device.remembered && this.device.isOnline && this.device.ask === 'none';
  }

  @Computed
  get canSendContent(): boolean {
    return isComputerForm(this.device.form);
  }

  build() {
    Column() {
      if (this.showDivider) {
        HairlineDivider({ insetStart: 66, insetEnd: 0, darkOverlay: false })
      }

      Stack({ alignContent: Alignment.Start }) {
        Row({ space: 12 }) {
          DeviceFormIcon({
            form: this.device.form,
            offline: this.isOffline,
            asking: this.isAskIn,
            remembered: this.device.remembered,
          })

          Column({ space: 3 }) {
            if (this.isRenaming) {
              Row({ space: 6 }) {
                TextInput({ text: this.renameDraft, placeholder: this.device.name })
                  .fontSize(15)
                  .fontWeight(FontWeight.Medium)
                  .fontColor(this.palette.label)
                  .placeholderColor(this.palette.label3)
                  .caretColor(this.palette.accent)
                  .backgroundColor(this.palette.bgField)
                  .borderRadius(10)
                  .height(34)
                  .padding({ left: 10, right: 10 })
                  .maxLength(32)
                  .layoutWeight(1)
                  .onChange((val: string) => {
                    this.onRenameDraftChange(val);
                  })
                  .onSubmit(() => {
                    this.onCommitRename(this.device.id, this.renameDraft);
                  })

                LiquidRowPillButton({
                  text: this.strings.confirm,
                  primary: true,
                  onAction: () => {
                    this.onCommitRename(this.device.id, this.renameDraft);
                  },
                  onHaptic: () => this.onHaptic(),
                })

                LiquidRowPillButton({
                  text: this.strings.cancel,
                  primary: false,
                  onAction: () => {
                    this.onCancelRename();
                  },
                  onHaptic: () => this.onHaptic(),
                })
              }
              .width('100%')
              .alignItems(VerticalAlign.Center)
            } else {
              Text(this.device.name)
                .fontSize(15.5)
                .fontWeight(600)
                .fontColor(this.isOffline ? this.palette.label2 : this.palette.label)
                .maxLines(1)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
            }

            Row({ space: 6 }) {
              StatusDot({
                color: resolveStatusDotColor(this.device, this.palette),
                breathing: this.device.status === 'checking' || this.isAskIn,
                dotSize: 6.5,
              })
              Text(resolveStatusText(this.device, this.strings))
                .fontSize(12.5)
                .fontColor(resolveStatusTextColor(this.device, this.palette))
                .maxLines(2)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
                .layoutWeight(1)
            }
            .width('100%')
            .alignItems(VerticalAlign.Center)
          }
          .alignItems(HorizontalAlign.Start)
          .layoutWeight(1)

          if (!this.isRenaming) {
            Row({ space: 6 }) {
              if (this.isAskIn) {
                LiquidRowPillButton({
                  text: this.strings.btnRefuse,
                  primary: false,
                  onAction: () => this.onRefuse(this.device.id),
                  onHaptic: () => this.onHaptic(),
                })
                LiquidRowPillButton({
                  text: this.strings.btnAgree,
                  primary: true,
                  onAction: () => this.onAgree(this.device.id),
                  onHaptic: () => this.onHaptic(),
                })
              } else if (this.device.ask === 'out') {
                LiquidRowPillButton({
                  text: this.strings.cancel,
                  primary: false,
                  onAction: () => this.onCancelAsk(this.device.id),
                  onHaptic: () => this.onHaptic(),
                })
              } else if (this.device.status === 'unreachable' || this.device.status === 'refused') {
                LiquidRowPillButton({
                  text: this.strings.retry,
                  primary: false,
                  onAction: () => this.onRetry(this.device.id),
                  onHaptic: () => this.onHaptic(),
                })
                this.buildMoreButton()
              } else {
                if (!this.device.remembered && this.device.isOnline) {
                  LiquidRowPillButton({
                    text: this.strings.btnRemember,
                    primary: false,
                    onAction: () => this.onRemember(this.device.id),
                    onHaptic: () => this.onHaptic(),
                  })
                }
                this.buildMoreButton()
              }
            }
            .alignItems(VerticalAlign.Center)
          }
        }
        .width('100%')
        .padding({ left: 14, right: 12, top: 12, bottom: 12 })
        .alignItems(VerticalAlign.Center)
        .linearGradient(
          this.isAskIn
            ? {
              angle: 90,
              colors: [
                [this.palette.askGradA, 0.0],
                [this.palette.askGradB, 0.45],
                [this.palette.askGradC, 1.0],
              ],
            }
            : {
              angle: 90,
              colors: [
                ['#00000000', 0.0],
                ['#00000000', 1.0],
              ],
            },
        )
        .onClick(() => {
          if (this.canConnect) {
            this.onHaptic();
            this.onConnect(this.device);
          }
        })

        if (this.isAskIn) {
          Column()
            .width(3)
            .height('100%')
            .backgroundColor(this.palette.warn)
        }
      }
      .width('100%')
    }
    .width('100%')
  }

  @Builder
  private buildSendTile(symbol: Resource, label: string, action: () => void): void {
    Column({ space: 4 }) {
      SymbolGlyph(symbol)
        .fontSize(21)
        .fontColor([this.palette.label])
        .renderingStrategy(SymbolRenderingStrategy.SINGLE)
      Text(label)
        .fontSize(13)
        .fontWeight(FontWeight.Medium)
        .fontColor(this.palette.label)
        .maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
    }
    .layoutWeight(1)
    .padding({ top: 9, bottom: 9 })
    .borderRadius(12)
    .backgroundColor(this.palette.bgField)
    .alignItems(HorizontalAlign.Center)
    .justifyContent(FlexAlign.Center)
    .onClick(() => {
      this.onHaptic();
      this.menuOpen = false;
      action();
    })
  }

  @Builder
  private buildPopoverMenuItem(
    symbol: Resource,
    label: string,
    destructive: boolean,
    action: () => void,
  ): void {
    Row({ space: 11 }) {
      SymbolGlyph(symbol)
        .fontSize(18)
        .fontColor([destructive ? this.palette.redText : this.palette.label2])
        .renderingStrategy(SymbolRenderingStrategy.SINGLE)
      Text(label)
        .fontSize(14.5)
        .fontWeight(FontWeight.Medium)
        .fontColor(destructive ? this.palette.redText : this.palette.label)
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
      this.onHaptic();
      this.menuOpen = false;
      action();
    })
  }

  @Builder
  private buildDevicePopover(): void {
    Column() {
      if (this.canSendContent) {
        Row({ space: 6 }) {
          this.buildSendTile(RcSymbols.FILE, this.strings.fileSend, () => {
            this.onSendFiles(this.device);
          })
          this.buildSendTile(RcSymbols.CLIPBOARD, this.strings.textTile, () => {
            this.onSendText(this.device);
          })
        }
        .width('100%')

        Column() {
          HairlineDivider({ insetStart: 10, insetEnd: 10, darkOverlay: false })
        }
        .width('100%')
        .padding({ top: 4, bottom: 4 })
      }

      this.buildPopoverMenuItem(RcSymbols.CLIPBOARD, this.strings.menuRename, false, () => {
        this.onStartRename(this.device);
      })

      if (this.canRememberInMenu) {
        this.buildPopoverMenuItem(
          RcSymbols.CHECK,
          this.strings.isEn ? 'Remember Computer' : '记住这台电脑',
          false,
          () => {
            this.onRemember(this.device.id);
          },
        )
      }

      if (this.device.ask === 'out') {
        this.buildPopoverMenuItem(
          RcSymbols.CLOSE,
          this.strings.isEn ? 'Cancel Request' : '取消记住请求',
          false,
          () => {
            this.onCancelAsk(this.device.id);
          },
        )
      }

      if (this.canRecheck) {
        this.buildPopoverMenuItem(RcSymbols.REFRESH, this.strings.menuRecheck, false, () => {
          this.onRetry(this.device.id);
        })
      }

      if (this.canRemove) {
        Column() {
          HairlineDivider({ insetStart: 10, insetEnd: 10, darkOverlay: false })
        }
        .width('100%')
        .padding({ top: 4, bottom: 4 })

        this.buildPopoverMenuItem(
          RcSymbols.CLOSE,
          this.device.remembered ? this.strings.menuForget : this.strings.menuRemove,
          true,
          () => {
            this.onForget(this.device.id);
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
      colors: this.env.isDark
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
      color: this.palette.popBorder,
      radius: 18,
    })
  }

  @Builder
  private buildMoreButton(): void {
    Stack({ alignContent: Alignment.Center }) {
      Image(RcMediaIcons.MORE_HORIZ)
        .width(18)
        .height(18)
        .objectFit(ImageFit.Contain)
        .fillColor(this.palette.label2)
        .draggable(false)
    }
    .width(32)
    .height(32)
    .borderRadius(RcRadii.pill)
    .backgroundColor(this.morePressed || this.menuOpen ? this.palette.bgField : '#00000000')
    .responseRegion({ x: -6, y: -6, width: 44, height: 44 })
    .accessibilityText(this.strings.isEn ? 'Device actions' : '设备操作')
    .scale({
      x: this.morePressed ? SCALE_PRESS_BUTTON : 1.0,
      y: this.morePressed ? SCALE_PRESS_BUTTON : 1.0,
    })
    .animation(MotionParams.liquidPress(this.morePressed))
    .onTouch((event: TouchEvent) => {
      if (event.type === TouchType.Down) {
        this.morePressed = true;
      } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
        this.morePressed = false;
      }
    })
    .onClick(() => {
      this.onHaptic();
      this.menuOpen = !this.menuOpen;
    })
    .bindPopup(this.menuOpen, {
      builder: this.buildDevicePopover,
      placement: Placement.BottomRight,
      offset: { x: 0, y: 4 },
      enableArrow: false,
      popupColor: '#00000000',
      backgroundBlurStyle: BlurStyle.NONE,
      radius: 18,
      shadow: {
        radius: 20,
        color: this.env.isDark ? '#80000000' : '#2E19243E',
        offsetX: 0,
        offsetY: 8,
      },
      mask: false,
      autoCancel: true,
      onStateChange: (e) => {
        if (!e.isVisible) {
          this.menuOpen = false;
        }
      },
    })
  }
}

@ComponentV2
export struct DevicesScreen {
  @Param releaseNotesPayload: ReleaseNotesPayload | null = null;
  @Param showOnboardingGuide: boolean = false;
  @Param useInternalQrScanner: boolean = true;
  @Param openAddSheetNonce: number = 0;
  @Event onOpenSettings: () => void = () => {};
  @Event onOpenQrScanner: () => void = () => {};
  @Event onRegisterBackHandler: (handler: (() => boolean) | null) => void = () => {};
  @Event onConnectDevice: (device: DeviceItem) => void = (device: DeviceItem) => {
    rcAppStore.connectDevice(device);
  };
  @Event onDismissOnboarding: () => void = () => {};
  @Event onDismissReleaseNotes: () => void = () => {};
  @Event onOpenFile: (file: ReceivedFileItem) => void = () => {};
  @Event onOpenLink: (item: ReceivedTextItem) => void = NOOP_OPEN_LINK;
  @Event onHaptic: () => void = () => {};

  @Local private showAddSheet: boolean = false;
  @Local private showLocalQrScanner: boolean = false;
  @Local private showRelayQuickSheet: boolean = false;
  @Local private pasteInput: string = '';
  @Local private pasteFocused: boolean = false;
  @Local private renamingId: string | null = null;
  @Local private renameDraft: string = '';
  @Local private refreshing: boolean = false;
  @Local private scrolled: boolean = false;

  private store: RcAppStore = rcAppStore;
  private env: WindowEnvStore = windowEnv;
  private scroller: Scroller = new Scroller();
  private sheetBackdrop: GlassBackdrop = createGlassBackdrop(true, 26, 1.0);
  private pasteAutoDismissTimer: number = -1;
  private refreshTimer: number = -1;

  aboutToAppear(): void {
    this.onRegisterBackHandler((): boolean => this.handleBack());
  }

  aboutToDisappear(): void {
    this.onRegisterBackHandler(null);
    this.clearTimers();
  }

  @Monitor('openAddSheetNonce')
  onOpenAddSheetRequested(): void {
    if (this.openAddSheetNonce > 0) {
      this.openAddSheet();
    }
  }

  private handleBack(): boolean {
    if (this.showLocalQrScanner) {
      this.showLocalQrScanner = false;
      return true;
    }
    if (this.showAddSheet) {
      this.closeAddSheet();
      return true;
    }
    if (this.showRelayQuickSheet) {
      this.showRelayQuickSheet = false;
      return true;
    }
    if (this.renamingId !== null) {
      this.renamingId = null;
      return true;
    }
    return false;
  }

  private clearTimers(): void {
    if (this.pasteAutoDismissTimer >= 0) {
      clearTimeout(this.pasteAutoDismissTimer);
      this.pasteAutoDismissTimer = -1;
    }
    if (this.refreshTimer >= 0) {
      clearTimeout(this.refreshTimer);
      this.refreshTimer = -1;
    }
  }

  @Monitor('store.pasteFeedback')
  onPasteFeedbackChanged(): void {
    const fb = this.store.pasteFeedback;
    if (this.pasteAutoDismissTimer >= 0) {
      clearTimeout(this.pasteAutoDismissTimer);
      this.pasteAutoDismissTimer = -1;
    }
    if (fb !== null && fb.ok && this.showAddSheet) {
      this.pasteAutoDismissTimer = setTimeout(() => {
        this.pasteAutoDismissTimer = -1;
        this.closeAddSheet();
      }, 850);
    }
  }

  @Computed
  get palette(): RcPalette {
    return getRcPalette(this.env.isDark);
  }

  @Computed
  get strings(): RcStrings {
    return stringsFor(this.env.effectiveLang);
  }

  @Computed
  get isWide(): boolean {
    return this.env.windowWidthVp >= 600;
  }

  @Computed
  get horizontalPad(): number {
    return this.isWide ? 24 : 16;
  }

  @Computed
  get maxContentWidth(): number {
    return this.isWide ? 960 : 640;
  }

  @Computed
  get activeDevices(): DeviceItem[] {
    const out: DeviceItem[] = [];
    for (let i = 0; i < this.store.devices.length; i++) {
      const d = this.store.devices[i];
      if (d.status !== 'offline' || d.ask === 'in') {
        out.push(d);
      }
    }
    return out;
  }

  @Computed
  get offlineDevices(): DeviceItem[] {
    const out: DeviceItem[] = [];
    for (let i = 0; i < this.store.devices.length; i++) {
      const d = this.store.devices[i];
      if (d.status === 'offline' && d.ask !== 'in') {
        out.push(d);
      }
    }
    return out;
  }

  @Computed
  get confirmOffer(): FileOfferItem | null {
    for (let i = 0; i < this.store.pendingOffers.length; i++) {
      const offer = this.store.pendingOffers[i];
      if (offer.confirm) {
        return offer;
      }
    }
    return null;
  }

  @Computed
  get confirmOfferDevice(): DeviceItem | null {
    const offer = this.confirmOffer;
    if (offer === null) {
      return null;
    }
    for (let i = 0; i < this.store.devices.length; i++) {
      if (this.store.devices[i].id === offer.peer) {
        return this.store.devices[i];
      }
    }
    return null;
  }

  @Computed
  get hasRelayOrEasyTier(): boolean {
    return this.store.ownRelays.length > 0 || this.store.easyTier.enabled || this.store.easyTier.room !== null;
  }

  private openAddSheet(): void {
    this.store.clearPasteFeedback();
    this.pasteInput = '';
    this.getUIContext().animateTo(MotionParams.sheet(), () => {
      this.showAddSheet = true;
    });
  }

  private closeAddSheet(): void {
    this.getUIContext().animateTo(MotionParams.sheet(), () => {
      this.showAddSheet = false;
    });
    this.store.clearPasteFeedback();
  }

  private launchQrScanner(): void {
    this.showAddSheet = false;
    if (this.useInternalQrScanner) {
      this.showLocalQrScanner = true;
    }
    this.onOpenQrScanner();
  }

  private readClipboardToPasteInput(): void {
    try {
      const sysPb = pasteboard.getSystemPasteboard();
      sysPb.getData().then((data: pasteboard.PasteData) => {
        const text = data.getPrimaryText();
        if (text !== undefined && text !== null && text.trim().length > 0) {
          this.pasteInput = text.trim();
        } else {
          this.store.showToast(this.strings.pasteEmptyError);
        }
      }).catch(() => {
        this.store.showToast(this.strings.pasteEmptyError);
      });
    } catch {
      this.store.showToast(this.strings.pasteEmptyError);
    }
  }

  private submitPasteCode(): void {
    const trimmed = this.pasteInput.trim();
    if (trimmed.length === 0) {
      this.store.showToast(this.strings.pasteEmptyError);
      return;
    }
    this.store.pasteCode(trimmed);
  }

  private openExternalLink(item: ReceivedTextItem): void {
    if (this.onOpenLink !== NOOP_OPEN_LINK) {
      this.onOpenLink(item);
      return;
    }
    try {
      const ctx = this.getUIContext().getHostContext() as common.UIAbilityContext | undefined;
      if (ctx !== undefined) {
        const want: Want = {
          action: 'ohos.want.action.viewData',
          uri: item.text.trim(),
        };
        ctx.startAbility(want).catch(() => {
          this.store.copyReceivedText(item);
        });
      }
    } catch {
      this.store.copyReceivedText(item);
    }
  }

  private triggerPullRefresh(): void {
    this.refreshing = true;
    this.store.triggerScan();
    if (this.refreshTimer >= 0) {
      clearTimeout(this.refreshTimer);
    }
    this.refreshTimer = setTimeout(() => {
      this.refreshTimer = -1;
      this.refreshing = false;
    }, 900);
  }

  private startRename(device: DeviceItem): void {
    this.renamingId = device.id;
    this.renameDraft = device.name;
  }

  private handleSendFiles(device: DeviceItem): void {
    if (!device.isOnline) {
      this.store.showToast(this.strings.fileTargetUnavailable(device.status));
      return;
    }
    this.store.pickAndSendFiles(device.id);
  }

  private handleSendText(device: DeviceItem): void {
    if (!device.isOnline) {
      this.store.showToast(this.strings.fileTargetUnavailable(device.status));
      return;
    }
    this.store.openSendTextDialog(device);
  }

  private commitRename(id: string, nextName: string): void {
    const trimmed = nextName.trim();
    if (trimmed.length > 0) {
      this.store.renameDevice(id, trimmed);
    }
    this.renamingId = null;
    this.renameDraft = '';
  }

  @Builder
  private buildTopBar(): void {
    Column() {
      Row({ space: 10 }) {
        Text('Remote Control')
          .fontSize(26)
          .fontWeight(FontWeight.Bold)
          .fontColor(this.palette.label)
          .letterSpacing(-0.4)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .layoutWeight(1)

        if (this.hasRelayOrEasyTier) {
          Row() {
            StatusBadge({
              text: this.store.easyTier.enabled
                ? 'EasyTier'
                : `${this.strings.statusRelay} ${this.store.ownRelays.length}`,
              tone: this.store.easyTier.enabled ? 'online' : 'relay',
              compact: true,
              showDot: true,
              darkOverlay: false,
            })
          }
          .onClick(() => {
            this.onHaptic();
            this.showRelayQuickSheet = true;
          })
        }

        Stack({ alignContent: Alignment.Center }) {
          LiquidNavCircleButton({
            btnSize: 36,
            accessibilityLabel: this.strings.addComputerDesc,
            onAction: () => {
              this.openAddSheet();
            },
            onHaptic: () => this.onHaptic(),
          }) {
            SymbolGlyph(RcSymbols.PLUS)
              .fontSize(18)
              .fontColor([this.palette.label])
              .renderingStrategy(SymbolRenderingStrategy.SINGLE)
          }
        }
        .gesture(
          LongPressGesture({ repeat: false, duration: 420 })
            .onAction(() => {
              this.onHaptic();
              this.launchQrScanner();
            }),
        )

        LiquidNavCircleButton({
          btnSize: 36,
          accessibilityLabel: this.strings.settings,
          onAction: () => {
            this.onOpenSettings();
          },
          onHaptic: () => this.onHaptic(),
        }) {
          GearIcon({
            tint: this.palette.label,
            iconSize: 20,
            strokeWidth: 1.55,
          })
        }
      }
      .width('100%')
      .constraintSize({ maxWidth: this.maxContentWidth })
      .height(54)
      .padding({
        left: this.horizontalPad + this.env.safeLeft,
        right: this.horizontalPad + this.env.safeRight,
      })
      .alignItems(VerticalAlign.Center)

      if (this.scrolled) {
        HairlineDivider({ insetStart: 0, insetEnd: 0, darkOverlay: false })
      }
    }
    .width('100%')
    .padding({ top: this.env.safeTop })
    .backgroundColor(this.scrolled ? this.palette.navStuck : '#00000000')
    .backdropBlur(this.scrolled ? 22 : 0)
    .alignItems(HorizontalAlign.Center)
  }

  @Builder
  private buildAddSheet(): void {
    if (this.showAddSheet) {
      Stack({ alignContent: Alignment.Bottom }) {
        Column()
          .width('100%')
          .height('100%')
          .backgroundColor(this.palette.sheetBackdrop)
          .onClick(() => {
            this.closeAddSheet();
          })

        Column() {
          LiquidGlassSheetContent({
            title: this.strings.addSheetTitle,
            darkOverlay: false,
            backdrop: this.sheetBackdrop,
            closeAccessibilityText: this.strings.close,
            onDismiss: () => {
              this.closeAddSheet();
            },
            onHaptic: () => this.onHaptic(),
          }) {
            // Hero Scan QR card
            Row({ space: 14 }) {
              LiquidIconTile({
                symbol: RcSymbols.QR_SCAN,
                tint: this.palette.onPrimary,
                containerTint: this.palette.accent,
                tileSize: 44,
                cornerRadius: 12,
              })

              Column({ space: 3 }) {
                Text(this.strings.scanHeroTitle)
                  .fontSize(15.5)
                  .fontWeight(600)
                  .fontColor(this.palette.label)
                  .maxLines(1)
                Text(this.strings.scanHeroSubtitle)
                  .fontSize(12.5)
                  .fontColor(this.palette.label2)
                  .lineHeight(17)
                  .maxLines(2)
              }
              .alignItems(HorizontalAlign.Start)
              .layoutWeight(1)

              SymbolGlyph(RcSymbols.CHEVRON_RIGHT)
                .fontSize(16)
                .fontColor([this.palette.label3])
                .renderingStrategy(SymbolRenderingStrategy.SINGLE)
            }
            .width('100%')
            .padding({ left: 14, right: 14, top: 13, bottom: 13 })
            .borderRadius(16)
            .backgroundColor(this.palette.accentTint)
            .border({ width: 0.8, color: argbToCssRgba(this.palette.accent, 0.28), radius: 16 })
            .alignItems(VerticalAlign.Center)
            .onClick(() => {
              this.onHaptic();
              this.launchQrScanner();
            })

            // Or paste divider
            Row({ space: 10 }) {
              Column().height(0.5).backgroundColor(this.palette.separator).layoutWeight(1)
              Text(this.strings.addSheetOr)
                .fontSize(12)
                .fontColor(this.palette.label3)
                .maxLines(1)
              Column().height(0.5).backgroundColor(this.palette.separator).layoutWeight(1)
            }
            .width('100%')
            .alignItems(VerticalAlign.Center)
            .padding({ top: 2, bottom: 2 })

            TextInput({
              text: this.pasteInput,
              placeholder: this.strings.pastePlaceholder,
            })
              .fontSize(13.5)
              .fontFamily('monospace')
              .fontColor(this.palette.label)
              .placeholderColor(this.palette.label3)
              .caretColor(this.palette.accent)
              .backgroundColor(this.palette.bgField)
              .borderRadius(14)
              .height(46)
              .padding({ left: 14, right: 14 })
              .border({
                width: this.pasteFocused ? 1.5 : 0.8,
                color: this.pasteFocused ? this.palette.accent : this.palette.separator,
                radius: 14,
              })
              .width('100%')
              .onFocus(() => {
                this.pasteFocused = true;
              })
              .onBlur(() => {
                this.pasteFocused = false;
              })
              .onChange((val: string) => {
                this.pasteInput = val;
              })
              .onSubmit(() => {
                this.submitPasteCode();
              })

            if (this.store.pasteFeedback !== null) {
              Row({ space: 8 }) {
                StatusDot({
                  color: this.store.pasteFeedback.ok ? this.palette.green : this.palette.red,
                  breathing: false,
                  dotSize: 7,
                })
                Text(this.strings.localizeNativeMessage(this.store.pasteFeedback.message))
                  .fontSize(13)
                  .fontColor(this.store.pasteFeedback.ok ? this.palette.greenText : this.palette.redText)
                  .lineHeight(18)
                  .layoutWeight(1)
              }
              .width('100%')
              .padding({ left: 12, right: 12, top: 9, bottom: 9 })
              .borderRadius(12)
              .backgroundColor(this.store.pasteFeedback.ok ? this.palette.greenTint : this.palette.redTint)
              .alignItems(VerticalAlign.Center)
            }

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
                    if (this.store.pasteBusy) {
                      return;
                    }
                    if (result === PasteButtonOnClickResult.SUCCESS) {
                      this.onHaptic();
                      this.readClipboardToPasteInput();
                    } else {
                      this.store.showToast(this.strings.pasteEmptyError);
                    }
                  })
              }
              .layoutWeight(1)

              Column() {
                LiquidSheetButton({
                  text: this.strings.btnAdd,
                  primary: true,
                  isEnabled: this.pasteInput.trim().length > 0,
                  busy: this.store.pasteBusy,
                  onAction: () => {
                    this.submitPasteCode();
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
        .padding({
          left: 12 + this.env.safeLeft,
          right: 12 + this.env.safeRight,
          bottom: this.env.safeBottom + 14,
        })
      }
      .width('100%')
      .height('100%')
    }
  }

  @Builder
  private buildRelayQuickSheet(): void {
    if (this.showRelayQuickSheet) {
      Stack({ alignContent: Alignment.Bottom }) {
        Column()
          .width('100%')
          .height('100%')
          .backgroundColor(this.palette.sheetBackdrop)
          .onClick(() => {
            this.showRelayQuickSheet = false;
          })

        Column() {
          LiquidGlassSheetContent({
            title: this.strings.isEn ? 'Relays & EasyTier' : '自建中转与 EasyTier',
            darkOverlay: false,
            backdrop: this.sheetBackdrop,
            closeAccessibilityText: this.strings.close,
            onDismiss: () => {
              this.showRelayQuickSheet = false;
            },
            onHaptic: () => this.onHaptic(),
          }) {
            if (this.store.ownRelays.length > 0) {
              LiquidGlassGroup({ cornerRadius: 16 }) {
                ForEach(this.store.ownRelays, (relay: OwnRelay, idx: number) => {
                  Column() {
                    if (idx > 0) {
                      HairlineDivider({ insetStart: 14, insetEnd: 14, darkOverlay: false })
                    }
                    Row({ space: 10 }) {
                      Column({ space: 2 }) {
                        Text(relay.host)
                          .fontSize(14.5)
                          .fontWeight(FontWeight.Medium)
                          .fontColor(this.palette.label)
                          .maxLines(1)
                          .textOverflow({ overflow: TextOverflow.Ellipsis })
                        Text(relay.primary
                          ? (this.strings.isEn ? 'Primary relay' : '首选中转')
                          : (this.strings.isEn ? 'Standby relay' : '备用中转'))
                          .fontSize(12)
                          .fontColor(relay.primary ? this.palette.greenText : this.palette.label2)
                      }
                      .alignItems(HorizontalAlign.Start)
                      .layoutWeight(1)

                      LiquidRowPillButton({
                        text: relay.primary
                          ? this.strings.fsCurrentBadge
                          : (this.strings.isEn ? 'Use Primary' : '设为首选'),
                        primary: relay.primary,
                        onAction: () => {
                          this.store.setPrimaryRelay(relay.primary ? '' : relay.url);
                        },
                        onHaptic: () => this.onHaptic(),
                      })
                    }
                    .width('100%')
                    .padding({ left: 14, right: 12, top: 11, bottom: 11 })
                    .alignItems(VerticalAlign.Center)
                  }
                  .width('100%')
                }, (relay: OwnRelay) => `${relay.url}_${relay.primary ? 1 : 0}_${relay.host}`)
              }
            }

            if (this.store.easyTier.room !== null) {
              Row({ space: 12 }) {
                Column({ space: 2 }) {
                  Text(`EasyTier · ${this.store.easyTier.room.name}`)
                    .fontSize(14.5)
                    .fontWeight(600)
                    .fontColor(this.palette.label)
                  Text(this.store.easyTier.enabled
                    ? (this.strings.isEn ? 'Mesh enabled' : '虚拟局域网已开启')
                    : (this.strings.isEn ? 'Mesh paused' : '虚拟局域网已关闭'))
                    .fontSize(12)
                    .fontColor(this.store.easyTier.enabled ? this.palette.greenText : this.palette.label2)
                }
                .alignItems(HorizontalAlign.Start)
                .layoutWeight(1)

                LiquidRowPillButton({
                  text: this.store.easyTier.enabled ? this.strings.fsStateOff : this.strings.fsStateOn,
                  primary: !this.store.easyTier.enabled,
                  onAction: async () => {
                    await this.store.setEasyTier('', !this.store.easyTier.enabled);
                  },
                  onHaptic: () => this.onHaptic(),
                })
              }
              .width('100%')
              .padding({ left: 14, right: 12, top: 10, bottom: 10 })
              .borderRadius(16)
              .backgroundColor(this.palette.bgField)
              .alignItems(VerticalAlign.Center)
            }

            LiquidSheetButton({
              text: this.strings.settings,
              primary: false,
              onAction: () => {
                this.showRelayQuickSheet = false;
                this.onOpenSettings();
              },
              onHaptic: () => this.onHaptic(),
            })
          }
        }
        .width('100%')
        .padding({
          left: 12 + this.env.safeLeft,
          right: 12 + this.env.safeRight,
          bottom: this.env.safeBottom + 14,
        })
      }
      .width('100%')
      .height('100%')
    }
  }

  @Builder
  private buildOnboardingSheet(): void {
    if (this.showOnboardingGuide) {
      Stack({ alignContent: Alignment.Bottom }) {
        Column()
          .width('100%')
          .height('100%')
          .backgroundColor(this.palette.sheetBackdrop)
          .onClick(() => {
            this.onDismissOnboarding();
          })

        Column() {
          LiquidGlassSheetContent({
            title: this.strings.isEn ? 'Touch & Control Guide' : '触控与操作指南',
            darkOverlay: false,
            backdrop: this.sheetBackdrop,
            closeAccessibilityText: this.strings.close,
            onDismiss: () => {
              this.onDismissOnboarding();
            },
            onHaptic: () => this.onHaptic(),
          }) {
            Column() {
              ControlCenterGuidePage({
                activeMode: this.store.touchMode,
                hostMac: false,
                darkOverlay: false,
                onReplayTutorials: () => {
                  const ctx = this.getUIContext().getHostContext() as common.Context | undefined;
                  OnboardingStore.resetAll(ctx);
                  this.store.showToast(this.strings.isEn ? 'Tutorials reset' : '已重置新手引导');
                },
                onHaptic: () => this.onHaptic(),
              })
            }
            .width('100%')
            .constraintSize({ maxHeight: Math.max(300, this.env.windowHeightVp * 0.62) })
          }
        }
        .width('100%')
        .padding({
          left: 12 + this.env.safeLeft,
          right: 12 + this.env.safeRight,
          bottom: this.env.safeBottom + 14,
        })
      }
      .width('100%')
      .height('100%')
    }
  }

  build() {
    Stack({ alignContent: Alignment.Top }) {
      AmbientWallpaperBackground()

      Column() {
        this.buildTopBar()

        Refresh({ refreshing: $$this.refreshing }) {
          Scroll(this.scroller) {
            Column({ space: 16 }) {
              FilePendingRows({
                devices: this.store.devices,
                pendingOffers: this.store.pendingOffers,
                receivingPeers: this.store.receivingPeers,
                receivedTexts: this.store.receivedTexts,
                lastReceivedFile: this.store.lastReceivedFile,
                darkOverlay: false,
                onPreviewText: (item: ReceivedTextItem) => {
                  this.store.openTextPreview(item);
                },
                onUseText: (item: ReceivedTextItem, open: boolean) => {
                  if (open) {
                    this.openExternalLink(item);
                  } else {
                    if (this.store.copyReceivedText(item)) {
                      this.store.showToast(this.strings.copiedTick);
                    }
                  }
                },
                onDismissText: (item: ReceivedTextItem) => {
                  this.store.dismissReceivedText(item);
                },
                onReceiveFiles: (peer: string, offer: FileOfferItem) => {
                  this.store.acceptFileOffer(peer, offer);
                },
                onDeclineFiles: (peer: string, offer: FileOfferItem) => {
                  this.store.declineFileOffer(peer, offer);
                },
                onOpenFile: (file: ReceivedFileItem) => {
                  this.onOpenFile(file);
                },
                onDismissLastFile: () => {
                  this.store.dismissLastReceivedFile();
                },
                onHaptic: () => this.onHaptic(),
              })

              if (this.store.initError !== null) {
                LiquidGlassGroup({ cornerRadius: RcRadii.card }) {
                  Row({ space: 10 }) {
                    StatusDot({ color: this.palette.red, breathing: false, dotSize: 8 })
                    Text(this.strings.initFailedPrefix + this.store.initError)
                      .fontSize(13.5)
                      .fontColor(this.palette.redText)
                      .lineHeight(19)
                      .layoutWeight(1)
                  }
                  .width('100%')
                  .padding({ left: 16, right: 16, top: 14, bottom: 14 })
                  .alignItems(VerticalAlign.Center)
                }
              }

              // Active / Discovered devices section
              Column({ space: 6 }) {
                SectionHeader({
                  title: this.strings.availableComputers,
                  trailingText: this.activeDevices.length > 0
                    ? this.strings.countDevices(this.activeDevices.length)
                    : '',
                  darkOverlay: false,
                })

                if (this.activeDevices.length === 0 && this.store.initError === null) {
                  LiquidGlassGroup({ cornerRadius: RcRadii.card }) {
                    Row({ space: 10 }) {
                      StatusDot({ color: this.palette.label2, breathing: true, dotSize: 7 })
                      Text(this.strings.scanningLanEmpty)
                        .fontSize(14)
                        .fontColor(this.palette.label2)
                        .layoutWeight(1)
                    }
                    .width('100%')
                    .padding({ left: 16, right: 16, top: 20, bottom: 20 })
                    .alignItems(VerticalAlign.Center)
                  }
                } else if (this.activeDevices.length > 0) {
                  LiquidGlassGroup({ cornerRadius: RcRadii.card }) {
                    Column() {
                      Repeat<DeviceItem>(this.activeDevices)
                        .each((ri: RepeatItem<DeviceItem>) => {
                          DeviceRow({
                            device: ri.item,
                            isRenaming: this.renamingId === ri.item.id,
                            renameDraft: this.renamingId === ri.item.id ? this.renameDraft : '',
                            showDivider: ri.index > 0,
                            onConnect: (d: DeviceItem) => this.onConnectDevice(d),
                            onAgree: (id: string) => this.store.agreeRemember(id),
                            onRefuse: (id: string) => this.store.refuseRemember(id),
                            onCancelAsk: (id: string) => this.store.cancelRemember(id),
                            onRemember: (id: string) => this.store.rememberDevice(id),
                            onRetry: (id: string) => {
                              this.store.retryDevice(id);
                              this.store.showToast(this.strings.toastRechecking);
                            },
                            onForget: (id: string) => this.store.forgetDevice(id),
                            onStartRename: (d: DeviceItem) => this.startRename(d),
                            onSendFiles: (d: DeviceItem) => this.handleSendFiles(d),
                            onSendText: (d: DeviceItem) => this.handleSendText(d),
                            onRenameDraftChange: (val: string) => {
                              this.renameDraft = val;
                            },
                            onCommitRename: (id: string, name: string) => {
                              this.commitRename(id, name);
                            },
                            onCancelRename: () => {
                              this.renamingId = null;
                              this.renameDraft = '';
                            },
                            onHaptic: () => this.onHaptic(),
                          })
                        })
                        .key((d: DeviceItem) => d.id)
                    }
                    .width('100%')
                  }
                }
              }
              .width('100%')

              // Offline devices section
              if (this.offlineDevices.length > 0) {
                Column({ space: 6 }) {
                  SectionHeader({
                    title: this.strings.offlineComputers,
                    trailingText: this.strings.countDevices(this.offlineDevices.length),
                    darkOverlay: false,
                  })

                  LiquidGlassGroup({ muted: true, cornerRadius: RcRadii.card }) {
                    Column() {
                      Repeat<DeviceItem>(this.offlineDevices)
                        .each((ri: RepeatItem<DeviceItem>) => {
                          DeviceRow({
                            device: ri.item,
                            isRenaming: this.renamingId === ri.item.id,
                            renameDraft: this.renamingId === ri.item.id ? this.renameDraft : '',
                            showDivider: ri.index > 0,
                            onConnect: (d: DeviceItem) => this.onConnectDevice(d),
                            onAgree: (id: string) => this.store.agreeRemember(id),
                            onRefuse: (id: string) => this.store.refuseRemember(id),
                            onCancelAsk: (id: string) => this.store.cancelRemember(id),
                            onRemember: (id: string) => this.store.rememberDevice(id),
                            onRetry: (id: string) => {
                              this.store.retryDevice(id);
                              this.store.showToast(this.strings.toastRechecking);
                            },
                            onForget: (id: string) => this.store.forgetDevice(id),
                            onStartRename: (d: DeviceItem) => this.startRename(d),
                            onSendFiles: (d: DeviceItem) => this.handleSendFiles(d),
                            onSendText: (d: DeviceItem) => this.handleSendText(d),
                            onRenameDraftChange: (val: string) => {
                              this.renameDraft = val;
                            },
                            onCommitRename: (id: string, name: string) => {
                              this.commitRename(id, name);
                            },
                            onCancelRename: () => {
                              this.renamingId = null;
                              this.renameDraft = '';
                            },
                            onHaptic: () => this.onHaptic(),
                          })
                        })
                        .key((d: DeviceItem) => d.id)
                    }
                    .width('100%')
                  }
                }
                .width('100%')
              }

              // Footnote
              Text(this.strings.homeFootnote)
                .fontSize(12)
                .fontColor(this.palette.label3)
                .lineHeight(17)
                .textAlign(TextAlign.Center)
                .width('100%')
                .padding({ left: 16, right: 16, top: 4, bottom: 8 })
            }
            .width('100%')
            .constraintSize({ maxWidth: this.maxContentWidth })
            .padding({
              left: this.horizontalPad + this.env.safeLeft,
              right: this.horizontalPad + this.env.safeRight,
              top: 8,
              bottom: this.env.safeBottom + 28,
            })
            .alignItems(HorizontalAlign.Center)
          }
          .width('100%')
          .height('100%')
          .scrollBar(BarState.Off)
          .edgeEffect(EdgeEffect.Spring)
          .align(Alignment.Top)
          .onDidScroll(() => {
            const offset = this.scroller.currentOffset();
            const nextScrolled = offset !== undefined && offset.yOffset > 4;
            if (nextScrolled !== this.scrolled) {
              this.scrolled = nextScrolled;
            }
          })
        }
        .layoutWeight(1)
        .width('100%')
        .onRefreshing(() => {
          this.triggerPullRefresh();
        })
      }
      .width('100%')
      .height('100%')

      // Floating incoming text banner
      if (this.store.incomingTextBanner !== null) {
        Column() {
          IncomingTextBanner({
            item: this.store.incomingTextBanner,
            devices: this.store.devices,
            darkOverlay: false,
            onPreview: (item: ReceivedTextItem) => {
              this.store.openTextPreview(item);
            },
            onAction: (item: ReceivedTextItem) => {
              if (item.isLink) {
                this.openExternalLink(item);
              } else if (this.store.copyReceivedText(item)) {
                this.store.showToast(this.strings.copiedTick);
              }
            },
            onDismiss: (item: ReceivedTextItem) => {
              this.store.dismissReceivedText(item);
            },
            onHaptic: () => this.onHaptic(),
          })
        }
        .width('100%')
        .padding({
          left: 14 + this.env.safeLeft,
          right: 14 + this.env.safeRight,
          top: this.env.safeTop + 58,
        })
        .alignItems(HorizontalAlign.Center)
      }

      // Sheets & Overlays
      this.buildAddSheet()
      this.buildRelayQuickSheet()
      this.buildOnboardingSheet()

      SendTextDialog({
        targetName: this.store.sendTextTarget !== null ? this.store.sendTextTarget.name : null,
        darkOverlay: false,
        backdrop: this.sheetBackdrop,
        onSend: (text: string): boolean => {
          const target = this.store.sendTextTarget;
          if (target === null) {
            return false;
          }
          return this.store.sendTextToPeer(target.id, text);
        },
        onDismiss: () => {
          this.store.closeSendTextDialog();
        },
        onHaptic: () => this.onHaptic(),
      })

      TextPreviewSheet({
        item: this.store.previewTextItem,
        devices: this.store.devices,
        darkOverlay: false,
        onCopy: (item: ReceivedTextItem) => {
          if (this.store.copyReceivedText(item)) {
            this.store.showToast(this.strings.copiedTick);
          }
        },
        onOpenLink: (item: ReceivedTextItem) => {
          this.openExternalLink(item);
        },
        onDismiss: () => {
          this.store.closeTextPreview();
        },
        onHaptic: () => this.onHaptic(),
      })

      FileReceiveConsent({
        offer: this.confirmOffer,
        device: this.confirmOfferDevice,
        darkOverlay: false,
        onAccept: (peer: string, offer: FileOfferItem) => {
          this.store.acceptFileOffer(peer, offer);
        },
        onDecline: (peer: string, offer: FileOfferItem) => {
          this.store.declineFileOffer(peer, offer);
        },
        onHaptic: () => this.onHaptic(),
      })

      FileShareTarget({
        shared: this.store.sharedItems,
        devices: this.store.devices,
        localDeviceId: this.store.localDeviceId,
        initError: this.store.initError,
        darkOverlay: false,
        backdrop: this.sheetBackdrop,
        onSendText: (deviceId: string, text: string) => {
          this.store.sendTextToPeer(deviceId, text);
        },
        onSendFiles: (deviceId: string, files: string[]) => {
          this.store.sendFilesToPeer(deviceId, files);
        },
        onTriggerScan: () => {
          this.store.triggerScan();
        },
        onDismiss: () => {
          this.store.clearSharedItems();
        },
        onHaptic: () => this.onHaptic(),
      })

      if (this.showLocalQrScanner) {
        QrScannerScreen({
          open: true,
          onDecodedCode: (code: string) => {
            this.showLocalQrScanner = false;
            this.store.pasteCode(code);
          },
          onSwitchToPaste: () => {
            this.showLocalQrScanner = false;
            this.openAddSheet();
          },
          onClose: () => {
            this.showLocalQrScanner = false;
          },
          onHaptic: () => this.onHaptic(),
        })
      }

      ReleaseNotesOverlay({
        payload: this.releaseNotesPayload,
        darkOverlay: false,
        onDismiss: () => {
          this.onDismissReleaseNotes();
        },
        onHaptic: () => this.onHaptic(),
      })
    }
    .width('100%')
    .height('100%')
    .backgroundColor(this.palette.bg)
  }
}
