import { bundleManager } from '@kit.AbilityKit';
import { preferences } from '@kit.ArkData';
import { curves } from '@kit.ArkUI';
import { http } from '@kit.NetworkKit';
import { AppPrefs, DeviceInfo, DoctorCheck, DoctorReport, ThemeMode } from '../core/Models';
import { remote } from '../core/Remote';
import { clipboardService, haptics, prefsService } from '../core/Services';
import { getActiveAbilityContext } from '../entryability/EntryAbility';
import {
  ActionPillButton,
  AmbientWallpaper,
  HairlineDivider,
  LiquidGlassSheetContent,
  RcSymbols,
  RcSwitch,
  SectionCard,
  SheetActionButton,
} from '../theme/DesignSystem';
import { MotionTransitions } from '../theme/Motion';
import { AppLang, isEnglish, t } from '../theme/Strings';
import { getPalette, RcPalette } from '../theme/Theme';

interface SegOption {
  value: string;
  label: string;
}

interface AutoUnlockEntry {
  peerId: string;
  enabled: boolean;
  isPin: boolean;
  hasSecret: boolean;
  secret: string;
}

interface EasyTierRoomPayload {
  n: string;
  s: string;
  p: Array<string>;
}

const BASE64URL_ALPHABET: string = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_';

function encodeUtf8Bytes(str: string): Array<number> {
  const bytes: Array<number> = [];
  for (let i = 0; i < str.length; i++) {
    let code = str.charCodeAt(i);
    if (code >= 0xD800 && code <= 0xDBFF && i + 1 < str.length) {
      const low = str.charCodeAt(i + 1);
      if (low >= 0xDC00 && low <= 0xDFFF) {
        code = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
        i++;
      }
    }
    if (code < 0x80) {
      bytes.push(code);
    } else if (code < 0x800) {
      bytes.push(0xC0 | (code >> 6));
      bytes.push(0x80 | (code & 0x3F));
    } else if (code < 0x10000) {
      bytes.push(0xE0 | (code >> 12));
      bytes.push(0x80 | ((code >> 6) & 0x3F));
      bytes.push(0x80 | (code & 0x3F));
    } else {
      bytes.push(0xF0 | (code >> 18));
      bytes.push(0x80 | ((code >> 12) & 0x3F));
      bytes.push(0x80 | ((code >> 6) & 0x3F));
      bytes.push(0x80 | (code & 0x3F));
    }
  }
  return bytes;
}

function encodeBase64UrlUtf8(input: string): string {
  const bytes = encodeUtf8Bytes(input);
  let out = '';
  let i = 0;
  while (i < bytes.length) {
    const b0 = bytes[i++];
    const hasB1 = i < bytes.length;
    const b1 = hasB1 ? bytes[i++] : 0;
    const hasB2 = i < bytes.length;
    const b2 = hasB2 ? bytes[i++] : 0;

    out += BASE64URL_ALPHABET.charAt((b0 >> 2) & 0x3F);
    out += BASE64URL_ALPHABET.charAt(((b0 & 0x03) << 4) | ((b1 >> 4) & 0x0F));
    if (hasB1) {
      out += BASE64URL_ALPHABET.charAt(((b1 & 0x0F) << 2) | ((b2 >> 6) & 0x03));
    }
    if (hasB2) {
      out += BASE64URL_ALPHABET.charAt(b2 & 0x3F);
    }
  }
  return out;
}

const AUTO_UNLOCK_STORE_NAME: string = 'rc_auto_unlock_vault';
const AUTO_UNLOCK_KEY_JSON: string = 'vault_json';
const AUTO_UNLOCK_APPSTORAGE_KEY: string = 'rcAutoUnlockVault';

const UPDATE_MANIFEST_URLS: Array<string> = [
  'https://cnb.cool/peteroooooooo/remote-control/-/releases/download/latest/latest.json',
  'https://github.com/Peteroooooooo/remote-control/releases/latest/download/latest.json',
];

const DEFAULT_PUBLIC_NODES: Array<string> = [
  'tcp://public.easytier.top:11010',
  'tcp://public.easytier.cn:11010',
];

function compareSemver(a: string, b: string): number {
  const cleanA = a.trim().replace(/^v/i, '').split('-')[0];
  const cleanB = b.trim().replace(/^v/i, '').split('-')[0];
  const partsA = cleanA.split('.');
  const partsB = cleanB.split('.');
  const len = Math.max(partsA.length, partsB.length);
  for (let i = 0; i < len; i++) {
    const na = i < partsA.length ? Number(partsA[i]) : 0;
    const nb = i < partsB.length ? Number(partsB[i]) : 0;
    const va = Number.isFinite(na) ? na : 0;
    const vb = Number.isFinite(nb) ? nb : 0;
    if (va !== vb) {
      return va > vb ? 1 : -1;
    }
  }
  return 0;
}

@Component
struct SegmentedControl {
  @StorageProp('rcIsDark') isDark: boolean = false;
  @Prop options: Array<SegOption> = [];
  @Prop selectedValue: string = '';
  @Prop trackWidth: number = 204;
  onSelect: (value: string) => void = () => {};

  private palette(): RcPalette {
    return getPalette(this.isDark);
  }

  private selectedIndex(): number {
    for (let i = 0; i < this.options.length; i++) {
      if (this.options[i].value === this.selectedValue) {
        return i;
      }
    }
    return 0;
  }

  private segmentWidth(): number {
    const count = Math.max(1, this.options.length);
    return (this.trackWidth - 6) / count;
  }

  build() {
    Stack({ alignContent: Alignment.Start }) {
      Row()
        .width(this.segmentWidth())
        .height(30)
        .borderRadius(15)
        .backgroundColor(this.palette().segThumb)
        .border({
          width: 0.5,
          color: this.palette().segThumbBorder,
          radius: 15,
        })
        .shadow(
          this.isDark
            ? { radius: 0, color: '#00000000', offsetX: 0, offsetY: 0 }
            : { radius: 6, color: this.palette().segThumbShadow, offsetX: 0, offsetY: 1 },
        )
        .translate({ x: this.selectedIndex() * this.segmentWidth() })
        .animation({
          curve: curves.interpolatingSpring(0, 1, 460, 30.8),
        })

      Row() {
        ForEach(
          this.options,
          (opt: SegOption) => {
            Row() {
              Text(opt.label)
                .fontSize(12)
                .fontWeight(opt.value === this.selectedValue ? 600 : FontWeight.Medium)
                .fontColor(opt.value === this.selectedValue ? this.palette().label : this.palette().label2)
                .maxLines(1)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
            }
            .width(this.segmentWidth())
            .height(30)
            .justifyContent(FlexAlign.Center)
            .alignItems(VerticalAlign.Center)
            .onClick(() => {
              if (opt.value !== this.selectedValue) {
                haptics.selection();
                this.onSelect(opt.value);
              }
            })
          },
          (opt: SegOption) => `${opt.value}_${opt.label}`,
        )
      }
      .width('100%')
      .height(30)
    }
    .width(this.trackWidth)
    .height(36)
    .padding(3)
    .borderRadius(18)
    .backgroundColor(this.palette().segTrack)
  }
}

@Component
export struct SettingsView {
  @StorageProp('rcIsDark') isDark: boolean = false;
  @StorageProp('rcSafeTop') safeTop: number = 0;
  @StorageProp('rcSafeBottom') safeBottom: number = 0;
  @StorageProp('rcWindowWidthVp') windowWidthVp: number = 390;
  @StorageProp('rcDevices') devices: Array<DeviceInfo> = [];
  @StorageProp('rcLangVersion') langVersion: number = 0;

  onBack: () => void = () => {};
  onPrefsChanged: (prefs: AppPrefs) => void = () => {};
  onOpenScanner: () => void = () => {};
  onOpenReleaseNotes: () => void = () => {};
  onShowNotice: (message: string) => void = () => {};

  @State private prefs: AppPrefs = prefsService.get();
  @State private localDeviceId: string = '';
  @State private idCopied: boolean = false;

  // Device name edit dialog
  @State private nameDialogOpen: boolean = false;
  @State private nameDraft: string = '';
  @State private nameInputFocused: boolean = false;

  // Network diagnostics
  @State private doctorRunning: boolean = false;
  @State private doctorReport: DoctorReport | undefined = undefined;
  @State private doctorError: string = '';
  @State private doctorExpanded: boolean = false;

  // EasyTier plugin
  @State private etExpanded: boolean = false;
  @State private etEnabled: boolean = false;
  @State private etRoomName: string = '';
  @State private etRoomSecret: string = '';
  @State private etShowSecret: boolean = false;
  @State private etNodesSheetOpen: boolean = false;
  @State private etSelectedPresets: Array<string> = [DEFAULT_PUBLIC_NODES[0]];
  @State private etCustomPeersText: string = '';
  @State private etSavedBadge: boolean = false;

  // Auto-Unlock plugin
  @State private autoUnlockExpanded: boolean = false;
  @State private autoUnlockMap: Array<AutoUnlockEntry> = [];
  @State private unlockSheetDevice: DeviceInfo | undefined = undefined;
  @State private unlockIsPin: boolean = true;
  @State private unlockSecretDraft: string = '';
  @State private unlockShowSecret: boolean = false;
  @State private unlockAutoEnabled: boolean = true;

  // About / Update check
  @State private updatePhase: 'idle' | 'checking' | 'upToDate' | 'available' | 'failed' = 'idle';
  @State private appVersionName: string = '0.5.1';
  @State private appVersionCode: number = 5;
  @State private latestVersion: string = '';
  @State private updateError: string = '';

  private scroller: Scroller = new Scroller();
  private copiedTimerId: number = -1;
  private etSavedTimerId: number = -1;
  private unlockStore: preferences.Preferences | undefined = undefined;

  aboutToAppear(): void {
    this.prefs = prefsService.get();
    this.localDeviceId = remote.getLocalDeviceId();
    this.loadInstalledVersion();
    this.loadEasyTierFromPrefs();
    this.loadAutoUnlockVault();
  }

  aboutToDisappear(): void {
    if (this.copiedTimerId >= 0) {
      clearTimeout(this.copiedTimerId);
      this.copiedTimerId = -1;
    }
    if (this.etSavedTimerId >= 0) {
      clearTimeout(this.etSavedTimerId);
      this.etSavedTimerId = -1;
    }
  }

  private loadInstalledVersion(): void {
    try {
      const info = bundleManager.getBundleInfoForSelfSync(bundleManager.BundleFlag.GET_BUNDLE_INFO_DEFAULT);
      if (info) {
        if (info.versionName && info.versionName.length > 0) {
          this.appVersionName = info.versionName;
        }
        if (typeof info.versionCode === 'number' && info.versionCode > 0) {
          this.appVersionCode = info.versionCode;
        }
      }
    } catch {
      // Fallback to default app.json5 version values.
    }
  }

  private palette(): RcPalette {
    return getPalette(this.isDark);
  }

  private isWide(): boolean {
    return this.windowWidthVp >= 600;
  }

  private isCompact(): boolean {
    return this.windowWidthVp > 0 && this.windowWidthVp < 360;
  }

  private contentMaxWidth(): number {
    return this.isWide() ? 960 : 640;
  }

  private horizontalPad(): number {
    return this.isWide() ? 24 : 16;
  }

  private segTrackWidth(): number {
    return this.isCompact() ? 188 : 204;
  }

  private clonePrefs(base: AppPrefs): AppPrefs {
    return {
      themeMode: base.themeMode,
      language: base.language,
      deviceName: base.deviceName,
      touchMode: base.touchMode,
      trackpadSensitivity: base.trackpadSensitivity,
      naturalScroll: base.naturalScroll,
      showStatsHud: base.showStatsHud,
      defaultQuality: base.defaultQuality,
      defaultFps: base.defaultFps,
      primaryRelayUrl: base.primaryRelayUrl,
      easyTierCode: base.easyTierCode,
      hapticsEnabled: base.hapticsEnabled,
    };
  }

  private commitPrefs(next: AppPrefs): void {
    this.prefs = next;
    prefsService.save(next);
    this.onPrefsChanged(next);
  }

  private loadEasyTierFromPrefs(): void {
    const code = this.prefs.easyTierCode.trim();
    if (code.length === 0) {
      this.etEnabled = false;
      return;
    }
    this.etEnabled = true;
    try {
      const decoded = remote.decodeRoom(code);
      if (decoded.length > 0 && decoded.startsWith('{')) {
        const obj = JSON.parse(decoded) as Record<string, Object>;
        if (typeof obj['n'] === 'string') {
          this.etRoomName = obj['n'] as string;
        } else if (typeof obj['room'] === 'string') {
          this.etRoomName = obj['room'] as string;
        } else if (typeof obj['network_name'] === 'string') {
          this.etRoomName = obj['network_name'] as string;
        }
        if (typeof obj['s'] === 'string') {
          this.etRoomSecret = obj['s'] as string;
        } else if (typeof obj['secret'] === 'string') {
          this.etRoomSecret = obj['secret'] as string;
        } else if (typeof obj['network_secret'] === 'string') {
          this.etRoomSecret = obj['network_secret'] as string;
        }
        const rawPeers: Object | undefined = obj['p'] ?? obj['peers'];
        if (rawPeers !== undefined && Array.isArray(rawPeers)) {
          const peerList = rawPeers as Array<Object>;
          const presets: Array<string> = [];
          const customs: Array<string> = [];
          for (let i = 0; i < peerList.length; i++) {
            if (typeof peerList[i] === 'string') {
              const peer = (peerList[i] as string).trim();
              if (peer.length === 0) {
                continue;
              }
              if (DEFAULT_PUBLIC_NODES.includes(peer)) {
                if (!presets.includes(peer)) {
                  presets.push(peer);
                }
              } else if (!customs.includes(peer)) {
                customs.push(peer);
              }
            }
          }
          this.etSelectedPresets = presets;
          this.etCustomPeersText = customs.join('\n');
        }
      }
    } catch {
      // Keep current room fields.
    }
  }

  private ownRelays(): Array<string> {
    const list: Array<string> = [];
    const stored = AppStorage.get<Array<string>>('rcOwnRelays');
    if (stored && stored.length > 0) {
      for (let i = 0; i < stored.length; i++) {
        const url = stored[i].trim();
        if (url.length > 0 && !list.includes(url)) {
          list.push(url);
        }
      }
    }
    const primary = this.prefs.primaryRelayUrl.trim();
    if (primary.length > 0 && !list.includes(primary)) {
      list.push(primary);
    }
    return list;
  }

  private pairedComputers(): Array<DeviceInfo> {
    const list: Array<DeviceInfo> = [];
    for (let i = 0; i < this.devices.length; i++) {
      const d = this.devices[i];
      const f = d.form.toLowerCase();
      if (d.remembered && f !== 'phone' && f !== 'tablet') {
        list.push(d);
      }
    }
    return list;
  }

  private findAutoUnlockEntry(peerId: string): AutoUnlockEntry | undefined {
    for (let i = 0; i < this.autoUnlockMap.length; i++) {
      if (this.autoUnlockMap[i].peerId === peerId) {
        return this.autoUnlockMap[i];
      }
    }
    return undefined;
  }

  private configuredAutoUnlockCount(): number {
    let count = 0;
    for (let i = 0; i < this.autoUnlockMap.length; i++) {
      if (this.autoUnlockMap[i].hasSecret) {
        count++;
      }
    }
    return count;
  }

  private parseAutoUnlockVaultJson(raw: string): Array<AutoUnlockEntry> {
    const list: Array<AutoUnlockEntry> = [];
    if (raw.length === 0) {
      return list;
    }
    try {
      const parsed: Object = JSON.parse(raw) as Object;
      if (!Array.isArray(parsed)) {
        return list;
      }
      const arr = parsed as Array<Object>;
      for (let i = 0; i < arr.length; i++) {
        const item = arr[i];
        if (item !== null && typeof item === 'object' && !Array.isArray(item)) {
          const rec = item as Record<string, Object>;
          const peerId = typeof rec['peerId'] === 'string' ? rec['peerId'] as string : '';
          const secret = typeof rec['secret'] === 'string' ? rec['secret'] as string : '';
          const hasSecret = typeof rec['hasSecret'] === 'boolean'
            ? (rec['hasSecret'] as boolean) && secret.length > 0
            : secret.length > 0;
          if (peerId.length > 0 && hasSecret) {
            list.push({
              peerId: peerId,
              enabled: typeof rec['enabled'] === 'boolean' ? rec['enabled'] as boolean : true,
              isPin: typeof rec['isPin'] === 'boolean' ? rec['isPin'] as boolean : true,
              hasSecret: true,
              secret: secret,
            });
          }
        }
      }
    } catch {
      // Ignore malformed vault payload.
    }
    return list;
  }

  private async loadAutoUnlockVault(): Promise<void> {
    const cached = AppStorage.get<string>(AUTO_UNLOCK_APPSTORAGE_KEY);
    if (cached && cached.length > 0) {
      this.autoUnlockMap = this.parseAutoUnlockVaultJson(cached);
    }
    const ctx = getActiveAbilityContext();
    if (!ctx) {
      return;
    }
    try {
      const store = await preferences.getPreferences(ctx, AUTO_UNLOCK_STORE_NAME);
      this.unlockStore = store;
      const raw = await store.get(AUTO_UNLOCK_KEY_JSON, '');
      if (typeof raw === 'string' && raw.length > 0) {
        this.autoUnlockMap = this.parseAutoUnlockVaultJson(raw);
        AppStorage.setOrCreate<string>(AUTO_UNLOCK_APPSTORAGE_KEY, raw);
      }
    } catch {
      // Ignore preferences load error.
    }
  }

  private persistAutoUnlockVault(entries: Array<AutoUnlockEntry>): void {
    const encoded = JSON.stringify(entries);
    AppStorage.setOrCreate<string>(AUTO_UNLOCK_APPSTORAGE_KEY, encoded);
    const store = this.unlockStore;
    if (store) {
      store.put(AUTO_UNLOCK_KEY_JSON, encoded).then(() => {
        store.flush().catch(() => {});
      }).catch(() => {});
      return;
    }
    const ctx = getActiveAbilityContext();
    if (!ctx) {
      return;
    }
    preferences.getPreferences(ctx, AUTO_UNLOCK_STORE_NAME).then((opened: preferences.Preferences) => {
      this.unlockStore = opened;
      opened.put(AUTO_UNLOCK_KEY_JSON, encoded).then(() => {
        opened.flush().catch(() => {});
      }).catch(() => {});
    }).catch(() => {});
  }

  private upsertAutoUnlockEntry(entry: AutoUnlockEntry): void {
    const next: Array<AutoUnlockEntry> = [];
    let replaced = false;
    for (let i = 0; i < this.autoUnlockMap.length; i++) {
      if (this.autoUnlockMap[i].peerId === entry.peerId) {
        next.push(entry);
        replaced = true;
      } else {
        next.push(this.autoUnlockMap[i]);
      }
    }
    if (!replaced) {
      next.push(entry);
    }
    this.autoUnlockMap = next;
    this.persistAutoUnlockVault(next);
  }

  private removeAutoUnlockEntry(peerId: string): void {
    const next: Array<AutoUnlockEntry> = [];
    for (let i = 0; i < this.autoUnlockMap.length; i++) {
      if (this.autoUnlockMap[i].peerId !== peerId) {
        next.push(this.autoUnlockMap[i]);
      }
    }
    this.autoUnlockMap = next;
    this.persistAutoUnlockVault(next);
  }

  private formatRelayHost(url: string): string {
    return url.replace(/^https?:\/\//i, '').replace(/\/+$/, '');
  }

  private async copyDeviceId(): Promise<void> {
    if (this.localDeviceId.length === 0) {
      return;
    }
    const ok = await clipboardService.writeText(this.localDeviceId);
    if (ok) {
      haptics.success();
      this.idCopied = true;
      if (this.copiedTimerId >= 0) {
        clearTimeout(this.copiedTimerId);
      }
      this.copiedTimerId = setTimeout(() => {
        this.copiedTimerId = -1;
        this.idCopied = false;
      }, 2000);
    }
  }

  private saveDeviceName(): void {
    const trimmed = this.nameDraft.trim();
    const next = this.clonePrefs(this.prefs);
    next.deviceName = trimmed;
    this.commitPrefs(next);
    remote.setDeviceName(trimmed);
    this.nameDialogOpen = false;
    haptics.success();
  }

  private handleThemeChange(mode: string): void {
    const next = this.clonePrefs(this.prefs);
    if (mode === 'light' || mode === 'dark' || mode === 'system') {
      next.themeMode = mode as ThemeMode;
      this.commitPrefs(next);
    }
  }

  private handleLanguageChange(lang: string): void {
    const next = this.clonePrefs(this.prefs);
    if (lang === 'zh' || lang === 'en' || lang === 'system') {
      next.language = lang as AppLang;
      this.commitPrefs(next);
    }
  }

  private handlePrimaryRelaySelect(url: string): void {
    const next = this.clonePrefs(this.prefs);
    next.primaryRelayUrl = url;
    this.commitPrefs(next);
    remote.setPrimaryRelay(url);
  }

  private async runNetworkDoctor(): Promise<void> {
    if (this.doctorRunning) {
      return;
    }
    this.doctorRunning = true;
    this.doctorError = '';
    try {
      const report = await remote.diagnoseNetwork();
      this.doctorReport = report;
      this.doctorRunning = false;
    } catch {
      this.doctorRunning = false;
      this.doctorError = isEnglish() ? 'Diagnostics failed' : '检测失败';
    }
  }

  private async copyDoctorReport(): Promise<void> {
    if (!this.doctorReport) {
      return;
    }
    const lines: Array<string> = [this.doctorReport.summary];
    for (let i = 0; i < this.doctorReport.checks.length; i++) {
      const c = this.doctorReport.checks[i];
      lines.push(`[${c.level}] ${c.title}: ${c.value}${c.detail.length > 0 ? ` (${c.detail})` : ''}`);
    }
    const ok = await clipboardService.writeText(lines.join('\n'));
    if (ok) {
      haptics.success();
      this.onShowNotice(isEnglish() ? 'Report copied' : '已复制诊断报告');
    }
  }

  private activeNodeCount(): number {
    let count = this.etSelectedPresets.length;
    const lines = this.etCustomPeersText.split('\n');
    for (let i = 0; i < lines.length; i++) {
      if (lines[i].trim().length > 0) {
        count++;
      }
    }
    return count;
  }

  private togglePresetNode(node: string): void {
    const next: Array<string> = [];
    let found = false;
    for (let i = 0; i < this.etSelectedPresets.length; i++) {
      if (this.etSelectedPresets[i] === node) {
        found = true;
      } else {
        next.push(this.etSelectedPresets[i]);
      }
    }
    if (!found) {
      next.push(node);
    }
    this.etSelectedPresets = next;
  }

  private saveEasyTierConfig(): void {
    const room = this.etRoomName.trim();
    const secret = this.etRoomSecret.trim();
    const peers: Array<string> = [];
    for (let i = 0; i < this.etSelectedPresets.length; i++) {
      peers.push(this.etSelectedPresets[i]);
    }
    const customLines = this.etCustomPeersText.split('\n');
    for (let i = 0; i < customLines.length; i++) {
      const line = customLines[i].trim();
      if (line.length > 0 && !peers.includes(line)) {
        peers.push(line);
      }
    }

    let payload = '';
    if (room.length > 0) {
      const roomPayload: EasyTierRoomPayload = {
        n: room,
        s: secret,
        p: peers,
      };
      payload = `rcet1:${encodeBase64UrlUtf8(JSON.stringify(roomPayload))}`;
    }
    const ok = remote.setEasyTier(payload);
    const next = this.clonePrefs(this.prefs);
    next.easyTierCode = payload;
    this.commitPrefs(next);
    this.etEnabled = payload.length > 0 && ok;
    haptics.success();
    this.etSavedBadge = true;
    if (this.etSavedTimerId >= 0) {
      clearTimeout(this.etSavedTimerId);
    }
    this.etSavedTimerId = setTimeout(() => {
      this.etSavedTimerId = -1;
      this.etSavedBadge = false;
    }, 2000);
  }

  private handleEasyTierToggle(checked: boolean): void {
    this.etEnabled = checked;
    if (!checked) {
      remote.setEasyTier('');
      const next = this.clonePrefs(this.prefs);
      next.easyTierCode = '';
      this.commitPrefs(next);
    } else if (this.etRoomName.trim().length > 0) {
      this.saveEasyTierConfig();
    } else {
      this.etExpanded = true;
    }
  }

  private openAutoUnlockSheet(device: DeviceInfo): void {
    const existing = this.findAutoUnlockEntry(device.id);
    this.unlockSheetDevice = device;
    this.unlockIsPin = existing ? existing.isPin : true;
    this.unlockAutoEnabled = existing ? existing.enabled : true;
    this.unlockSecretDraft = '';
    this.unlockShowSecret = false;
  }

  private saveAutoUnlockCredential(): void {
    const target = this.unlockSheetDevice;
    if (!target) {
      return;
    }
    const existing = this.findAutoUnlockEntry(target.id);
    const draft = this.unlockSecretDraft;
    const resolvedSecret = draft.trim().length > 0
      ? draft
      : (existing && existing.secret.length > 0 ? existing.secret : '');
    if (resolvedSecret.length === 0) {
      return;
    }
    this.upsertAutoUnlockEntry({
      peerId: target.id,
      enabled: this.unlockAutoEnabled,
      isPin: this.unlockIsPin,
      hasSecret: true,
      secret: resolvedSecret,
    });
    haptics.success();
    this.unlockSheetDevice = undefined;
    this.unlockSecretDraft = '';
    this.onShowNotice(isEnglish() ? 'Auto-unlock saved' : '自动解锁凭据已保存');
  }

  private clearAutoUnlockCredential(): void {
    const target = this.unlockSheetDevice;
    if (!target) {
      return;
    }
    this.removeAutoUnlockEntry(target.id);
    haptics.tap();
    this.unlockSheetDevice = undefined;
    this.unlockSecretDraft = '';
    this.onShowNotice(isEnglish() ? 'Credential cleared' : '已清除保存的凭据');
  }

  private async triggerUpdateCheck(): Promise<void> {
    if (this.updatePhase === 'checking') {
      return;
    }
    this.updatePhase = 'checking';
    this.updateError = '';
    this.latestVersion = '';

    for (let i = 0; i < UPDATE_MANIFEST_URLS.length; i++) {
      const req = http.createHttp();
      try {
        const resp = await req.request(UPDATE_MANIFEST_URLS[i], {
          method: http.RequestMethod.GET,
          connectTimeout: 8000,
          readTimeout: 8000,
          expectDataType: http.HttpDataType.STRING,
        });
        if (resp.responseCode >= 200 && resp.responseCode < 300 && typeof resp.result === 'string') {
          const parsed: Object = JSON.parse(resp.result) as Object;
          if (parsed !== null && typeof parsed === 'object' && !Array.isArray(parsed)) {
            const root = parsed as Record<string, Object>;
            const sectionRaw = root['harmonyos'] ?? root['ohos'] ?? root['android'] ?? root;
            const section = (sectionRaw !== null && typeof sectionRaw === 'object' && !Array.isArray(sectionRaw))
              ? sectionRaw as Record<string, Object>
              : root;
            const rawVer = typeof section['version'] === 'string'
              ? section['version'] as string
              : (typeof root['version'] === 'string' ? root['version'] as string : '');
            const cleanVer = rawVer.trim().replace(/^v/i, '');
            const remoteCode = typeof section['code'] === 'number' ? section['code'] as number : 0;
            const hasNewer = (remoteCode > 0 && remoteCode > this.appVersionCode) ||
              (cleanVer.length > 0 && compareSemver(cleanVer, this.appVersionName) > 0);
            if (hasNewer && cleanVer.length > 0) {
              this.latestVersion = cleanVer;
              this.updatePhase = 'available';
            } else {
              this.updatePhase = 'upToDate';
            }
            return;
          }
        }
      } catch {
        // Try next mirror URL.
      } finally {
        req.destroy();
      }
    }

    this.updateError = isEnglish() ? 'Unable to reach update server' : '无法获取版本信息，请检查网络';
    this.updatePhase = 'failed';
  }

  private doctorDotColor(level: string): string {
    const c = this.palette();
    const lv = level.toLowerCase();
    if (lv === 'ok' || lv === 'good' || lv === 'pass') {
      return c.green;
    }
    if (lv === 'warn' || lv === 'warning') {
      return c.warn;
    }
    if (lv === 'err' || lv === 'error' || lv === 'fail') {
      return c.red;
    }
    return c.label3;
  }

  @Builder
  private sectionTitleBuilder(label: string): void {
    Text(label)
      .fontSize(12.5)
      .fontWeight(FontWeight.Medium)
      .letterSpacing(0.1)
      .fontColor(this.palette().label2)
      .width('100%')
      .padding({ left: 16, right: 16, bottom: 8 })
  }

  @Builder
  private choiceRowBuilder(label: string, selected: boolean, action: () => void): void {
    Row({ space: 12 }) {
      Text(label)
        .fontSize(15)
        .fontWeight(FontWeight.Regular)
        .fontColor(this.palette().label)
        .maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .layoutWeight(1)

      if (selected) {
        SymbolGlyph(RcSymbols.CHECK)
          .fontSize(18)
          .fontColor([this.palette().accent])
          .renderingStrategy(SymbolRenderingStrategy.SINGLE)
      }
    }
    .width('100%')
    .constraintSize({ minHeight: 50 })
    .padding({ left: 16, right: 16, top: 10, bottom: 10 })
    .alignItems(VerticalAlign.Center)
    .onClick(() => {
      haptics.selection();
      action();
    })
  }

  @Builder
  private deviceNameDialogBuilder(): void {
    Stack({ alignContent: Alignment.Center }) {
      Column()
        .width('100%')
        .height('100%')
        .backgroundColor(this.palette().sheetBackdrop)
        .onClick(() => {
          this.nameDialogOpen = false;
        })

      Column({ space: 14 }) {
        Text(t('settings.deviceName'))
          .fontSize(17)
          .fontWeight(600)
          .letterSpacing(-0.2)
          .fontColor(this.palette().label)
          .width('100%')

        TextInput({
          text: this.nameDraft,
          placeholder: isEnglish() ? 'Leave blank for device model' : '留空则使用设备型号',
        })
          .width('100%')
          .height(46)
          .borderRadius(14)
          .backgroundColor(this.palette().bgField)
          .border({
            width: this.nameInputFocused ? 1.25 : 0,
            color: this.nameInputFocused ? this.palette().accent : '#00000000',
            radius: 14,
          })
          .padding({ left: 14, right: 14 })
          .fontSize(15)
          .fontColor(this.palette().label)
          .placeholderColor(this.palette().label3)
          .caretColor(this.palette().accent)
          .defaultFocus(true)
          .enterKeyType(EnterKeyType.Done)
          .onFocus(() => {
            this.nameInputFocused = true;
          })
          .onBlur(() => {
            this.nameInputFocused = false;
          })
          .onChange((val: string) => {
            this.nameDraft = val.replace(/\n/g, '');
          })
          .onSubmit(() => {
            this.saveDeviceName();
          })

        Row({ space: 10 }) {
          Column() {
            SheetActionButton({
              text: t('common.cancel'),
              primary: false,
              onTap: () => {
                this.nameDialogOpen = false;
              },
            })
          }
          .layoutWeight(1)

          Column() {
            SheetActionButton({
              text: t('common.confirm'),
              primary: true,
              onTap: () => {
                this.saveDeviceName();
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
        // Absorb inside taps.
      })
    }
    .width('100%')
    .height('100%')
    .transition(MotionTransitions.fade(180))
  }

  @Builder
  private easyTierNodesSheetBuilder(): void {
    Stack({ alignContent: Alignment.Bottom }) {
      Column()
        .width('100%')
        .height('100%')
        .backgroundColor(this.palette().sheetBackdrop)
        .onClick(() => {
          this.etNodesSheetOpen = false;
        })

      Column() {
        LiquidGlassSheetContent({
          title: isEnglish() ? 'Advanced Nodes' : '高级节点',
          onDismiss: () => {
            this.etNodesSheetOpen = false;
          },
        }) {
          Column({ space: 12 }) {
            Text(isEnglish() ? 'Public Relay Nodes' : '公共节点')
              .fontSize(12.5)
              .fontWeight(FontWeight.Medium)
              .fontColor(this.palette().label2)
              .width('100%')

            Column({ space: 8 }) {
              ForEach(
                DEFAULT_PUBLIC_NODES,
                (node: string) => {
                  Row({ space: 10 }) {
                    Text(node)
                      .fontSize(13)
                      .fontFamily('monospace')
                      .fontColor(this.palette().label)
                      .maxLines(1)
                      .textOverflow({ overflow: TextOverflow.Ellipsis })
                      .layoutWeight(1)

                    if (this.etSelectedPresets.includes(node)) {
                      SymbolGlyph(RcSymbols.CHECK)
                        .fontSize(16)
                        .fontColor([this.palette().accent])
                        .renderingStrategy(SymbolRenderingStrategy.SINGLE)
                    }
                  }
                  .width('100%')
                  .padding({ left: 12, right: 12, top: 10, bottom: 10 })
                  .borderRadius(12)
                  .backgroundColor(
                    this.etSelectedPresets.includes(node)
                      ? this.palette().accentTint
                      : this.palette().bgField,
                  )
                  .border({
                    width: this.etSelectedPresets.includes(node) ? 1 : 0,
                    color: this.etSelectedPresets.includes(node) ? this.palette().chipBorder : '#00000000',
                    radius: 12,
                  })
                  .onClick(() => {
                    haptics.selection();
                    this.togglePresetNode(node);
                  })
                },
                (node: string) => node,
              )
            }
            .width('100%')

            Text(isEnglish() ? 'Custom Peers (one per line)' : '自定义节点（每行一个）')
              .fontSize(12.5)
              .fontWeight(FontWeight.Medium)
              .fontColor(this.palette().label2)
              .width('100%')

            TextArea({
              text: this.etCustomPeersText,
              placeholder: 'tcp://example.com:11010',
            })
              .width('100%')
              .height(84)
              .borderRadius(14)
              .backgroundColor(this.palette().bgField)
              .padding(12)
              .fontFamily('monospace')
              .fontSize(13)
              .fontColor(this.palette().label)
              .placeholderColor(this.palette().label3)
              .onChange((val: string) => {
                this.etCustomPeersText = val;
              })

            Row({ space: 10 }) {
              Column() {
                SheetActionButton({
                  text: isEnglish() ? 'Reset' : '恢复默认',
                  primary: false,
                  onTap: () => {
                    this.etSelectedPresets = [DEFAULT_PUBLIC_NODES[0]];
                    this.etCustomPeersText = '';
                  },
                })
              }
              .layoutWeight(1)

              Column() {
                SheetActionButton({
                  text: t('common.done'),
                  primary: true,
                  onTap: () => {
                    this.etNodesSheetOpen = false;
                  },
                })
              }
              .layoutWeight(1)
            }
            .width('100%')
          }
          .width('100%')
        }
      }
      .width('100%')
      .padding({ left: 12, right: 12, top: 14, bottom: Math.max(14, this.safeBottom + 14) })
      .alignItems(HorizontalAlign.Center)
      .transition(MotionTransitions.sheet())
    }
    .width('100%')
    .height('100%')
  }

  @Builder
  private autoUnlockSheetBuilder(): void {
    Stack({ alignContent: Alignment.Bottom }) {
      Column()
        .width('100%')
        .height('100%')
        .backgroundColor(this.palette().sheetBackdrop)
        .onClick(() => {
          this.unlockSheetDevice = undefined;
        })

      Column() {
        LiquidGlassSheetContent({
          title: this.unlockSheetDevice
            ? (this.unlockSheetDevice.name.length > 0 ? this.unlockSheetDevice.name : this.unlockSheetDevice.id)
            : (isEnglish() ? 'Auto-Unlock' : '自动解锁'),
          onDismiss: () => {
            this.unlockSheetDevice = undefined;
          },
        }) {
          Column({ space: 12 }) {
            Row() {
              Text(isEnglish() ? 'Credential Type' : '凭据类型')
                .fontSize(14.5)
                .fontWeight(FontWeight.Medium)
                .fontColor(this.palette().label)
                .layoutWeight(1)

              SegmentedControl({
                options: [
                  { value: 'pin', label: t('unlock.pinTab') },
                  { value: 'password', label: t('unlock.passwordTab') },
                ],
                selectedValue: this.unlockIsPin ? 'pin' : 'password',
                trackWidth: 164,
                onSelect: (val: string) => {
                  this.unlockIsPin = val === 'pin';
                },
              })
            }
            .width('100%')
            .alignItems(VerticalAlign.Center)

            Row({ space: 8 }) {
              TextInput({
                text: this.unlockSecretDraft,
                placeholder: this.unlockIsPin ? t('unlock.pinPlaceholder') : t('unlock.passwordPlaceholder'),
              })
                .layoutWeight(1)
                .height(44)
                .backgroundColor('#00000000')
                .padding({ left: 12, right: 4 })
                .fontSize(14.5)
                .fontColor(this.palette().label)
                .placeholderColor(this.palette().label3)
                .type(this.unlockShowSecret ? InputType.Normal : InputType.Password)
                .showPasswordIcon(false)
                .onChange((val: string) => {
                  this.unlockSecretDraft = val;
                })

              Stack({ alignContent: Alignment.Center }) {
                SymbolGlyph(this.unlockShowSecret ? RcSymbols.EYE_SLASH : $r('sys.symbol.eye'))
                  .fontSize(17)
                  .fontColor([this.unlockShowSecret ? this.palette().accent : this.palette().label3])
                  .renderingStrategy(SymbolRenderingStrategy.SINGLE)
              }
              .width(36)
              .height(36)
              .onClick(() => {
                haptics.tap();
                this.unlockShowSecret = !this.unlockShowSecret;
              })
            }
            .width('100%')
            .borderRadius(14)
            .backgroundColor(this.palette().bgField)
            .alignItems(VerticalAlign.Center)

            Row() {
              Text(isEnglish() ? 'Auto-unlock on connect' : '连接时自动解锁')
                .fontSize(14.5)
                .fontWeight(FontWeight.Regular)
                .fontColor(this.palette().label)
                .layoutWeight(1)

              RcSwitch({
                checked: this.unlockAutoEnabled,
                darkOverlay: false,
                onCheckedChange: (checked: boolean) => {
                  this.unlockAutoEnabled = checked;
                },
              })
            }
            .width('100%')
            .constraintSize({ minHeight: 44 })
            .alignItems(VerticalAlign.Center)

            Text(
              isEnglish()
                ? 'Stored locally on this device and used only when unlocking the selected computer.'
                : '凭据仅加密保存在本机，仅在解锁该电脑时使用。',
            )
              .fontSize(12)
              .lineHeight(17)
              .fontColor(this.palette().label3)
              .width('100%')

            Row({ space: 10 }) {
              if (this.unlockSheetDevice && this.findAutoUnlockEntry(this.unlockSheetDevice.id)?.hasSecret) {
                Column() {
                  SheetActionButton({
                    text: isEnglish() ? 'Clear' : '清除',
                    primary: false,
                    onTap: () => {
                      this.clearAutoUnlockCredential();
                    },
                  })
                }
                .layoutWeight(1)
              } else {
                Column() {
                  SheetActionButton({
                    text: t('common.cancel'),
                    primary: false,
                    onTap: () => {
                      this.unlockSheetDevice = undefined;
                    },
                  })
                }
                .layoutWeight(1)
              }

              Column() {
                SheetActionButton({
                  text: isEnglish() ? 'Save' : '保存',
                  primary: true,
                  enabledState: this.unlockSecretDraft.trim().length > 0 ||
                    (this.unlockSheetDevice !== undefined &&
                      (this.findAutoUnlockEntry(this.unlockSheetDevice.id)?.hasSecret ?? false)),
                  onTap: () => {
                    this.saveAutoUnlockCredential();
                  },
                })
              }
              .layoutWeight(1)
            }
            .width('100%')
          }
          .width('100%')
        }
      }
      .width('100%')
      .padding({ left: 12, right: 12, top: 14, bottom: Math.max(14, this.safeBottom + 14) })
      .alignItems(HorizontalAlign.Center)
      .transition(MotionTransitions.sheet())
    }
    .width('100%')
    .height('100%')
  }

  build() {
    Stack({ alignContent: Alignment.Top }) {
      AmbientWallpaper()

      Column() {
        // Top Bar: 56vp height, frameless 20vp back chevron inside 44x44 hit target offset x:-4
        Row({ space: 8 }) {
          Stack({ alignContent: Alignment.Center }) {
            SymbolGlyph(RcSymbols.BACK)
              .fontSize(20)
              .fontColor([this.palette().label])
              .renderingStrategy(SymbolRenderingStrategy.SINGLE)
          }
          .width(44)
          .height(44)
          .offset({ x: -4 })
          .accessibilityText(t('common.back'))
          .onClick(() => {
            haptics.tap();
            this.onBack();
          })

          Text(t('settings.title'))
            .fontSize(18)
            .fontWeight(600)
            .letterSpacing(-0.2)
            .fontColor(this.palette().label)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
            .layoutWeight(1)
        }
        .width('100%')
        .height(56)
        .padding({ left: 16, right: 16 })
        .alignItems(VerticalAlign.Center)

        // Scrollable 6-section settings body (ALWAYS align Top)
        Scroll(this.scroller) {
          Column() {
            Column({ space: 18 }) {
              // 1. This Device
              Column() {
                this.sectionTitleBuilder(t('settings.secThisDevice'))
                Column() {
                  SectionCard({ cornerRadius: 22 }) {
                    Column() {
                      // Device Name Row
                      Row({ space: 10 }) {
                        Text(t('settings.deviceName'))
                          .fontSize(15)
                          .fontWeight(FontWeight.Regular)
                          .fontColor(this.palette().label)
                          .layoutWeight(1)

                        Text(this.prefs.deviceName.length > 0 ? this.prefs.deviceName : t('common.auto'))
                          .fontSize(14.5)
                          .fontColor(this.palette().label2)
                          .maxLines(1)
                          .textOverflow({ overflow: TextOverflow.Ellipsis })
                          .constraintSize({ maxWidth: 180 })

                        SymbolGlyph(RcSymbols.CHEVRON_RIGHT)
                          .fontSize(18)
                          .fontColor([this.palette().label3])
                          .renderingStrategy(SymbolRenderingStrategy.SINGLE)
                      }
                      .width('100%')
                      .constraintSize({ minHeight: 52 })
                      .padding({ left: 16, right: 14, top: 10, bottom: 10 })
                      .alignItems(VerticalAlign.Center)
                      .onClick(() => {
                        haptics.tap();
                        this.nameDraft = this.prefs.deviceName;
                        this.nameDialogOpen = true;
                      })

                      HairlineDivider({ insetStart: 16 })

                      // Device ID Row
                      Row({ space: 10 }) {
                        Text(t('settings.deviceId'))
                          .fontSize(15)
                          .fontWeight(FontWeight.Regular)
                          .fontColor(this.palette().label)

                        Blank()
                          .layoutWeight(1)

                        if (this.idCopied) {
                          Row({ space: 5 }) {
                            SymbolGlyph(RcSymbols.CHECK)
                              .fontSize(15)
                              .fontColor([this.palette().greenText])
                              .renderingStrategy(SymbolRenderingStrategy.SINGLE)
                            Text(isEnglish() ? 'Copied' : '已复制')
                              .fontSize(13.5)
                              .fontWeight(600)
                              .fontColor(this.palette().greenText)
                          }
                          .alignItems(VerticalAlign.Center)
                        } else {
                          Text(this.localDeviceId.length > 0 ? this.localDeviceId : '—')
                            .fontSize(14)
                            .fontFamily('monospace')
                            .fontColor(this.palette().label2)
                            .maxLines(1)
                            .textOverflow({ overflow: TextOverflow.Ellipsis })
                            .constraintSize({ maxWidth: 190 })
                        }
                      }
                      .width('100%')
                      .constraintSize({ minHeight: 52 })
                      .padding({ left: 16, right: 16, top: 10, bottom: 10 })
                      .alignItems(VerticalAlign.Center)
                      .onClick(() => {
                        this.copyDeviceId();
                      })
                    }
                    .width('100%')
                  }
                }
                .width('100%')
              }
              .width('100%')

              // 2. Appearance & Language
              Column() {
                this.sectionTitleBuilder(t('settings.secAppearance'))
                Column() {
                  SectionCard({ cornerRadius: 22 }) {
                    Column() {
                      Row({ space: 10 }) {
                        Text(t('settings.themeTitle'))
                          .fontSize(15)
                          .fontWeight(FontWeight.Regular)
                          .fontColor(this.palette().label)
                          .maxLines(1)
                          .textOverflow({ overflow: TextOverflow.Ellipsis })
                          .layoutWeight(1)

                        SegmentedControl({
                          options: [
                            { value: 'system', label: t('settings.themeSystem') },
                            { value: 'light', label: t('settings.themeLight') },
                            { value: 'dark', label: t('settings.themeDark') },
                          ],
                          selectedValue: this.prefs.themeMode,
                          trackWidth: this.segTrackWidth(),
                          onSelect: (val: string) => {
                            this.handleThemeChange(val);
                          },
                        })
                      }
                      .width('100%')
                      .constraintSize({ minHeight: 52 })
                      .padding({ left: 16, right: 14, top: 8, bottom: 8 })
                      .alignItems(VerticalAlign.Center)

                      HairlineDivider({ insetStart: 16 })

                      Row({ space: 10 }) {
                        Text(t('settings.langTitle'))
                          .fontSize(15)
                          .fontWeight(FontWeight.Regular)
                          .fontColor(this.palette().label)
                          .maxLines(1)
                          .textOverflow({ overflow: TextOverflow.Ellipsis })
                          .layoutWeight(1)

                        SegmentedControl({
                          options: [
                            { value: 'system', label: t('settings.langSystem') },
                            { value: 'zh', label: t('settings.langZh') },
                            { value: 'en', label: t('settings.langEn') },
                          ],
                          selectedValue: this.prefs.language,
                          trackWidth: this.segTrackWidth(),
                          onSelect: (val: string) => {
                            this.handleLanguageChange(val);
                          },
                        })
                      }
                      .width('100%')
                      .constraintSize({ minHeight: 52 })
                      .padding({ left: 16, right: 14, top: 8, bottom: 8 })
                      .alignItems(VerticalAlign.Center)
                    }
                    .width('100%')
                  }
                }
                .width('100%')
              }
              .width('100%')

              // 3. Primary Relay (shown ONLY when ownRelays.length > 0)
              if (this.ownRelays().length > 0) {
                Column() {
                  this.sectionTitleBuilder(t('settings.secPrimaryRelay'))
                  Column() {
                    SectionCard({ cornerRadius: 22 }) {
                      Column() {
                        this.choiceRowBuilder(
                          t('settings.relayAuto'),
                          this.prefs.primaryRelayUrl.trim().length === 0,
                          () => {
                            this.handlePrimaryRelaySelect('');
                          },
                        )

                        ForEach(
                          this.ownRelays(),
                          (relayUrl: string) => {
                            HairlineDivider({ insetStart: 16 })
                            this.choiceRowBuilder(
                              this.formatRelayHost(relayUrl),
                              this.prefs.primaryRelayUrl.trim() === relayUrl,
                              () => {
                                this.handlePrimaryRelaySelect(relayUrl);
                              },
                            )
                          },
                          (relayUrl: string) => relayUrl,
                        )
                      }
                      .width('100%')
                    }
                  }
                  .width('100%')
                }
                .width('100%')
              }

              // 4. Network
              Column() {
                this.sectionTitleBuilder(t('settings.secNetwork'))
                Column() {
                  SectionCard({ cornerRadius: 22 }) {
                    Column() {
                      Row({ space: 10 }) {
                        Column({ space: 2 }) {
                          Text(t('doctor.title'))
                            .fontSize(15)
                            .fontWeight(FontWeight.Regular)
                            .fontColor(this.palette().label)
                            .maxLines(1)
                            .textOverflow({ overflow: TextOverflow.Ellipsis })
                            .width('100%')

                          if (this.doctorRunning) {
                            Text(t('doctor.running'))
                              .fontSize(12.5)
                              .fontColor(this.palette().label2)
                              .maxLines(1)
                              .textOverflow({ overflow: TextOverflow.Ellipsis })
                              .width('100%')
                          } else if (this.doctorError.length > 0) {
                            Text(this.doctorError)
                              .fontSize(12.5)
                              .fontColor(this.palette().redText)
                              .maxLines(1)
                              .textOverflow({ overflow: TextOverflow.Ellipsis })
                              .width('100%')
                          } else if (this.doctorReport !== undefined) {
                            Text(this.doctorReport.summary)
                              .fontSize(12.5)
                              .fontColor(this.palette().label2)
                              .maxLines(1)
                              .textOverflow({ overflow: TextOverflow.Ellipsis })
                              .width('100%')
                          }
                        }
                        .layoutWeight(1)
                        .alignItems(HorizontalAlign.Start)

                        ActionPillButton({
                          text: this.doctorRunning
                            ? t('doctor.busy')
                            : (this.doctorReport !== undefined ? t('doctor.retest') : t('doctor.start')),
                          btnStyle: 'secondary',
                          enabledState: !this.doctorRunning,
                          onTap: () => {
                            this.runNetworkDoctor();
                          },
                        })

                        if (this.doctorReport !== undefined && !this.doctorRunning) {
                          Stack({ alignContent: Alignment.Center }) {
                            SymbolGlyph(RcSymbols.CHEVRON_RIGHT)
                              .fontSize(20)
                              .fontColor([this.palette().label3])
                              .renderingStrategy(SymbolRenderingStrategy.SINGLE)
                              .rotate({ angle: this.doctorExpanded ? 90 : 0 })
                              .animation({ duration: 200, curve: Curve.EaseInOut })
                          }
                          .width(28)
                          .height(28)
                          .onClick(() => {
                            haptics.tap();
                            this.doctorExpanded = !this.doctorExpanded;
                          })
                        }
                      }
                      .width('100%')
                      .constraintSize({ minHeight: 52 })
                      .padding({ left: 16, right: 14, top: 10, bottom: 10 })
                      .alignItems(VerticalAlign.Center)
                      .onClick(() => {
                        if (this.doctorReport !== undefined && !this.doctorRunning) {
                          haptics.tap();
                          this.doctorExpanded = !this.doctorExpanded;
                        }
                      })

                      if (this.doctorExpanded && this.doctorReport !== undefined) {
                        HairlineDivider({ insetStart: 16 })

                        Column({ space: 8 }) {
                          ForEach(
                            this.doctorReport.checks,
                            (chk: DoctorCheck, idx: number) => {
                              Row({ space: 10 }) {
                                Circle({ width: 7, height: 7 })
                                  .fill(this.doctorDotColor(chk.level))
                                Column({ space: 2 }) {
                                  Row({ space: 8 }) {
                                    Text(chk.title)
                                      .fontSize(13.5)
                                      .fontWeight(FontWeight.Medium)
                                      .fontColor(this.palette().label)
                                      .layoutWeight(1)
                                    Text(chk.value)
                                      .fontSize(12.5)
                                      .fontFamily('monospace')
                                      .fontColor(this.palette().label2)
                                  }
                                  .width('100%')

                                  if (chk.detail.length > 0) {
                                    Text(chk.detail)
                                      .fontSize(12)
                                      .fontColor(this.palette().label3)
                                      .width('100%')
                                  }
                                }
                                .layoutWeight(1)
                              }
                              .width('100%')
                              .alignItems(VerticalAlign.Center)
                            },
                            (chk: DoctorCheck, idx: number) => `${idx}_${chk.title}_${chk.value}`,
                          )

                          Row() {
                            Blank()
                              .layoutWeight(1)
                            ActionPillButton({
                              text: t('doctor.copyReport'),
                              btnStyle: 'secondary',
                              onTap: () => {
                                this.copyDoctorReport();
                              },
                            })
                          }
                          .width('100%')
                          .padding({ top: 4 })
                        }
                        .width('100%')
                        .padding({ left: 16, right: 16, top: 10, bottom: 12 })
                      }
                    }
                    .width('100%')
                  }
                }
                .width('100%')
              }
              .width('100%')

              // 5. Plugins (EasyTier + Auto-Unlock)
              Column() {
                this.sectionTitleBuilder(isEnglish() ? 'Plugins' : '插件')
                Column() {
                  SectionCard({ cornerRadius: 22 }) {
                    Column() {
                      // EasyTier Plugin Header
                      Row({ space: 10 }) {
                        Column({ space: 2 }) {
                          Text('EasyTier')
                            .fontSize(15)
                            .fontWeight(FontWeight.Regular)
                            .fontColor(this.palette().label)
                            .width('100%')

                          Text(
                            this.etEnabled && this.etRoomName.trim().length > 0
                              ? this.etRoomName.trim()
                              : (isEnglish() ? 'P2P mesh networking' : '组网加速'),
                          )
                            .fontSize(12.5)
                            .fontColor(this.palette().label2)
                            .maxLines(1)
                            .textOverflow({ overflow: TextOverflow.Ellipsis })
                            .width('100%')
                        }
                        .layoutWeight(1)
                        .alignItems(HorizontalAlign.Start)

                        RcSwitch({
                          checked: this.etEnabled,
                          darkOverlay: false,
                          onCheckedChange: (checked: boolean) => {
                            this.handleEasyTierToggle(checked);
                          },
                        })

                        SymbolGlyph(RcSymbols.CHEVRON_RIGHT)
                          .fontSize(18)
                          .fontColor([this.palette().label3])
                          .renderingStrategy(SymbolRenderingStrategy.SINGLE)
                          .rotate({ angle: this.etExpanded ? 90 : 0 })
                          .animation({ duration: 200, curve: Curve.EaseInOut })
                      }
                      .width('100%')
                      .constraintSize({ minHeight: 54 })
                      .padding({ left: 16, right: 14, top: 10, bottom: 10 })
                      .alignItems(VerticalAlign.Center)
                      .onClick(() => {
                        haptics.tap();
                        this.etExpanded = !this.etExpanded;
                      })

                      if (this.etExpanded) {
                        HairlineDivider({ insetStart: 16 })

                        // Room Name
                        Row({ space: 10 }) {
                          Text(isEnglish() ? 'Room' : '房间名')
                            .fontSize(14.5)
                            .fontWeight(FontWeight.Medium)
                            .fontColor(this.palette().label)
                            .constraintSize({ minWidth: 76 })

                          TextInput({
                            text: this.etRoomName,
                            placeholder: isEnglish() ? 'Enter room name' : '输入房间名',
                          })
                            .layoutWeight(1)
                            .height(40)
                            .backgroundColor('#00000000')
                            .textAlign(TextAlign.End)
                            .fontSize(14.5)
                            .fontColor(this.palette().label)
                            .placeholderColor(this.palette().label3)
                            .onChange((val: string) => {
                              this.etRoomName = val.replace(/\n/g, '');
                            })
                        }
                        .width('100%')
                        .constraintSize({ minHeight: 48 })
                        .padding({ left: 16, right: 16 })
                        .alignItems(VerticalAlign.Center)

                        HairlineDivider({ insetStart: 16 })

                        // Room Password
                        Row({ space: 8 }) {
                          Text(isEnglish() ? 'Password' : '密码')
                            .fontSize(14.5)
                            .fontWeight(FontWeight.Medium)
                            .fontColor(this.palette().label)
                            .constraintSize({ minWidth: 76 })

                          TextInput({
                            text: this.etRoomSecret,
                            placeholder: isEnglish() ? 'Room password' : '输入房间密码',
                          })
                            .layoutWeight(1)
                            .height(40)
                            .backgroundColor('#00000000')
                            .textAlign(TextAlign.End)
                            .fontSize(14.5)
                            .fontColor(this.palette().label)
                            .placeholderColor(this.palette().label3)
                            .type(this.etShowSecret ? InputType.Normal : InputType.Password)
                            .showPasswordIcon(false)
                            .onChange((val: string) => {
                              this.etRoomSecret = val.replace(/\n/g, '');
                            })

                          Stack({ alignContent: Alignment.Center }) {
                            SymbolGlyph(this.etShowSecret ? RcSymbols.EYE_SLASH : $r('sys.symbol.eye'))
                              .fontSize(16)
                              .fontColor([this.etShowSecret ? this.palette().accent : this.palette().label3])
                              .renderingStrategy(SymbolRenderingStrategy.SINGLE)
                          }
                          .width(30)
                          .height(30)
                          .onClick(() => {
                            haptics.tap();
                            this.etShowSecret = !this.etShowSecret;
                          })
                        }
                        .width('100%')
                        .constraintSize({ minHeight: 48 })
                        .padding({ left: 16, right: 12 })
                        .alignItems(VerticalAlign.Center)

                        HairlineDivider({ insetStart: 16 })

                        // Advanced Nodes Row
                        Row({ space: 10 }) {
                          Text(isEnglish() ? 'Advanced Nodes' : '高级节点')
                            .fontSize(14.5)
                            .fontWeight(FontWeight.Medium)
                            .fontColor(this.palette().label)
                            .layoutWeight(1)

                          Text(
                            isEnglish()
                              ? `${this.activeNodeCount()} nodes`
                              : `${this.activeNodeCount()} 个节点`,
                          )
                            .fontSize(13.5)
                            .fontColor(this.palette().label2)

                          SymbolGlyph(RcSymbols.CHEVRON_RIGHT)
                            .fontSize(18)
                            .fontColor([this.palette().label3])
                            .renderingStrategy(SymbolRenderingStrategy.SINGLE)
                        }
                        .width('100%')
                        .constraintSize({ minHeight: 48 })
                        .padding({ left: 16, right: 14 })
                        .alignItems(VerticalAlign.Center)
                        .onClick(() => {
                          haptics.tap();
                          this.etNodesSheetOpen = true;
                        })

                        HairlineDivider({ insetStart: 16 })

                        // EasyTier Bottom Action Row
                        Row({ space: 10 }) {
                          ActionPillButton({
                            text: isEnglish() ? 'Scan QR' : '扫码导入',
                            btnStyle: 'secondary',
                            onTap: () => {
                              this.onOpenScanner();
                            },
                          })

                          Blank()
                            .layoutWeight(1)

                          if (this.etSavedBadge) {
                            Row({ space: 5 }) {
                              SymbolGlyph(RcSymbols.CHECK)
                                .fontSize(14)
                                .fontColor([this.palette().greenText])
                                .renderingStrategy(SymbolRenderingStrategy.SINGLE)
                              Text(isEnglish() ? 'Saved' : '已保存')
                                .fontSize(13)
                                .fontWeight(600)
                                .fontColor(this.palette().greenText)
                            }
                            .alignItems(VerticalAlign.Center)
                          } else {
                            ActionPillButton({
                              text: isEnglish() ? 'Save' : '保存',
                              btnStyle: 'primary',
                              enabledState: this.etRoomName.trim().length > 0,
                              onTap: () => {
                                this.saveEasyTierConfig();
                              },
                            })
                          }
                        }
                        .width('100%')
                        .padding({ left: 16, right: 16, top: 10, bottom: 12 })
                        .alignItems(VerticalAlign.Center)
                      }

                      HairlineDivider({ insetStart: 16 })

                      // Auto-Unlock Plugin Header
                      Row({ space: 10 }) {
                        Column({ space: 2 }) {
                          Text(isEnglish() ? 'Auto-Unlock' : '自动解锁')
                            .fontSize(15)
                            .fontWeight(FontWeight.Regular)
                            .fontColor(this.palette().label)
                            .width('100%')

                          Text(
                            this.configuredAutoUnlockCount() > 0
                              ? (isEnglish()
                                ? `${this.configuredAutoUnlockCount()} computer(s) configured`
                                : `已配置 ${this.configuredAutoUnlockCount()} 台电脑`)
                              : (isEnglish()
                                ? 'Unlock remote Windows automatically'
                                : '连接时自动解锁远程电脑'),
                          )
                            .fontSize(12.5)
                            .fontColor(this.palette().label2)
                            .maxLines(1)
                            .textOverflow({ overflow: TextOverflow.Ellipsis })
                            .width('100%')
                        }
                        .layoutWeight(1)
                        .alignItems(HorizontalAlign.Start)

                        SymbolGlyph(RcSymbols.CHEVRON_RIGHT)
                          .fontSize(18)
                          .fontColor([this.palette().label3])
                          .renderingStrategy(SymbolRenderingStrategy.SINGLE)
                          .rotate({ angle: this.autoUnlockExpanded ? 90 : 0 })
                          .animation({ duration: 200, curve: Curve.EaseInOut })
                      }
                      .width('100%')
                      .constraintSize({ minHeight: 54 })
                      .padding({ left: 16, right: 14, top: 10, bottom: 10 })
                      .alignItems(VerticalAlign.Center)
                      .onClick(() => {
                        haptics.tap();
                        this.autoUnlockExpanded = !this.autoUnlockExpanded;
                      })

                      if (this.autoUnlockExpanded) {
                        HairlineDivider({ insetStart: 16 })

                        if (this.pairedComputers().length === 0) {
                          Text(
                            isEnglish()
                              ? 'Remember a computer first to configure auto-unlock.'
                              : '先在设备列表中「记住」电脑后，即可配置自动解锁。',
                          )
                            .fontSize(13)
                            .fontColor(this.palette().label3)
                            .width('100%')
                            .padding({ left: 16, right: 16, top: 12, bottom: 14 })
                        } else {
                          Column() {
                            ForEach(
                              this.pairedComputers(),
                              (dev: DeviceInfo, idx: number) => {
                                if (idx > 0) {
                                  HairlineDivider({ insetStart: 16 })
                                }
                                Row({ space: 10 }) {
                                  Column({ space: 2 }) {
                                    Text(dev.name.length > 0 ? dev.name : dev.id)
                                      .fontSize(14.5)
                                      .fontWeight(FontWeight.Medium)
                                      .fontColor(this.palette().label)
                                      .maxLines(1)
                                      .textOverflow({ overflow: TextOverflow.Ellipsis })
                                      .width('100%')

                                    Text(
                                      this.findAutoUnlockEntry(dev.id)?.hasSecret
                                        ? (this.findAutoUnlockEntry(dev.id)?.isPin
                                          ? (isEnglish() ? 'PIN saved' : '已保存 PIN 码')
                                          : (isEnglish() ? 'Password saved' : '已保存密码'))
                                        : (isEnglish() ? 'Not configured' : '未配置'),
                                    )
                                      .fontSize(12)
                                      .fontColor(this.palette().label3)
                                      .width('100%')
                                  }
                                  .layoutWeight(1)
                                  .alignItems(HorizontalAlign.Start)

                                  if (this.findAutoUnlockEntry(dev.id)?.hasSecret) {
                                    RcSwitch({
                                      checked: this.findAutoUnlockEntry(dev.id)?.enabled ?? false,
                                      darkOverlay: false,
                                      onCheckedChange: (checked: boolean) => {
                                        const cur = this.findAutoUnlockEntry(dev.id);
                                        if (cur) {
                                          this.upsertAutoUnlockEntry({
                                            peerId: cur.peerId,
                                            enabled: checked,
                                            isPin: cur.isPin,
                                            hasSecret: cur.hasSecret,
                                            secret: cur.secret,
                                          });
                                        }
                                      },
                                    })
                                  } else {
                                    SymbolGlyph(RcSymbols.CHEVRON_RIGHT)
                                      .fontSize(18)
                                      .fontColor([this.palette().label3])
                                      .renderingStrategy(SymbolRenderingStrategy.SINGLE)
                                  }
                                }
                                .width('100%')
                                .constraintSize({ minHeight: 50 })
                                .padding({ left: 16, right: 14, top: 8, bottom: 8 })
                                .alignItems(VerticalAlign.Center)
                                .onClick(() => {
                                  haptics.tap();
                                  this.openAutoUnlockSheet(dev);
                                })
                              },
                              (dev: DeviceInfo) => dev.id,
                            )
                          }
                          .width('100%')
                        }
                      }
                    }
                    .width('100%')
                  }
                }
                .width('100%')
              }
              .width('100%')

              // 6. About
              Column() {
                this.sectionTitleBuilder(t('settings.secAbout'))
                Column() {
                  SectionCard({ cornerRadius: 22 }) {
                    Row({ space: 10 }) {
                      Column({ space: 2 }) {
                        Text(t('common.appName'))
                          .fontSize(15)
                          .fontWeight(FontWeight.Regular)
                          .fontColor(this.palette().label)
                          .width('100%')

                        Text(
                          this.updatePhase === 'checking'
                            ? t('upd.checking')
                            : (this.updatePhase === 'upToDate'
                              ? `v${this.appVersionName} · ${t('upd.upToDate')}`
                              : (this.updatePhase === 'available'
                                ? t('upd.found', [this.latestVersion])
                                : (this.updatePhase === 'failed'
                                  ? t('upd.failed', [this.updateError])
                                  : `v${this.appVersionName}`))),
                        )
                          .fontSize(12.5)
                          .fontColor(this.updatePhase === 'failed' ? this.palette().red : this.palette().label2)
                          .maxLines(1)
                          .textOverflow({ overflow: TextOverflow.Ellipsis })
                          .width('100%')
                      }
                      .layoutWeight(1)
                      .alignItems(HorizontalAlign.Start)

                      ActionPillButton({
                        text: this.updatePhase === 'checking'
                          ? t('upd.checkingBtn')
                          : ((this.updatePhase === 'upToDate' || this.updatePhase === 'failed')
                            ? t('upd.recheckBtn')
                            : t('upd.checkBtn')),
                        btnStyle: 'secondary',
                        enabledState: this.updatePhase !== 'checking',
                        onTap: () => {
                          this.triggerUpdateCheck();
                        },
                      })
                    }
                    .width('100%')
                    .constraintSize({ minHeight: 54 })
                    .padding({ left: 16, right: 14, top: 10, bottom: 10 })
                    .alignItems(VerticalAlign.Center)
                    .onClick(() => {
                      haptics.tap();
                      this.onOpenReleaseNotes();
                    })
                  }
                }
                .width('100%')
              }
              .width('100%')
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
        .layoutWeight(1)
        .align(Alignment.Top)
        .scrollBar(BarState.Off)
        .edgeEffect(EdgeEffect.Spring)
      }
      .width('100%')
      .height('100%')
      .padding({ top: this.safeTop })

      if (this.nameDialogOpen) {
        this.deviceNameDialogBuilder()
      }

      if (this.etNodesSheetOpen) {
        this.easyTierNodesSheetBuilder()
      }

      if (this.unlockSheetDevice !== undefined) {
        this.autoUnlockSheetBuilder()
      }
    }
    .width('100%')
    .height('100%')
  }
}
