import { DeviceInfo } from '../core/Models';
import { remote } from '../core/Remote';
import { filePickerService, haptics } from '../core/Services';
import {
  AmbientWallpaper,
  GlassIconButton,
  HairlineDivider,
  RcSymbols,
  SectionCard,
  SheetActionButton,
  StatusDot,
} from '../theme/DesignSystem';
import { MotionTransitions } from '../theme/Motion';
import { countDevices, fileTargetUnavailable, t } from '../theme/Strings';
import { getPalette, RcPalette } from '../theme/Theme';
import { DeviceRow } from './DeviceRow';

@Component
export struct DevicesView {
  @StorageProp('rcIsDark') isDark: boolean = false;
  @StorageProp('rcSafeTop') safeTop: number = 0;
  @StorageProp('rcSafeBottom') safeBottom: number = 0;
  @StorageProp('rcWindowWidthVp') windowWidthVp: number = 390;
  @StorageProp('rcDevices') devices: Array<DeviceInfo> = [];
  @StorageProp('rcLangVersion') langVersion: number = 0;

  onConnect: (device: DeviceInfo) => void = () => {};
  onOpenAdd: () => void = () => {};
  onOpenScanner: () => void = () => {};
  onOpenSettings: () => void = () => {};
  onShowNotice: (message: string) => void = () => {};

  @State private isRefreshing: boolean = false;
  @State private refreshStatus: RefreshStatus = RefreshStatus.Inactive;
  @State private sendTextTarget: DeviceInfo | undefined = undefined;
  @State private sendTextDraft: string = '';
  @State private sendTextError: string = '';

  private scroller: Scroller = new Scroller();
  private refreshTimerId: number = -1;

  aboutToDisappear(): void {
    if (this.refreshTimerId >= 0) {
      clearTimeout(this.refreshTimerId);
      this.refreshTimerId = -1;
    }
  }

  private palette(): RcPalette {
    return getPalette(this.isDark);
  }

  private isWide(): boolean {
    return this.windowWidthVp >= 600;
  }

  private contentMaxWidth(): number {
    return this.isWide() ? 960 : 640;
  }

  private horizontalPad(): number {
    return this.isWide() ? 24 : 16;
  }

  private availableDevices(): Array<DeviceInfo> {
    const list: Array<DeviceInfo> = [];
    for (let i = 0; i < this.devices.length; i++) {
      const d = this.devices[i];
      if (d.isOnline || d.status !== 'offline' || d.ask === 'in' || d.ask === 'out') {
        list.push(d);
      }
    }
    return list;
  }

  private offlineDevices(): Array<DeviceInfo> {
    const list: Array<DeviceInfo> = [];
    for (let i = 0; i < this.devices.length; i++) {
      const d = this.devices[i];
      if (!d.isOnline && d.status === 'offline' && d.ask !== 'in' && d.ask !== 'out') {
        list.push(d);
      }
    }
    return list;
  }

  private sectionDevices(isOfflineSec: boolean): Array<DeviceInfo> {
    return isOfflineSec ? this.offlineDevices() : this.availableDevices();
  }

  private sectionTitle(isOfflineSec: boolean): string {
    return isOfflineSec ? t('lobby.offlineDevices') : t('lobby.availableDevices');
  }

  private findDevice(deviceId: string, fallback: DeviceInfo): DeviceInfo {
    for (let i = 0; i < this.devices.length; i++) {
      if (this.devices[i].id === deviceId) {
        return this.devices[i];
      }
    }
    return fallback;
  }

  private pairRows(items: Array<DeviceInfo>): Array<Array<DeviceInfo>> {
    const rows: Array<Array<DeviceInfo>> = [];
    for (let i = 0; i < items.length; i += 2) {
      if (i + 1 < items.length) {
        rows.push([items[i], items[i + 1]]);
      } else {
        rows.push([items[i]]);
      }
    }
    return rows;
  }

  private refreshLabel(): string {
    if (this.refreshStatus === RefreshStatus.OverDrag) {
      return t('lobby.releaseToRefresh');
    }
    if (this.refreshStatus === RefreshStatus.Refresh || this.isRefreshing) {
      return t('lobby.scanningLan');
    }
    return t('lobby.pullToRefresh');
  }

  private handleRefresh(): void {
    this.isRefreshing = true;
    haptics.light();
    remote.triggerScan();
    if (this.refreshTimerId >= 0) {
      clearTimeout(this.refreshTimerId);
    }
    this.refreshTimerId = setTimeout(() => {
      this.refreshTimerId = -1;
      this.isRefreshing = false;
    }, 900);
  }

  private async handleSendFiles(device: DeviceInfo): Promise<void> {
    if (!device.isOnline && device.status !== 'online') {
      this.onShowNotice(fileTargetUnavailable(device.status));
      return;
    }
    try {
      const paths = await filePickerService.pickFiles();
      if (paths.length === 0) {
        return;
      }
      const ok = remote.sendFiles(device.id, paths);
      if (ok) {
        this.onShowNotice(t('files.sending'));
      } else {
        this.onShowNotice(t('files.startError'));
      }
    } catch {
      this.onShowNotice(t('files.unreadable'));
    }
  }

  private openSendTextDialog(device: DeviceInfo): void {
    if (!device.isOnline && device.status !== 'online') {
      this.onShowNotice(fileTargetUnavailable(device.status));
      return;
    }
    this.sendTextTarget = device;
    this.sendTextDraft = '';
    this.sendTextError = '';
  }

  private submitSendText(): void {
    const target = this.sendTextTarget;
    if (!target) {
      return;
    }
    const trimmed = this.sendTextDraft.trim();
    if (trimmed.length === 0 || trimmed.length > 65536) {
      this.sendTextError = t('text.invalid');
      return;
    }
    const ok = remote.sendFileText(target.id, trimmed);
    if (ok) {
      haptics.success();
      this.sendTextTarget = undefined;
      this.sendTextDraft = '';
      this.sendTextError = '';
      this.onShowNotice(t('files.sending'));
    } else {
      this.sendTextError = t('text.actionFailed');
    }
  }

  @Builder
  private pullHeaderBuilder(): void {
    Row({ space: 8 }) {
      LoadingProgress()
        .width(15)
        .height(15)
        .color(this.palette().label2)
      Text(this.refreshLabel())
        .fontSize(12.5)
        .fontWeight(FontWeight.Medium)
        .fontColor(this.palette().label2)
    }
    .width('100%')
    .height(44)
    .justifyContent(FlexAlign.Center)
    .alignItems(VerticalAlign.Center)
  }

  @Builder
  private sectionHeaderBuilder(isOfflineSec: boolean, forceZero: boolean = false): void {
    Row() {
      Text(this.sectionTitle(isOfflineSec))
        .fontSize(12.5)
        .fontWeight(FontWeight.Medium)
        .letterSpacing(0.1)
        .fontColor(this.palette().label2)
        .maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .layoutWeight(1)

      Text(countDevices(forceZero ? 0 : this.sectionDevices(isOfflineSec).length))
        .fontSize(11.5)
        .fontWeight(FontWeight.Medium)
        .fontColor(this.palette().label3)
        .maxLines(1)
    }
    .width('100%')
    .padding({ left: 14, right: 14 })
    .alignItems(VerticalAlign.Center)
  }

  @Builder
  private renderDeviceRow(deviceId: string, fallback: DeviceInfo, isCard: boolean, isOfflineSec: boolean): void {
    DeviceRow({
      device: this.findDevice(deviceId, fallback),
      isCardLayout: isCard,
      isOfflineSection: isOfflineSec,
      onConnect: (d: DeviceInfo) => {
        this.onConnect(d);
      },
      onRemember: (d: DeviceInfo) => {
        remote.rememberDevice(d.id);
      },
      onForget: (d: DeviceInfo) => {
        remote.forgetDevice(d.id);
      },
      onAgree: (d: DeviceInfo) => {
        remote.agreeRemember(d.id);
      },
      onRefuse: (d: DeviceInfo) => {
        remote.refuseRemember(d.id);
      },
      onCancelAsk: (d: DeviceInfo) => {
        remote.cancelRemember(d.id);
      },
      onRetry: (d: DeviceInfo) => {
        remote.retryDevice(d.id);
        this.onShowNotice(t('devices.rechecking'));
      },
      onRename: (d: DeviceInfo, alias: string) => {
        remote.renameDevice(d.id, alias);
      },
      onSendFiles: (d: DeviceInfo) => {
        this.handleSendFiles(d);
      },
      onSendText: (d: DeviceInfo) => {
        this.openSendTextDialog(d);
      },
    })
  }

  @Builder
  private deviceSectionBuilder(isOfflineSec: boolean): void {
    Column({ space: 7 }) {
      this.sectionHeaderBuilder(isOfflineSec)

      if (this.isWide()) {
        Column({ space: 11 }) {
          ForEach(
            this.pairRows(this.sectionDevices(isOfflineSec)),
            (pair: Array<DeviceInfo>, rowIdx: number) => {
              Row({ space: 11 }) {
                Column() {
                  this.renderDeviceRow(pair[0].id, pair[0], true, isOfflineSec)
                }
                .layoutWeight(1)

                if (pair.length > 1) {
                  Column() {
                    this.renderDeviceRow(pair[1].id, pair[1], true, isOfflineSec)
                  }
                  .layoutWeight(1)
                } else {
                  Blank()
                    .layoutWeight(1)
                }
              }
              .width('100%')
              .alignItems(VerticalAlign.Top)
            },
            (pair: Array<DeviceInfo>, rowIdx: number) => `${isOfflineSec ? 'off' : 'on'}_${rowIdx}_${pair[0].id}_${pair[0].status}_${pair[0].isOnline ? 1 : 0}_${pair[0].remembered ? 1 : 0}_${pair[0].ask}_${pair[0].name}_${pair.length > 1 ? `${pair[1].id}_${pair[1].status}_${pair[1].isOnline ? 1 : 0}_${pair[1].remembered ? 1 : 0}_${pair[1].ask}_${pair[1].name}` : ''}`,
          )
        }
        .width('100%')
      } else {
        Column() {
          SectionCard({
            cornerRadius: 22,
            muted: isOfflineSec,
          }) {
            Column() {
              ForEach(
                this.sectionDevices(isOfflineSec),
                (device: DeviceInfo, idx: number) => {
                  if (idx > 0) {
                    HairlineDivider({ insetStart: 68, insetEnd: 14 })
                  }
                  this.renderDeviceRow(device.id, device, false, isOfflineSec)
                },
                (device: DeviceInfo, idx: number) => `${isOfflineSec ? 'off' : 'on'}_${idx}_${device.id}_${device.status}_${device.isOnline ? 1 : 0}_${device.remembered ? 1 : 0}_${device.ask}_${device.name}`,
              )
            }
            .width('100%')
          }
        }
        .width('100%')
      }
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
  }

  @Builder
  private emptyScanningBuilder(): void {
    Column({ space: 7 }) {
      this.sectionHeaderBuilder(false, true)

      Column() {
        SectionCard({
          cornerRadius: 22,
          padH: 18,
          padV: 24,
        }) {
          Row({ space: 10 }) {
            StatusDot({
              color: this.palette().label2,
              breathing: true,
              dotSize: 7,
            })
            Text(t('lobby.scanningEmpty'))
              .fontSize(13.5)
              .fontWeight(FontWeight.Regular)
              .fontColor(this.palette().label2)
              .maxLines(2)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
          }
          .width('100%')
          .justifyContent(FlexAlign.Center)
          .alignItems(VerticalAlign.Center)
        }
      }
      .width('100%')
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
  }

  @Builder
  private sendTextDialogBuilder(): void {
    Stack({ alignContent: Alignment.Center }) {
      Column()
        .width('100%')
        .height('100%')
        .backgroundColor(this.palette().sheetBackdrop)
        .onClick(() => {
          this.sendTextTarget = undefined;
        })

      Column({ space: 14 }) {
        Text(
          this.sendTextTarget
            ? t('text.sendTo', [this.sendTextTarget.name.length > 0 ? this.sendTextTarget.name : this.sendTextTarget.id])
            : t('files.sendText'),
        )
          .fontSize(17)
          .fontWeight(600)
          .letterSpacing(-0.2)
          .fontColor(this.palette().label)
          .width('100%')

        TextArea({
          text: this.sendTextDraft,
          placeholder: t('files.textPlaceholder'),
        })
          .width('100%')
          .height(110)
          .borderRadius(14)
          .backgroundColor(this.palette().bgField)
          .padding(12)
          .fontSize(14.5)
          .fontColor(this.palette().label)
          .placeholderColor(this.palette().label3)
          .caretColor(this.palette().accent)
          .onChange((val: string) => {
            this.sendTextDraft = val;
            if (this.sendTextError.length > 0) {
              this.sendTextError = '';
            }
          })

        if (this.sendTextError.length > 0) {
          Text(this.sendTextError)
            .fontSize(12.5)
            .fontColor(this.palette().redText)
            .width('100%')
        }

        Row({ space: 10 }) {
          Column() {
            SheetActionButton({
              text: t('common.cancel'),
              primary: false,
              onTap: () => {
                this.sendTextTarget = undefined;
              },
            })
          }
          .layoutWeight(1)

          Column() {
            SheetActionButton({
              text: t('text.send'),
              primary: true,
              enabledState: this.sendTextDraft.trim().length > 0,
              onTap: () => {
                this.submitSendText();
              },
            })
          }
          .layoutWeight(1)
        }
        .width('100%')
      }
      .width('100%')
      .constraintSize({ maxWidth: 420 })
      .margin({ left: 24, right: 24 })
      .padding(20)
      .borderRadius(24)
      .backgroundColor(this.palette().popBg)
      .border({
        width: 1,
        color: this.palette().popBorder,
        radius: 24,
      })
      .shadow({
        radius: 28,
        color: this.isDark ? '#80000000' : '#3319243E',
        offsetX: 0,
        offsetY: 10,
      })
      .onClick(() => {
        // Absorb inside dialog taps.
      })
    }
    .width('100%')
    .height('100%')
    .transition(MotionTransitions.fade(180))
  }

  build() {
    Stack({ alignContent: Alignment.Top }) {
      AmbientWallpaper()

      Column() {
        // Top Bar: 56vp height, padding left 20 / right 16, ONLY 2 buttons (+ & Settings)
        Row() {
          Text(t('lobby.title'))
            .fontSize(21)
            .fontWeight(FontWeight.Bold)
            .letterSpacing(-0.5)
            .fontColor(this.palette().label)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
            .layoutWeight(1)

          Row({ space: 8 }) {
            Stack() {
              GlassIconButton({
                symbol: RcSymbols.PLUS,
                btnSize: 36,
                iconSize: 19,
                accessibilityLabel: t('lobby.addComputerHint'),
                onTap: () => {
                  this.onOpenAdd();
                },
              })
            }
            .gesture(
              LongPressGesture({ repeat: false, duration: 450 })
                .onAction(() => {
                  haptics.medium();
                  this.onOpenScanner();
                }),
            )

            GlassIconButton({
              symbol: RcSymbols.SETTINGS,
              btnSize: 36,
              iconSize: 17.5,
              accessibilityLabel: t('common.settings'),
              onTap: () => {
                this.onOpenSettings();
              },
            })
          }
          .alignItems(VerticalAlign.Center)
        }
        .width('100%')
        .height(56)
        .padding({ left: 20, right: 16 })
        .alignItems(VerticalAlign.Center)

        // Pull-to-refresh scrollable device list (ALWAYS align Top to prevent vertical centering blank gap)
        Refresh({
          refreshing: $$this.isRefreshing,
          builder: this.pullHeaderBuilder(),
        }) {
          Scroll(this.scroller) {
            Column() {
              Column({ space: 22 }) {
                if (this.availableDevices().length === 0 && this.offlineDevices().length === 0) {
                  this.emptyScanningBuilder()
                } else {
                  if (this.availableDevices().length > 0) {
                    this.deviceSectionBuilder(false)
                  }
                  if (this.offlineDevices().length > 0) {
                    this.deviceSectionBuilder(true)
                  }
                }

                Text(t('lobby.footnote'))
                  .fontSize(12)
                  .lineHeight(17)
                  .fontColor(this.palette().label3)
                  .textAlign(TextAlign.Center)
                  .width('100%')
                  .padding({ left: 16, right: 16, top: 2 })
              }
              .width('100%')
              .constraintSize({ maxWidth: this.contentMaxWidth() })
              .padding({
                left: this.horizontalPad(),
                right: this.horizontalPad(),
                top: 8,
                bottom: Math.max(32, this.safeBottom + 28),
              })
              .justifyContent(FlexAlign.Start)
              .alignItems(HorizontalAlign.Start)
            }
            .width('100%')
            .justifyContent(FlexAlign.Start)
            .alignItems(HorizontalAlign.Center)
          }
          .width('100%')
          .height('100%')
          .align(Alignment.Top)
          .scrollBar(BarState.Off)
          .edgeEffect(EdgeEffect.Spring)
        }
        .width('100%')
        .layoutWeight(1)
        .onStateChange((state: RefreshStatus) => {
          if (this.refreshStatus !== state) {
            setTimeout(() => {
              this.refreshStatus = state;
            }, 0);
          }
        })
        .onRefreshing(() => {
          this.handleRefresh();
        })
      }
      .width('100%')
      .height('100%')
      .padding({ top: this.safeTop })

      if (this.sendTextTarget !== undefined) {
        this.sendTextDialogBuilder()
      }
    }
    .width('100%')
    .height('100%')
  }
}
