import { Want } from '@kit.AbilityKit';
import { pasteboard } from '@kit.BasicServicesKit';
import { getActiveAbilityContext } from '../../entryability/EntryAbility';
import {
  AppLanguage,
  DeviceItem,
  EasyTierRoom,
  NetworkCheckItem,
  NetworkCheckLevel,
  OwnRelay,
  ThemeMode,
} from '../model/Models';
import {
  EASYTIER_PUBLIC_PEERS,
  EasyTierPublicPeer,
  parseEasyTierCode,
  rcAppStore,
  RcAppStore,
} from '../state/RcAppStore';
import { windowEnv, WindowEnvStore } from '../state/WindowEnvStore';
import { ReleaseNotesPayload, ReleaseNotesPrefs, ReleaseNotesStore } from '../update/ReleaseNotesStore';
import { RcStrings, stringsFor } from './AppStrings';
import { AutoUnlockCredentialSheet, AutoUnlockExpandedContent } from './AutoUnlockSettingsCard';
import {
  AmbientWallpaperBackground,
  HairlineDivider,
  LiquidGlassGroup,
  LiquidRowPillButton,
  LiquidSheetButton,
  NavBackButton,
  PillButtonStyle,
  RcSwitch,
  RcSymbols,
  SectionHeader,
  StatusDot,
} from './DesignSystem';
import { createGlassBackdrop, GlassBackdrop } from './GlassBackdrop';
import { QrScannerScreen } from './QrScannerScreen';
import { ReleaseNotesOverlay } from './ReleaseNotesOverlay';
import { getRcPalette, RcPalette, RcRadii } from './Theme';

const EASYTIER_PLUGIN_REPO_URL: string = 'https://github.com/Peteroooooooo/rc-easytier-plugin';
const MAX_DEVICE_NAME_LEN: number = 32;

interface SegmentChoice {
  readonly id: string;
  readonly label: string;
}

function truncateDeviceId(id: string): string {
  if (id.length <= 16) {
    return id;
  }
  return `${id.slice(0, 8)}…${id.slice(id.length - 8)}`;
}

function copyPlainText(text: string): boolean {
  try {
    const data: pasteboard.PasteData = pasteboard.createData(pasteboard.MIMETYPE_TEXT_PLAIN, text);
    pasteboard.getSystemPasteboard().setDataSync(data);
    return true;
  } catch {
    return false;
  }
}

function netCheckLevelColor(level: NetworkCheckLevel, p: RcPalette): string {
  switch (level) {
    case NetworkCheckLevel.Ok:
      return p.greenText;
    case NetworkCheckLevel.Info:
      return p.label2;
    case NetworkCheckLevel.Warn:
      return p.warnText;
    case NetworkCheckLevel.Error:
      return p.redText;
  }
}

function defaultPublicPeerUrls(): string[] {
  const out: string[] = [];
  for (let i = 0; i < EASYTIER_PUBLIC_PEERS.length; i++) {
    out.push(EASYTIER_PUBLIC_PEERS[i].url);
  }
  return out;
}

function splitWhitespacePeers(raw: string): string[] {
  const parts: string[] = raw.split(/\s+/);
  const out: string[] = [];
  for (let i = 0; i < parts.length; i++) {
    const t: string = parts[i].trim();
    if (t.length > 0) {
      out.push(t);
    }
  }
  return out;
}

@ComponentV2
struct CompactSegmentedControl {
  @Param choices: SegmentChoice[] = [];
  @Param selectedId: string = '';
  @Param controlWidth: number = 204;
  @Event onSelect: (id: string) => void = () => {};
  @Event onHaptic: () => void = () => {};

  private env: WindowEnvStore = windowEnv;

  @Computed
  get palette(): RcPalette {
    return getRcPalette(this.env.isDark);
  }

  build() {
    Row({ space: 2 }) {
      ForEach(this.choices, (choice: SegmentChoice) => {
        Stack({ alignContent: Alignment.Center }) {
          Text(choice.label)
            .fontSize(12)
            .fontWeight(this.selectedId === choice.id ? 600 : FontWeight.Medium)
            .fontColor(this.selectedId === choice.id ? this.palette.label : this.palette.label2)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
        }
        .layoutWeight(1)
        .height(30)
        .padding({ left: 4, right: 4 })
        .borderRadius(RcRadii.pill)
        .backgroundColor(this.selectedId === choice.id ? this.palette.segThumb : '#00000000')
        .border(
          this.selectedId === choice.id
            ? { width: 0.5, color: this.palette.segThumbBorder, radius: RcRadii.pill }
            : { width: 0, color: '#00000000' },
        )
        .shadow(
          this.selectedId === choice.id && !this.env.isDark
            ? { radius: 3, color: this.palette.segThumbShadow, offsetX: 0, offsetY: 1 }
            : { radius: 0, color: '#00000000', offsetX: 0, offsetY: 0 },
        )
        .onClick(() => {
          if (this.selectedId !== choice.id) {
            this.onHaptic();
            this.onSelect(choice.id);
          }
        })
      }, (choice: SegmentChoice) => `${choice.id}_${choice.label}`)
    }
    .width(this.controlWidth)
    .height(36)
    .padding(3)
    .borderRadius(RcRadii.pill)
    .backgroundColor(this.palette.segTrack)
  }
}

@ComponentV2
export struct SettingsScreen {
  @Param appVersion: string = '1.2.3';
  @Param appVersionCode: number = 123;
  @Event onBack: () => void = () => {};
  @Event onRegisterBackHandler: (handler: (() => boolean) | null) => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private scrolled: boolean = false;
  @Local private copiedId: boolean = false;
  @Local private copiedNetReport: boolean = false;
  @Local private netCollapsed: boolean = false;
  @Local private showRenameDialog: boolean = false;
  @Local private nameDraft: string = '';
  @Local private nameInputFocused: boolean = false;
  @Local private autoUnlockExpanded: boolean = false;
  @Local private editingAutoUnlockDevice: DeviceItem | null = null;

  // EasyTier form state
  @Local private easyTierExpanded: boolean = false;
  @Local private easyTierAdvancedOpen: boolean = false;
  @Local private easyTierName: string = '';
  @Local private easyTierPassword: string = '';
  @Local private easyTierShowPassword: boolean = false;
  @Local private easyTierSelectedPublic: string[] = defaultPublicPeerUrls();
  @Local private easyTierCustomPeers: string = '';
  @Local private easyTierFormError: string | null = null;
  @Local private easyTierShowSaved: boolean = false;
  @Local private showQrScannerForEasyTier: boolean = false;

  @Local private localReleaseNotes: ReleaseNotesPayload | null = null;

  private store: RcAppStore = rcAppStore;
  private env: WindowEnvStore = windowEnv;
  private scroller: Scroller = new Scroller();
  private sheetBackdrop: GlassBackdrop = createGlassBackdrop(true, 26, 1.0);
  private releaseNotesPrefs: ReleaseNotesPrefs = new ReleaseNotesPrefs();
  private copiedIdTimer: number = -1;
  private copiedNetTimer: number = -1;
  private easyTierSavedTimer: number = -1;

  aboutToAppear(): void {
    this.syncEasyTierFormFromRoom(this.store.easyTier.room);
    this.onRegisterBackHandler((): boolean => this.handleBack());
  }

  aboutToDisappear(): void {
    this.onRegisterBackHandler(null);
    if (this.copiedIdTimer >= 0) {
      clearTimeout(this.copiedIdTimer);
      this.copiedIdTimer = -1;
    }
    if (this.copiedNetTimer >= 0) {
      clearTimeout(this.copiedNetTimer);
      this.copiedNetTimer = -1;
    }
    if (this.easyTierSavedTimer >= 0) {
      clearTimeout(this.easyTierSavedTimer);
      this.easyTierSavedTimer = -1;
    }
  }

  private handleBack(): boolean {
    if (this.showQrScannerForEasyTier) {
      this.showQrScannerForEasyTier = false;
      return true;
    }
    if (this.editingAutoUnlockDevice !== null) {
      this.editingAutoUnlockDevice = null;
      return true;
    }
    if (this.easyTierAdvancedOpen) {
      this.easyTierAdvancedOpen = false;
      return true;
    }
    if (this.showRenameDialog) {
      this.showRenameDialog = false;
      return true;
    }
    if (this.localReleaseNotes !== null) {
      this.localReleaseNotes = null;
      return true;
    }
    return false;
  }

  @Monitor('store.networkCheck')
  onNetworkCheckChanged(): void {
    if (this.store.networkCheck.kind === 'running' || this.store.networkCheck.kind === 'done') {
      this.netCollapsed = false;
    }
  }

  @Monitor('store.easyTier')
  onEasyTierStateChanged(): void {
    this.syncEasyTierFormFromRoom(this.store.easyTier.room);
  }

  private syncEasyTierFormFromRoom(room: EasyTierRoom | null): void {
    if (room === null) {
      this.easyTierName = '';
      this.easyTierPassword = '';
      this.easyTierSelectedPublic = defaultPublicPeerUrls();
      this.easyTierCustomPeers = '';
      this.easyTierFormError = null;
      return;
    }
    this.easyTierName = room.name;
    this.easyTierPassword = room.password;
    const presetSet: Set<string> = new Set<string>(defaultPublicPeerUrls());
    const savedSet: Set<string> = new Set<string>(room.peers);
    const selectedPub: string[] = [];
    for (let i = 0; i < EASYTIER_PUBLIC_PEERS.length; i++) {
      const url: string = EASYTIER_PUBLIC_PEERS[i].url;
      if (savedSet.has(url)) {
        selectedPub.push(url);
      }
    }
    const customList: string[] = [];
    for (let i = 0; i < room.peers.length; i++) {
      const peer: string = room.peers[i];
      if (!presetSet.has(peer)) {
        customList.push(peer);
      }
    }
    this.easyTierSelectedPublic = selectedPub;
    this.easyTierCustomPeers = customList.join('\n');
    this.easyTierFormError = null;
  }

  private collectEasyTierPeers(): string[] {
    const out: string[] = [];
    const seen: Set<string> = new Set<string>();
    for (let i = 0; i < EASYTIER_PUBLIC_PEERS.length; i++) {
      const url: string = EASYTIER_PUBLIC_PEERS[i].url;
      if (this.easyTierSelectedPublic.indexOf(url) >= 0 && !seen.has(url)) {
        seen.add(url);
        out.push(url);
      }
    }
    const custom: string[] = splitWhitespacePeers(this.easyTierCustomPeers);
    for (let i = 0; i < custom.length; i++) {
      if (!seen.has(custom[i])) {
        seen.add(custom[i]);
        out.push(custom[i]);
      }
    }
    return out;
  }

  private togglePublicPeer(url: string): void {
    const next: string[] = [];
    let found: boolean = false;
    for (let i = 0; i < this.easyTierSelectedPublic.length; i++) {
      if (this.easyTierSelectedPublic[i] === url) {
        found = true;
      } else {
        next.push(this.easyTierSelectedPublic[i]);
      }
    }
    if (!found) {
      next.push(url);
    }
    this.easyTierSelectedPublic = next;
    this.easyTierFormError = null;
  }

  private triggerEasyTierSavedBadge(): void {
    this.easyTierShowSaved = true;
    if (this.easyTierSavedTimer >= 0) {
      clearTimeout(this.easyTierSavedTimer);
    }
    this.easyTierSavedTimer = setTimeout((): void => {
      this.easyTierSavedTimer = -1;
      this.easyTierShowSaved = false;
    }, 1500);
  }

  private openEasyTierRepo(): void {
    const ctx = getActiveAbilityContext();
    if (ctx === undefined) {
      return;
    }
    const want: Want = {
      action: 'ohos.want.action.viewData',
      entities: ['entity.system.browsable'],
      uri: EASYTIER_PLUGIN_REPO_URL,
    };
    ctx.startAbility(want).catch(() => {});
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
  get isCompact(): boolean {
    return this.env.windowWidthVp < 360;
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
  get displayDeviceName(): string {
    const custom: string = this.store.customName.trim();
    if (custom.length > 0) {
      return custom;
    }
    return this.store.modelName.length > 0 ? this.store.modelName : 'HarmonyOS';
  }

  @Computed
  get hasPrimaryRelay(): boolean {
    for (let i = 0; i < this.store.ownRelays.length; i++) {
      if (this.store.ownRelays[i].primary) {
        return true;
      }
    }
    return false;
  }

  @Computed
  get themeChoices(): SegmentChoice[] {
    return [
      { id: ThemeMode.System, label: this.strings.themeSystem },
      { id: ThemeMode.Light, label: this.strings.themeLight },
      { id: ThemeMode.Dark, label: this.strings.themeDark },
    ];
  }

  @Computed
  get langChoices(): SegmentChoice[] {
    return [
      { id: AppLanguage.System, label: this.strings.langSystem },
      { id: AppLanguage.Zh, label: this.strings.langZh },
      { id: AppLanguage.En, label: this.strings.langEn },
    ];
  }

  @Computed
  get totalEasyTierPeerCount(): number {
    return this.collectEasyTierPeers().length;
  }

  @Computed
  get easyTierSubtitle(): string {
    const en: boolean = this.strings.isEn;
    if (!this.store.easyTier.installed) {
      return en ? 'Unavailable on HarmonyOS' : '鸿蒙版暂不支持';
    }
    if (this.store.easyTier.enabled) {
      const room: EasyTierRoom | null = this.store.easyTier.room;
      if (room !== null && room.name.trim().length > 0) {
        return room.name;
      }
      return en ? 'On' : '已开启';
    }
    return en ? 'Off' : '未启用';
  }

  @Computed
  get autoUnlockSubtitle(): string {
    const en: boolean = this.strings.isEn;
    const count: number = this.store.unlockVaultMeta.size;
    if (count > 0) {
      return en ? `${count} saved` : `已配置 ${count} 台`;
    }
    return en ? 'Not configured' : '未配置';
  }

  private copyDeviceId(): void {
    if (this.store.localDeviceId.length === 0) {
      return;
    }
    if (copyPlainText(this.store.localDeviceId)) {
      this.copiedId = true;
      if (this.copiedIdTimer >= 0) {
        clearTimeout(this.copiedIdTimer);
      }
      this.copiedIdTimer = setTimeout((): void => {
        this.copiedIdTimer = -1;
        this.copiedId = false;
      }, 1500);
    }
  }

  private copyNetworkReport(plainText: string): void {
    if (copyPlainText(plainText)) {
      this.copiedNetReport = true;
      if (this.copiedNetTimer >= 0) {
        clearTimeout(this.copiedNetTimer);
      }
      this.copiedNetTimer = setTimeout((): void => {
        this.copiedNetTimer = -1;
        this.copiedNetReport = false;
      }, 1500);
    }
  }

  private openReleaseNotesModal(): void {
    const payload: ReleaseNotesPayload | null = ReleaseNotesStore.currentNotes(
      this.releaseNotesPrefs,
      this.appVersion,
      this.appVersionCode,
      this.strings.isEn,
    );
    if (payload !== null) {
      this.localReleaseNotes = payload;
    } else {
      this.store.showToast(`v${this.appVersion} (${this.appVersionCode})`);
    }
  }

  private saveDeviceName(): void {
    this.store.setCustomName(this.nameDraft.trim());
    this.showRenameDialog = false;
  }

  @Builder
  private buildTopBar(): void {
    Column() {
      Row({ space: 8 }) {
        NavBackButton({
          compact: false,
          accessibilityLabel: this.strings.back,
          onAction: () => {
            this.onBack();
          },
          onHaptic: () => this.onHaptic(),
        })

        Text(this.strings.settings)
          .fontSize(18)
          .fontWeight(600)
          .fontColor(this.palette.label)
          .letterSpacing(-0.2)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .layoutWeight(1)
      }
      .width('100%')
      .constraintSize({ maxWidth: this.maxContentWidth })
      .height(56)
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

  // ---- Section 1: This Device ----

  @Builder
  private buildThisDeviceSection(): void {
    Column({ space: 8 }) {
      SectionHeader({ title: this.strings.secThisDevice, darkOverlay: false })

      LiquidGlassGroup({ cornerRadius: RcRadii.card }) {
        // Device Name row
        Row({ space: 10 }) {
          Text(this.strings.deviceNameLabel)
            .fontSize(15)
            .fontWeight(FontWeight.Medium)
            .fontColor(this.palette.label)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
            .layoutWeight(1)

          Text(this.displayDeviceName)
            .fontSize(14.5)
            .fontColor(this.palette.label2)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
            .constraintSize({ maxWidth: 180 })
            .textAlign(TextAlign.End)

          SymbolGlyph(RcSymbols.CHEVRON_RIGHT)
            .fontSize(16)
            .fontColor([this.palette.label3])
            .renderingStrategy(SymbolRenderingStrategy.SINGLE)
        }
        .width('100%')
        .constraintSize({ minHeight: 52 })
        .padding({ left: 16, right: 16, top: 10, bottom: 10 })
        .alignItems(VerticalAlign.Center)
        .onClick(() => {
          this.onHaptic();
          this.nameDraft = this.store.customName;
          this.showRenameDialog = true;
        })

        // Device ID row (hidden when blank)
        if (this.store.localDeviceId.trim().length > 0) {
          HairlineDivider({ insetStart: 16, insetEnd: 0, darkOverlay: false })

          Row({ space: 10 }) {
            Text(this.strings.deviceIdLabel)
              .fontSize(15)
              .fontWeight(FontWeight.Medium)
              .fontColor(this.palette.label)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
              .layoutWeight(1)

            if (this.copiedId) {
              Row({ space: 4 }) {
                SymbolGlyph(RcSymbols.CHECK)
                  .fontSize(14)
                  .fontColor([this.palette.greenText])
                  .renderingStrategy(SymbolRenderingStrategy.SINGLE)
                Text(this.strings.isEn ? 'Copied' : '已复制')
                  .fontSize(13.5)
                  .fontWeight(600)
                  .fontColor(this.palette.greenText)
                  .maxLines(1)
              }
              .alignItems(VerticalAlign.Center)
              .transition(TransitionEffect.OPACITY.animation({ duration: 150, curve: Curve.EaseOut }))
            } else {
              Text(truncateDeviceId(this.store.localDeviceId))
                .fontSize(14)
                .fontFamily('monospace')
                .fontColor(this.palette.label2)
                .maxLines(1)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
                .transition(TransitionEffect.OPACITY.animation({ duration: 150, curve: Curve.EaseOut }))
            }
          }
          .width('100%')
          .constraintSize({ minHeight: 52 })
          .padding({ left: 16, right: 16, top: 10, bottom: 10 })
          .alignItems(VerticalAlign.Center)
          .onClick(() => {
            this.onHaptic();
            this.copyDeviceId();
          })
        }
      }
    }
    .width('100%')
  }

  // ---- Section 2: Appearance & Language ----

  @Builder
  private buildAppearanceSection(): void {
    Column({ space: 8 }) {
      SectionHeader({ title: this.strings.secAppearance, darkOverlay: false })

      LiquidGlassGroup({ cornerRadius: RcRadii.card }) {
        Row({ space: 10 }) {
          Text(this.strings.themeTitle)
            .fontSize(15)
            .fontWeight(FontWeight.Medium)
            .fontColor(this.palette.label)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
            .layoutWeight(1)

          CompactSegmentedControl({
            choices: this.themeChoices,
            selectedId: this.store.themeMode,
            controlWidth: this.isCompact ? 188 : 204,
            onSelect: (id: string) => {
              this.store.setThemeMode(id as ThemeMode);
            },
            onHaptic: () => this.onHaptic(),
          })
        }
        .width('100%')
        .constraintSize({ minHeight: 52 })
        .padding({ left: 16, right: 16, top: 8, bottom: 8 })
        .alignItems(VerticalAlign.Center)

        HairlineDivider({ insetStart: 16, insetEnd: 0, darkOverlay: false })

        Row({ space: 10 }) {
          Text(this.strings.langTitle)
            .fontSize(15)
            .fontWeight(FontWeight.Medium)
            .fontColor(this.palette.label)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
            .layoutWeight(1)

          CompactSegmentedControl({
            choices: this.langChoices,
            selectedId: this.store.appLanguage,
            controlWidth: this.isCompact ? 188 : 204,
            onSelect: (id: string) => {
              this.store.setAppLanguage(id as AppLanguage);
            },
            onHaptic: () => this.onHaptic(),
          })
        }
        .width('100%')
        .constraintSize({ minHeight: 52 })
        .padding({ left: 16, right: 16, top: 8, bottom: 8 })
        .alignItems(VerticalAlign.Center)
      }
    }
    .width('100%')
  }

  // ---- Section 3: Primary Relay ----

  @Builder
  private buildPrimaryRelaySection(): void {
    if (this.store.ownRelays.length > 0) {
      Column({ space: 8 }) {
        SectionHeader({ title: this.strings.secPrimaryRelay, darkOverlay: false })

        LiquidGlassGroup({ cornerRadius: RcRadii.card }) {
          Row({ space: 10 }) {
            Text(this.strings.relayAuto)
              .fontSize(15)
              .fontWeight(FontWeight.Medium)
              .fontColor(this.palette.label)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
              .layoutWeight(1)

            if (!this.hasPrimaryRelay) {
              SymbolGlyph(RcSymbols.CHECK)
                .fontSize(16)
                .fontColor([this.palette.accent])
                .renderingStrategy(SymbolRenderingStrategy.SINGLE)
            }
          }
          .width('100%')
          .constraintSize({ minHeight: 52 })
          .padding({ left: 16, right: 16, top: 10, bottom: 10 })
          .alignItems(VerticalAlign.Center)
          .onClick(() => {
            if (this.hasPrimaryRelay) {
              this.onHaptic();
              this.store.setPrimaryRelay('');
            }
          })

          ForEach(this.store.ownRelays, (relay: OwnRelay) => {
            Column() {
              HairlineDivider({ insetStart: 16, insetEnd: 0, darkOverlay: false })
              Row({ space: 10 }) {
                Text(relay.host)
                  .fontSize(15)
                  .fontWeight(FontWeight.Medium)
                  .fontColor(this.palette.label)
                  .maxLines(1)
                  .textOverflow({ overflow: TextOverflow.Ellipsis })
                  .layoutWeight(1)

                if (relay.primary) {
                  SymbolGlyph(RcSymbols.CHECK)
                    .fontSize(16)
                    .fontColor([this.palette.accent])
                    .renderingStrategy(SymbolRenderingStrategy.SINGLE)
                }
              }
              .width('100%')
              .constraintSize({ minHeight: 52 })
              .padding({ left: 16, right: 16, top: 10, bottom: 10 })
              .alignItems(VerticalAlign.Center)
              .onClick(() => {
                if (!relay.primary) {
                  this.onHaptic();
                  this.store.setPrimaryRelay(relay.url);
                }
              })
            }
            .width('100%')
          }, (relay: OwnRelay) => `${relay.url}_${relay.primary ? 1 : 0}_${relay.host}`)
        }
      }
      .width('100%')
    }
  }

  // ---- Section 4: Network ----

  @Builder
  private buildNetworkSection(): void {
    Column({ space: 8 }) {
      SectionHeader({ title: this.strings.secNetwork, darkOverlay: false })

      LiquidGlassGroup({ cornerRadius: RcRadii.card }) {
        Column() {
          Row({ space: 10 }) {
            Column({ space: 2 }) {
              Text(this.strings.netCheckTitle)
                .fontSize(15)
                .fontWeight(FontWeight.Medium)
                .fontColor(this.palette.label)
                .maxLines(1)
                .textOverflow({ overflow: TextOverflow.Ellipsis })

              if (this.store.networkCheck.kind === 'running') {
                Text(this.strings.netCheckRunning)
                  .fontSize(12.5)
                  .fontColor(this.palette.label2)
                  .lineHeight(17)
                  .maxLines(1)
                  .textOverflow({ overflow: TextOverflow.Ellipsis })
              } else if (this.store.networkCheck.kind === 'done') {
                Text(
                  `${this.store.networkCheck.report.summary} · ${(this.store.networkCheck.report.elapsedMs / 1000).toFixed(1)}s`,
                )
                  .fontSize(12.5)
                  .fontColor(netCheckLevelColor(this.store.networkCheck.report.level, this.palette))
                  .lineHeight(17)
                  .maxLines(1)
                  .textOverflow({ overflow: TextOverflow.Ellipsis })
              } else if (this.store.networkCheck.kind === 'failed') {
                Text(this.strings.netCheckFailedPrefix + this.store.networkCheck.message)
                  .fontSize(12.5)
                  .fontColor(this.palette.redText)
                  .lineHeight(17)
                  .maxLines(1)
                  .textOverflow({ overflow: TextOverflow.Ellipsis })
              }
            }
            .alignItems(HorizontalAlign.Start)
            .layoutWeight(1)

            Row({ space: 8 }) {
              if (this.store.networkCheck.kind === 'idle') {
                LiquidRowPillButton({
                  text: this.strings.netCheckStart,
                  primary: false,
                  onAction: () => {
                    this.store.runNetworkDiagnosis();
                  },
                  onHaptic: () => this.onHaptic(),
                })
              } else if (this.store.networkCheck.kind === 'running') {
                LiquidRowPillButton({
                  text: this.strings.netCheckBusy,
                  primary: false,
                  isEnabled: false,
                  onAction: () => {},
                  onHaptic: () => {},
                })
              } else if (this.store.networkCheck.kind === 'done') {
                LiquidRowPillButton({
                  text: this.strings.netCheckRetest,
                  primary: false,
                  onAction: () => {
                    this.store.runNetworkDiagnosis();
                  },
                  onHaptic: () => this.onHaptic(),
                })
                if (this.store.networkCheck.report.checks.length > 0) {
                  SymbolGlyph(RcSymbols.CHEVRON_RIGHT)
                    .fontSize(16)
                    .fontColor([this.palette.label2])
                    .renderingStrategy(SymbolRenderingStrategy.SINGLE)
                    .rotate({ angle: !this.netCollapsed ? 270 : 90 })
                    .animation({ duration: 200, curve: Curve.EaseInOut })
                }
              } else {
                LiquidRowPillButton({
                  text: this.strings.retry,
                  primary: false,
                  onAction: () => {
                    this.store.runNetworkDiagnosis();
                  },
                  onHaptic: () => this.onHaptic(),
                })
              }
            }
            .alignItems(VerticalAlign.Center)
          }
          .width('100%')
          .constraintSize({ minHeight: this.store.networkCheck.kind === 'idle' ? 52 : 64 })
          .padding({ left: 16, right: 16, top: 10, bottom: 10 })
          .alignItems(VerticalAlign.Center)
          .onClick(() => {
            if (
              this.store.networkCheck.kind === 'done' &&
              this.store.networkCheck.report.checks.length > 0
            ) {
              this.onHaptic();
              this.netCollapsed = !this.netCollapsed;
            }
          })

          if (
            this.store.networkCheck.kind === 'done' &&
            this.store.networkCheck.report.checks.length > 0 &&
            !this.netCollapsed
          ) {
            Column() {
              HairlineDivider({ insetStart: 0, insetEnd: 0, darkOverlay: false })

              ForEach(this.store.networkCheck.report.checks, (item: NetworkCheckItem, idx: number) => {
                Column() {
                  if (idx > 0) {
                    HairlineDivider({ insetStart: 16, insetEnd: 0, darkOverlay: false })
                  }
                  Column() {
                    Row() {
                      StatusDot({
                        color: netCheckLevelColor(item.level, this.palette),
                        breathing: false,
                        dotSize: 7,
                      })
                      Blank().width(9)
                      Text(item.title)
                        .fontSize(14)
                        .fontWeight(FontWeight.Medium)
                        .fontColor(this.palette.label)
                        .maxLines(1)
                        .textOverflow({ overflow: TextOverflow.Ellipsis })
                        .layoutWeight(1)
                      Blank().width(8)
                      Text(item.value)
                        .fontSize(13)
                        .fontWeight(FontWeight.Medium)
                        .fontColor(netCheckLevelColor(item.level, this.palette))
                        .maxLines(1)
                    }
                    .width('100%')
                    .alignItems(VerticalAlign.Center)

                    if (item.detail.length > 0) {
                      Text(item.detail)
                        .fontSize(12)
                        .fontColor(this.palette.label2)
                        .lineHeight(17)
                        .padding({ left: 16, top: 3 })
                        .width('100%')
                    }
                  }
                  .width('100%')
                  .padding({ left: 16, right: 16, top: 11, bottom: 11 })
                  .alignItems(HorizontalAlign.Start)
                }
                .width('100%')
              }, (item: NetworkCheckItem) => item.id)

              HairlineDivider({ insetStart: 16, insetEnd: 0, darkOverlay: false })

              Row() {
                Blank()
                LiquidRowPillButton({
                  text: this.copiedNetReport ? this.strings.copiedTick : this.strings.netCheckCopyReport,
                  primary: false,
                  onAction: () => {
                    if (this.store.networkCheck.kind === 'done') {
                      this.copyNetworkReport(this.store.networkCheck.report.plainText);
                    }
                  },
                  onHaptic: () => this.onHaptic(),
                })
              }
              .width('100%')
              .padding({ left: 16, right: 16, top: 10, bottom: 10 })
              .alignItems(VerticalAlign.Center)
            }
            .width('100%')
            .backgroundColor(this.palette.bgGroupedMuted)
          }
        }
        .width('100%')
      }
    }
    .width('100%')
  }

  // ---- Section 5: Plugins (EasyTier + Auto-Unlock in single card) ----

  @Builder
  private buildPluginsSection(): void {
    Column({ space: 8 }) {
      SectionHeader({
        title: this.strings.isEn ? 'Plugins' : '插件',
        darkOverlay: false,
      })

      LiquidGlassGroup({ cornerRadius: RcRadii.card }) {
        // ---- EasyTier ----
        Column() {
          Row({ space: 10 }) {
            Column({ space: 2 }) {
              Text('EasyTier')
                .fontSize(15)
                .fontWeight(FontWeight.Medium)
                .fontColor(this.palette.label)
                .maxLines(1)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
              Text(this.easyTierSubtitle)
                .fontSize(12.5)
                .fontColor(this.store.easyTier.enabled ? this.palette.greenText : this.palette.label2)
                .lineHeight(17)
                .maxLines(1)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
            }
            .alignItems(HorizontalAlign.Start)
            .layoutWeight(1)

            if (this.store.easyTier.installed) {
              Row({ space: 8 }) {
                RcSwitch({
                  checked: this.store.easyTier.enabled,
                  darkOverlay: false,
                  onCheckedChange: async (enable: boolean) => {
                    const en: boolean = this.strings.isEn;
                    if (!enable) {
                      const ok = await this.store.setEasyTier('', false);
                      this.easyTierFormError = ok ? null : (en ? 'Could not pause EasyTier.' : '未能停用 EasyTier');
                    } else if (this.easyTierName.trim().length === 0 || this.easyTierPassword.length === 0) {
                      this.easyTierExpanded = true;
                      this.easyTierFormError = en
                        ? 'Enter room name and password, then tap Save.'
                        : '请先填写房间名和密码，再点击保存';
                    } else {
                      const ok: boolean = await this.store.saveEasyTierRoom(
                        this.easyTierName,
                        this.easyTierPassword,
                        this.collectEasyTierPeers(),
                        true,
                      );
                      this.easyTierFormError = ok
                        ? null
                        : (en
                          ? 'Could not save or apply the room. Check the room details.'
                          : '无法保存或应用房间，请检查房间配置');
                    }
                  },
                  onHaptic: () => this.onHaptic(),
                })

                SymbolGlyph(RcSymbols.CHEVRON_RIGHT)
                  .fontSize(16)
                  .fontColor([this.palette.label2])
                  .renderingStrategy(SymbolRenderingStrategy.SINGLE)
                  .rotate({ angle: this.easyTierExpanded ? 270 : 90 })
                  .animation({ duration: 200, curve: Curve.EaseInOut })
              }
              .alignItems(VerticalAlign.Center)
            }
          }
          .width('100%')
          .constraintSize({ minHeight: 64 })
          .padding({ left: 16, right: 16, top: 10, bottom: 10 })
          .alignItems(VerticalAlign.Center)
          .onClick(() => {
            if (!this.store.easyTier.installed) {
              return;
            }
            this.onHaptic();
            this.easyTierExpanded = !this.easyTierExpanded;
          })

          if (this.store.easyTier.installed && this.easyTierExpanded) {
            Column() {
              HairlineDivider({ insetStart: 0, insetEnd: 0, darkOverlay: false })

              // Room name row
              Row({ space: 10 }) {
                Text(this.strings.isEn ? 'Room name' : '房间名')
                  .fontSize(14.5)
                  .fontWeight(FontWeight.Medium)
                  .fontColor(this.palette.label)
                  .constraintSize({ minWidth: 76 })

                TextInput({
                  text: this.easyTierName,
                  placeholder: this.strings.isEn ? 'Enter room name' : '输入房间名',
                })
                  .fontSize(14.5)
                  .fontColor(this.palette.label)
                  .placeholderColor(this.palette.label3)
                  .caretColor(this.palette.accent)
                  .textAlign(TextAlign.End)
                  .backgroundColor('#00000000')
                  .padding(0)
                  .layoutWeight(1)
                  .onChange((val: string) => {
                    this.easyTierName = val.replace(/\n/g, '');
                    this.easyTierFormError = null;
                  })
              }
              .width('100%')
              .constraintSize({ minHeight: 50 })
              .padding({ left: 16, right: 16, top: 6, bottom: 6 })
              .alignItems(VerticalAlign.Center)

              HairlineDivider({ insetStart: 16, insetEnd: 0, darkOverlay: false })

              // Room password row
              Row({ space: 10 }) {
                Text(this.strings.isEn ? 'Password' : '房间密码')
                  .fontSize(14.5)
                  .fontWeight(FontWeight.Medium)
                  .fontColor(this.palette.label)
                  .constraintSize({ minWidth: 76 })

                TextInput({
                  text: this.easyTierPassword,
                  placeholder: this.strings.isEn ? 'Enter password' : '输入房间密码',
                })
                  .type(this.easyTierShowPassword ? InputType.Normal : InputType.Password)
                  .showPasswordIcon(false)
                  .fontSize(14.5)
                  .fontColor(this.palette.label)
                  .placeholderColor(this.palette.label3)
                  .caretColor(this.palette.accent)
                  .textAlign(TextAlign.End)
                  .backgroundColor('#00000000')
                  .padding(0)
                  .layoutWeight(1)
                  .onChange((val: string) => {
                    this.easyTierPassword = val.replace(/\n/g, '');
                    this.easyTierFormError = null;
                  })

                Stack({ alignContent: Alignment.Center }) {
                  SymbolGlyph(this.easyTierShowPassword ? RcSymbols.EYE_SLASH : $r('sys.symbol.eye'))
                    .fontSize(18)
                    .fontColor([this.palette.label2])
                    .renderingStrategy(SymbolRenderingStrategy.SINGLE)
                }
                .width(34)
                .height(34)
                .borderRadius(17)
                .onClick(() => {
                  this.onHaptic();
                  this.easyTierShowPassword = !this.easyTierShowPassword;
                })
              }
              .width('100%')
              .constraintSize({ minHeight: 50 })
              .padding({ left: 16, right: 10, top: 6, bottom: 6 })
              .alignItems(VerticalAlign.Center)

              if (this.easyTierFormError !== null) {
                Text(this.easyTierFormError)
                  .fontSize(12)
                  .fontColor(this.palette.redText)
                  .lineHeight(16)
                  .width('100%')
                  .padding({ left: 16, right: 16, bottom: 8 })
              }

              HairlineDivider({ insetStart: 16, insetEnd: 0, darkOverlay: false })

              // Advanced Nodes row
              Row({ space: 8 }) {
                Text(this.strings.isEn ? 'Advanced Nodes' : '高级节点')
                  .fontSize(14.5)
                  .fontWeight(FontWeight.Medium)
                  .fontColor(this.palette.label)
                  .layoutWeight(1)

                Text(
                  this.strings.isEn
                    ? `${this.totalEasyTierPeerCount} selected`
                    : `已选 ${this.totalEasyTierPeerCount} 个`,
                )
                  .fontSize(13)
                  .fontColor(this.palette.label2)
                  .maxLines(1)

                SymbolGlyph(RcSymbols.CHEVRON_RIGHT)
                  .fontSize(16)
                  .fontColor([this.palette.label3])
                  .renderingStrategy(SymbolRenderingStrategy.SINGLE)
              }
              .width('100%')
              .constraintSize({ minHeight: 48 })
              .padding({ left: 16, right: 16, top: 8, bottom: 8 })
              .alignItems(VerticalAlign.Center)
              .onClick(() => {
                this.onHaptic();
                this.easyTierAdvancedOpen = true;
              })

              HairlineDivider({ insetStart: 16, insetEnd: 0, darkOverlay: false })

              // Action bar: Scan QR left, Saved + Save right
              Row({ space: 8 }) {
                LiquidRowPillButton({
                  text: this.strings.isEn ? 'Scan QR' : '扫码同步',
                  primary: false,
                  onAction: () => {
                    this.showQrScannerForEasyTier = true;
                  },
                  onHaptic: () => this.onHaptic(),
                })

                Blank()

                if (this.easyTierShowSaved) {
                  Text(this.strings.isEn ? 'Saved' : '已保存')
                    .fontSize(12)
                    .fontWeight(600)
                    .fontColor(this.palette.greenText)
                    .transition(TransitionEffect.OPACITY.animation({ duration: 150, curve: Curve.EaseOut }))
                }

                LiquidRowPillButton({
                  text: this.strings.isEn ? 'Save' : '保存',
                  pillStyle: PillButtonStyle.Primary,
                  onAction: async () => {
                    this.easyTierShowSaved = false;
                    const ok: boolean = await this.store.saveEasyTierRoom(
                      this.easyTierName,
                      this.easyTierPassword,
                      this.collectEasyTierPeers(),
                      this.store.easyTier.enabled,
                    );
                    if (ok) {
                      this.easyTierFormError = null;
                      this.triggerEasyTierSavedBadge();
                    } else {
                      this.easyTierShowSaved = false;
                      this.easyTierFormError = this.strings.isEn
                        ? 'Could not save the room. Check the room details.'
                        : '无法保存房间，请检查房间配置';
                    }
                  },
                  onHaptic: () => this.onHaptic(),
                })
              }
              .width('100%')
              .padding({ left: 16, right: 16, top: 10, bottom: 10 })
              .alignItems(VerticalAlign.Center)
            }
            .width('100%')
            .backgroundColor(this.palette.bgGroupedMuted)
          }
        }
        .width('100%')

        HairlineDivider({ insetStart: 16, insetEnd: 0, darkOverlay: false })

        // ---- Auto-Unlock ----
        Column() {
          Row({ space: 10 }) {
            Column({ space: 2 }) {
              Text(this.strings.isEn ? 'Auto-Unlock' : '自动解锁')
                .fontSize(15)
                .fontWeight(FontWeight.Medium)
                .fontColor(this.palette.label)
                .maxLines(1)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
              Text(this.autoUnlockSubtitle)
                .fontSize(12.5)
                .fontColor(this.store.unlockVaultMeta.size > 0 ? this.palette.greenText : this.palette.label2)
                .lineHeight(17)
                .maxLines(1)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
            }
            .alignItems(HorizontalAlign.Start)
            .layoutWeight(1)

            SymbolGlyph(RcSymbols.CHEVRON_RIGHT)
              .fontSize(16)
              .fontColor([this.palette.label2])
              .renderingStrategy(SymbolRenderingStrategy.SINGLE)
              .rotate({ angle: this.autoUnlockExpanded ? 270 : 90 })
              .animation({ duration: 200, curve: Curve.EaseInOut })
          }
          .width('100%')
          .constraintSize({ minHeight: 64 })
          .padding({ left: 16, right: 16, top: 10, bottom: 10 })
          .alignItems(VerticalAlign.Center)
          .onClick(() => {
            this.onHaptic();
            this.autoUnlockExpanded = !this.autoUnlockExpanded;
          })

          if (this.autoUnlockExpanded) {
            Column() {
              HairlineDivider({ insetStart: 0, insetEnd: 0, darkOverlay: false })
              AutoUnlockExpandedContent({
                devices: this.store.devices,
                vaultMeta: this.store.unlockVaultMeta,
                darkOverlay: false,
                onSelectDevice: (device: DeviceItem) => {
                  this.editingAutoUnlockDevice = device;
                },
                onSetAuto: (hostId: string, auto: boolean) => {
                  this.store.setUnlockAuto(hostId, auto);
                },
                onHaptic: () => this.onHaptic(),
              })
            }
            .width('100%')
            .backgroundColor(this.palette.bgGroupedMuted)
          }
        }
        .width('100%')
      }
    }
    .width('100%')
  }

  // ---- Section 6: About ----

  @Builder
  private buildAboutSection(): void {
    Column({ space: 8 }) {
      SectionHeader({ title: this.strings.secAbout, darkOverlay: false })

      LiquidGlassGroup({ cornerRadius: RcRadii.card }) {
        Row({ space: 10 }) {
          Column({ space: 2 }) {
            Text('Remote Control')
              .fontSize(15)
              .fontWeight(FontWeight.Medium)
              .fontColor(this.palette.label)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
            Text(`v${this.appVersion}`)
              .fontSize(12.5)
              .fontColor(this.palette.label2)
              .lineHeight(17)
              .maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
          }
          .alignItems(HorizontalAlign.Start)
          .layoutWeight(1)
        }
        .width('100%')
        .constraintSize({ minHeight: 64 })
        .padding({ left: 16, right: 16, top: 10, bottom: 10 })
        .alignItems(VerticalAlign.Center)
        .onClick(() => {
          this.onHaptic();
          this.openReleaseNotesModal();
        })
      }
    }
    .width('100%')
  }

  // ---- Centered Device Name Edit Dialog (Android parity) ----

  @Builder
  private buildRenameDialog(): void {
    if (this.showRenameDialog) {
      Stack({ alignContent: Alignment.Center }) {
        Column()
          .width('100%')
          .height('100%')
          .backgroundColor(this.palette.sheetBackdrop)
          .onClick(() => {
            this.showRenameDialog = false;
          })

        Column({ space: 14 }) {
          Text(this.strings.deviceNameLabel)
            .fontSize(17)
            .fontWeight(600)
            .fontColor(this.palette.label)
            .letterSpacing(-0.2)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
            .width('100%')

          TextInput({
            text: this.nameDraft,
            placeholder: this.store.modelName.length > 0 ? this.store.modelName : 'HarmonyOS',
          })
            .fontSize(15)
            .fontColor(this.palette.label)
            .placeholderColor(this.palette.label3)
            .caretColor(this.palette.accent)
            .backgroundColor(this.palette.bgField)
            .borderRadius(14)
            .border(
              this.nameInputFocused
                ? { width: 1.25, color: this.palette.accent, radius: 14 }
                : { width: 0, color: '#00000000' },
            )
            .height(46)
            .padding({ left: 14, right: 14 })
            .maxLength(MAX_DEVICE_NAME_LEN)
            .enterKeyType(EnterKeyType.Done)
            .width('100%')
            .onFocus(() => {
              this.nameInputFocused = true;
            })
            .onBlur(() => {
              this.nameInputFocused = false;
            })
            .onChange((val: string) => {
              this.nameDraft = val.replace(/\n/g, '').slice(0, MAX_DEVICE_NAME_LEN);
            })
            .onSubmit(() => {
              this.saveDeviceName();
            })

          Row({ space: 10 }) {
            Column() {
              LiquidSheetButton({
                text: this.strings.cancel,
                primary: false,
                onAction: () => {
                  this.showRenameDialog = false;
                },
                onHaptic: () => this.onHaptic(),
              })
            }
            .layoutWeight(1)

            Column() {
              LiquidSheetButton({
                text: this.strings.isEn ? 'Save' : '保存',
                primary: true,
                onAction: () => {
                  this.saveDeviceName();
                },
                onHaptic: () => this.onHaptic(),
              })
            }
            .layoutWeight(1)
          }
          .width('100%')
        }
        .width('100%')
        .constraintSize({ maxWidth: 420 })
        .padding(20)
        .borderRadius(24)
        .backgroundColor(this.palette.popBg)
        .border({ width: 1, color: this.palette.popBorder, radius: 24 })
        .margin({ left: 24, right: 24 })
      }
      .width('100%')
      .height('100%')
    }
  }

  // ---- EasyTier Advanced Nodes Bottom Sheet ----

  @Builder
  private buildEasyTierAdvancedNodesSheet(): void {
    if (this.easyTierAdvancedOpen) {
      Stack({ alignContent: Alignment.Bottom }) {
        Column()
          .width('100%')
          .height('100%')
          .backgroundColor(this.palette.sheetBackdrop)
          .onClick(() => {
            this.easyTierAdvancedOpen = false;
          })

        Column() {
          // Drag handle
          Column()
            .width(36)
            .height(4.5)
            .borderRadius(3)
            .backgroundColor(this.palette.label3)
            .opacity(0.55)
            .margin({ top: 10, bottom: 4 })

          Scroll() {
            Column({ space: 14 }) {
              // Header: title + Reset + Close
              Row({ space: 12 }) {
                Text(this.strings.isEn ? 'Advanced Nodes' : '高级节点')
                  .fontSize(18)
                  .fontWeight(FontWeight.Bold)
                  .fontColor(this.palette.label)
                  .letterSpacing(-0.2)
                  .layoutWeight(1)

                Text(this.strings.isEn ? 'Reset' : '恢复默认')
                  .fontSize(13)
                  .fontWeight(FontWeight.Medium)
                  .fontColor(this.palette.accent)
                  .onClick(() => {
                    this.onHaptic();
                    this.easyTierSelectedPublic = defaultPublicPeerUrls();
                    this.easyTierCustomPeers = '';
                    this.easyTierFormError = null;
                  })

                Stack({ alignContent: Alignment.Center }) {
                  SymbolGlyph(RcSymbols.CLOSE)
                    .fontSize(14)
                    .fontColor([this.palette.label2])
                    .renderingStrategy(SymbolRenderingStrategy.SINGLE)
                }
                .width(30)
                .height(30)
                .borderRadius(15)
                .backgroundColor(this.palette.bgField)
                .onClick(() => {
                  this.onHaptic();
                  this.easyTierAdvancedOpen = false;
                })
              }
              .width('100%')
              .alignItems(VerticalAlign.Center)

              // Public peers (multi-select chips)
              Column({ space: 8 }) {
                Text(this.strings.isEn ? 'Public peers' : '公共节点（多选）')
                  .fontSize(12.5)
                  .fontWeight(FontWeight.Medium)
                  .fontColor(this.palette.label2)
                  .width('100%')

                Flex({ wrap: FlexWrap.Wrap }) {
                  ForEach(Array.from(EASYTIER_PUBLIC_PEERS), (preset: EasyTierPublicPeer) => {
                    Stack({ alignContent: Alignment.Center }) {
                      Text(this.strings.isEn ? preset.labelEn : preset.labelZh)
                        .fontSize(12.5)
                        .fontWeight(
                          this.easyTierSelectedPublic.indexOf(preset.url) >= 0
                            ? 600
                            : FontWeight.Medium,
                        )
                        .fontColor(
                          this.easyTierSelectedPublic.indexOf(preset.url) >= 0
                            ? this.palette.accent
                            : this.palette.label2,
                        )
                        .maxLines(1)
                    }
                    .padding({ left: 12, right: 12, top: 7, bottom: 7 })
                    .margin({ right: 8, bottom: 8 })
                    .borderRadius(RcRadii.pill)
                    .backgroundColor(
                      this.easyTierSelectedPublic.indexOf(preset.url) >= 0
                        ? this.palette.accentTint
                        : this.palette.bgField,
                    )
                    .border({
                      width: 0.75,
                      color: this.easyTierSelectedPublic.indexOf(preset.url) >= 0
                        ? this.palette.accent
                        : this.palette.chipBorder,
                      radius: RcRadii.pill,
                    })
                    .onClick(() => {
                      this.onHaptic();
                      this.togglePublicPeer(preset.url);
                    })
                  }, (preset: EasyTierPublicPeer) => preset.url)
                }
                .width('100%')
              }
              .width('100%')
              .alignItems(HorizontalAlign.Start)

              // Custom peers multiline input
              Column({ space: 8 }) {
                Text(
                  this.strings.isEn
                    ? 'Custom peers (optional, one per line or space-separated)'
                    : '自定义节点（可选，每行或空格分隔）',
                )
                  .fontSize(12.5)
                  .fontWeight(FontWeight.Medium)
                  .fontColor(this.palette.label2)
                  .width('100%')

                TextArea({
                  text: this.easyTierCustomPeers,
                  placeholder: 'tcp://your-node.example:11010',
                })
                  .fontSize(12.5)
                  .fontFamily('monospace')
                  .fontColor(this.palette.label)
                  .placeholderColor(this.palette.label3)
                  .caretColor(this.palette.accent)
                  .backgroundColor(this.palette.bgField)
                  .borderRadius(14)
                  .padding({ left: 12, right: 12, top: 10, bottom: 10 })
                  .constraintSize({ minHeight: 72 })
                  .width('100%')
                  .onChange((val: string) => {
                    this.easyTierCustomPeers = val;
                    this.easyTierFormError = null;
                  })
              }
              .width('100%')
              .alignItems(HorizontalAlign.Start)

              // Proxy footnote + GitHub link
              Row({ space: 12 }) {
                Text(
                  this.strings.isEn
                    ? 'Bypass loopback traffic in your proxy. Restart app after reinstall.'
                    : '请让回环流量绕过代理。重装插件后需重启应用生效。',
                )
                  .fontSize(11.5)
                  .fontColor(this.palette.label3)
                  .lineHeight(16)
                  .layoutWeight(1)

                Text('GitHub ↗')
                  .fontSize(12.5)
                  .fontWeight(FontWeight.Medium)
                  .fontColor(this.palette.accent)
                  .onClick(() => {
                    this.onHaptic();
                    this.openEasyTierRepo();
                  })
              }
              .width('100%')
              .alignItems(VerticalAlign.Center)

              // Done button
              LiquidSheetButton({
                text: this.strings.isEn ? 'Done' : '完成',
                primary: true,
                onAction: () => {
                  this.easyTierAdvancedOpen = false;
                },
                onHaptic: () => this.onHaptic(),
              })
            }
            .width('100%')
            .padding({ left: 20, right: 20, top: 6, bottom: this.env.safeBottom + 20 })
          }
          .scrollBar(BarState.Off)
          .constraintSize({ maxHeight: Math.max(320, this.env.windowHeightVp * 0.78) })
        }
        .width('100%')
        .constraintSize({ maxWidth: 640 })
        .backgroundColor(this.palette.sheetBg)
        .borderRadius({ topLeft: 28, topRight: 28 })
        .border({ width: 0.75, color: this.palette.sheetBorder, radius: { topLeft: 28, topRight: 28 } })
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

        Scroll(this.scroller) {
          Column({ space: 18 }) {
            this.buildThisDeviceSection()
            this.buildAppearanceSection()
            this.buildPrimaryRelaySection()
            this.buildNetworkSection()
            this.buildPluginsSection()
            this.buildAboutSection()
          }
          .width('100%')
          .constraintSize({ maxWidth: this.maxContentWidth })
          .padding({
            left: this.horizontalPad + this.env.safeLeft,
            right: this.horizontalPad + this.env.safeRight,
            top: 8,
            bottom: this.env.safeBottom + 42,
          })
          .alignItems(HorizontalAlign.Center)
        }
        .layoutWeight(1)
        .width('100%')
        .scrollBar(BarState.Off)
        .edgeEffect(EdgeEffect.Spring)
        .align(Alignment.Top)
        .onDidScroll(() => {
          const offset = this.scroller.currentOffset();
          const nextScrolled: boolean = offset !== undefined && offset.yOffset > 6;
          if (nextScrolled !== this.scrolled) {
            this.scrolled = nextScrolled;
          }
        })
      }
      .width('100%')
      .height('100%')

      this.buildRenameDialog()
      this.buildEasyTierAdvancedNodesSheet()

      if (this.editingAutoUnlockDevice !== null) {
        AutoUnlockCredentialSheet({
          device: this.editingAutoUnlockDevice,
          existingMeta: this.store.unlockVaultMeta.get(this.editingAutoUnlockDevice.id) ?? null,
          darkOverlay: false,
          backdrop: this.sheetBackdrop,
          onSave: (hostId: string, secret: string, isPin: boolean, auto: boolean): Promise<boolean> => {
            return this.store.saveUnlockCredential(hostId, secret, isPin, auto);
          },
          onClear: (hostId: string) => {
            this.store.removeUnlockCredential(hostId);
          },
          onDismiss: () => {
            this.editingAutoUnlockDevice = null;
          },
          onHaptic: () => this.onHaptic(),
        })
      }

      if (this.showQrScannerForEasyTier) {
        QrScannerScreen({
          open: true,
          onDecodedCode: async (code: string) => {
            this.showQrScannerForEasyTier = false;
            const parsed: EasyTierRoom | null = parseEasyTierCode(code);
            if (parsed !== null) {
              if (await this.store.setEasyTier(code, true)) {
                this.easyTierFormError = null;
                this.store.showToast(this.strings.savedTick);
              } else {
                this.easyTierFormError = this.strings.isEn
                  ? 'Failed to apply EasyTier room.'
                  : '应用 EasyTier 房间失败';
              }
            } else {
              this.easyTierFormError = this.strings.isEn
                ? 'Invalid EasyTier QR code.'
                : '无效的 EasyTier 二维码';
            }
          },
          onSwitchToPaste: () => {
            this.showQrScannerForEasyTier = false;
            this.easyTierExpanded = true;
          },
          onClose: () => {
            this.showQrScannerForEasyTier = false;
          },
          onHaptic: () => this.onHaptic(),
        })
      }

      ReleaseNotesOverlay({
        payload: this.localReleaseNotes,
        darkOverlay: false,
        onDismiss: () => {
          this.localReleaseNotes = null;
        },
        onHaptic: () => this.onHaptic(),
      })
    }
    .width('100%')
    .height('100%')
    .backgroundColor(this.palette.bg)
  }
}
