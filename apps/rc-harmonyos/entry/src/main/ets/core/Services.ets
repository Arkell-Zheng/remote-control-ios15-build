import { common, wantAgent, WantAgent } from '@kit.AbilityKit';
import { preferences } from '@kit.ArkData';
import { backgroundTaskManager } from '@kit.BackgroundTasksKit';
import { pasteboard } from '@kit.BasicServicesKit';
import { fileIo, picker } from '@kit.CoreFileKit';
import { image } from '@kit.ImageKit';
import { connection } from '@kit.NetworkKit';
import { hilog } from '@kit.PerformanceAnalysisKit';
import { vibrator } from '@kit.SensorServiceKit';
import * as libentry from 'libentry.so';
import { getActiveAbilityContext } from '../entryability/EntryAbility';
import { AppLang } from '../theme/Strings';
import { AppPrefs, createDefaultPrefs, ThemeMode, TouchMode } from './Models';

const LOG_DOMAIN: number = 0x0000;
const LOG_TAG: string = 'RemoteServices';
const PREFS_STORE_NAME: string = 'rc_app_prefs';
const PREFS_KEY_JSON: string = 'prefs_json';

function parseThemeMode(val: Object | undefined): ThemeMode {
  if (val === 'dark') {
    return 'dark';
  }
  if (val === 'light') {
    return 'light';
  }
  return 'system';
}

function parseAppLang(val: Object | undefined): AppLang {
  if (val === 'en') {
    return 'en';
  }
  if (val === 'zh') {
    return 'zh';
  }
  return 'system';
}

function parseTouchMode(val: Object | undefined): TouchMode {
  if (val === 'direct') {
    return 'direct';
  }
  return 'trackpad';
}

export class PrefsService {
  private store: preferences.Preferences | undefined = undefined;
  private cached: AppPrefs = createDefaultPrefs();

  async init(context: common.UIAbilityContext): Promise<void> {
    try {
      const store: preferences.Preferences = await preferences.getPreferences(context, PREFS_STORE_NAME);
      this.store = store;
      const raw: preferences.ValueType = await store.get(PREFS_KEY_JSON, '');
      if (typeof raw === 'string' && raw.length > 0) {
        const parsed: Object = JSON.parse(raw) as Object;
        if (parsed !== null && typeof parsed === 'object' && !Array.isArray(parsed)) {
          const obj: Record<string, Object> = parsed as Record<string, Object>;
          const defaults: AppPrefs = createDefaultPrefs();
          this.cached = {
            themeMode: parseThemeMode(obj['themeMode']),
            language: parseAppLang(obj['language']),
            deviceName: typeof obj['deviceName'] === 'string' ? obj['deviceName'] as string : defaults.deviceName,
            touchMode: parseTouchMode(obj['touchMode']),
            trackpadSensitivity: typeof obj['trackpadSensitivity'] === 'number'
              ? obj['trackpadSensitivity'] as number
              : defaults.trackpadSensitivity,
            naturalScroll: typeof obj['naturalScroll'] === 'boolean'
              ? obj['naturalScroll'] as boolean
              : defaults.naturalScroll,
            showStatsHud: typeof obj['showStatsHud'] === 'boolean'
              ? obj['showStatsHud'] as boolean
              : defaults.showStatsHud,
            defaultQuality: typeof obj['defaultQuality'] === 'string'
              ? obj['defaultQuality'] as string
              : defaults.defaultQuality,
            defaultFps: typeof obj['defaultFps'] === 'number'
              ? obj['defaultFps'] as number
              : defaults.defaultFps,
            primaryRelayUrl: typeof obj['primaryRelayUrl'] === 'string'
              ? obj['primaryRelayUrl'] as string
              : defaults.primaryRelayUrl,
            easyTierCode: typeof obj['easyTierCode'] === 'string'
              ? obj['easyTierCode'] as string
              : defaults.easyTierCode,
            hapticsEnabled: typeof obj['hapticsEnabled'] === 'boolean'
              ? obj['hapticsEnabled'] as boolean
              : defaults.hapticsEnabled,
          };
        }
      }
    } catch {
      hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Failed to initialize preferences store.');
    }
  }

  get(): AppPrefs {
    return this.cached;
  }

  save(prefs: AppPrefs): void {
    this.cached = {
      themeMode: prefs.themeMode,
      language: prefs.language,
      deviceName: prefs.deviceName,
      touchMode: prefs.touchMode,
      trackpadSensitivity: prefs.trackpadSensitivity,
      naturalScroll: prefs.naturalScroll,
      showStatsHud: prefs.showStatsHud,
      defaultQuality: prefs.defaultQuality,
      defaultFps: prefs.defaultFps,
      primaryRelayUrl: prefs.primaryRelayUrl,
      easyTierCode: prefs.easyTierCode,
      hapticsEnabled: prefs.hapticsEnabled,
    };
    const store: preferences.Preferences | undefined = this.store;
    if (!store) {
      return;
    }
    try {
      const jsonText: string = JSON.stringify(this.cached);
      store.put(PREFS_KEY_JSON, jsonText).then((): void => {
        store.flush().catch(() => {
          hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Failed to flush preferences.');
        });
      }).catch(() => {
        hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Failed to persist preferences.');
      });
    } catch {
      hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Failed to serialize preferences.');
    }
  }
}

function isIpv4Address(addr: string): boolean {
  const parts: string[] = addr.split('.');
  if (parts.length !== 4) {
    return false;
  }
  for (let i = 0; i < 4; i++) {
    const p: string = parts[i];
    if (p.length === 0 || p.length > 3) {
      return false;
    }
    const n: number = Number(p);
    if (!Number.isInteger(n) || n < 0 || n > 255) {
      return false;
    }
  }
  return true;
}

function computeIpv4Subnet(addr: string, prefixLen: number): string {
  const parts: string[] = addr.split('.');
  if (parts.length !== 4) {
    return '';
  }
  const octets: number[] = [
    Number(parts[0]),
    Number(parts[1]),
    Number(parts[2]),
    Number(parts[3]),
  ];
  const clampedPrefix: number = Math.max(0, Math.min(32, Math.round(prefixLen)));
  let remaining: number = clampedPrefix;
  const masked: number[] = [0, 0, 0, 0];
  for (let i = 0; i < 4; i++) {
    if (remaining >= 8) {
      masked[i] = octets[i];
      remaining -= 8;
    } else if (remaining > 0) {
      const mask: number = (0xFF << (8 - remaining)) & 0xFF;
      masked[i] = octets[i] & mask;
      remaining = 0;
    } else {
      masked[i] = 0;
    }
  }
  return `${masked[0]}.${masked[1]}.${masked[2]}.${masked[3]}/${clampedPrefix}`;
}

function computeIpv4Broadcast(addr: string, prefixLen: number): string {
  const parts: string[] = addr.split('.');
  if (parts.length !== 4) {
    return '';
  }
  const clampedPrefix: number = Math.round(prefixLen);
  if (clampedPrefix < 1 || clampedPrefix > 31) {
    return '';
  }
  const ipInt: number =
    ((Number(parts[0]) & 0xFF) << 24) |
    ((Number(parts[1]) & 0xFF) << 16) |
    ((Number(parts[2]) & 0xFF) << 8) |
    (Number(parts[3]) & 0xFF);
  const mask: number = (-1 << (32 - clampedPrefix));
  const bcast: number = ipInt | (~mask);
  return `${(bcast >>> 24) & 0xFF}.${(bcast >>> 16) & 0xFF}.${(bcast >>> 8) & 0xFF}.${bcast & 0xFF}`;
}

export class NetworkWatcher {
  private netConn: connection.NetConnection | undefined = undefined;
  private started: boolean = false;
  private debounceTimer: number = -1;

  async prime(): Promise<void> {
    try {
      await this.refreshNetworkPropertiesAsync(false);
    } catch {
      // Ignore transient pre-init network query errors.
    }
  }

  start(): void {
    if (this.started) {
      return;
    }
    this.started = true;
    this.refreshNetworkProperties(false);
    try {
      const conn: connection.NetConnection = connection.createNetConnection();
      this.netConn = conn;
      conn.on('netAvailable', (): void => {
        this.scheduleNotify();
      });
      conn.on('netConnectionPropertiesChange', (): void => {
        this.scheduleNotify();
      });
      conn.on('netLost', (): void => {
        this.scheduleNotify();
      });
      conn.register((err): void => {
        if (err) {
          hilog.warn(LOG_DOMAIN, LOG_TAG, 'NetConnection register failed: %{public}d', err.code);
        }
      });
    } catch {
      hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Failed to start NetworkWatcher.');
    }
  }

  stop(): void {
    if (this.debounceTimer !== -1) {
      clearTimeout(this.debounceTimer);
      this.debounceTimer = -1;
    }
    const conn: connection.NetConnection | undefined = this.netConn;
    this.netConn = undefined;
    this.started = false;
    if (conn) {
      try {
        conn.unregister((err): void => {
          if (err) {
            hilog.warn(LOG_DOMAIN, LOG_TAG, 'NetConnection unregister failed: %{public}d', err.code);
          }
        });
      } catch {
        // Ignore teardown errors.
      }
    }
  }

  private scheduleNotify(): void {
    if (this.debounceTimer !== -1) {
      clearTimeout(this.debounceTimer);
    }
    this.debounceTimer = setTimeout((): void => {
      this.debounceTimer = -1;
      this.refreshNetworkProperties(true);
    }, 400);
  }

  private refreshNetworkProperties(notifyChange: boolean): void {
    this.refreshNetworkPropertiesAsync(notifyChange).catch(() => {
      // Ignore transient network query errors.
    });
  }

  private async refreshNetworkPropertiesAsync(notifyChange: boolean): Promise<void> {
    const dnsList: string[] = [];
    const broadcasts: string[] = [];
    const subnets: string[] = [];

    let defaultNet: connection.NetHandle | undefined = undefined;
    try {
      const candidate: connection.NetHandle = await connection.getDefaultNet();
      if (candidate && candidate.netId !== 0) {
        defaultNet = candidate;
      }
    } catch {
      // Offline or default net unavailable.
    }

    let allNets: Array<connection.NetHandle> = [];
    try {
      allNets = await connection.getAllNets();
    } catch {
      allNets = [];
    }
    if (allNets.length === 0 && defaultNet) {
      allNets = [defaultNet];
    }

    if (defaultNet) {
      try {
        const defaultProps: connection.ConnectionProperties = await connection.getConnectionProperties(defaultNet);
        const dnses: Array<connection.NetAddress> = defaultProps.dnses ?? [];
        for (let i = 0; i < dnses.length; i++) {
          const addr: string = dnses[i].address;
          if (addr && addr.length > 0 && !dnsList.includes(addr)) {
            dnsList.push(addr);
          }
        }
      } catch {
        // Ignore default net property errors.
      }
    }

    for (let idx = 0; idx < allNets.length; idx++) {
      const netHandle: connection.NetHandle = allNets[idx];
      if (!netHandle || netHandle.netId === 0) {
        continue;
      }
      try {
        const caps: connection.NetCapabilities = await connection.getNetCapabilities(netHandle);
        const bearerTypes: Array<connection.NetBearType> = caps.bearerTypes ?? [];
        const isLanBearer: boolean =
          bearerTypes.includes(connection.NetBearType.BEARER_WIFI) ||
          bearerTypes.includes(connection.NetBearType.BEARER_ETHERNET);
        const isCellularOrVpn: boolean =
          bearerTypes.includes(connection.NetBearType.BEARER_CELLULAR) ||
          bearerTypes.includes(connection.NetBearType.BEARER_VPN);
        if (!isLanBearer && isCellularOrVpn) {
          continue;
        }
        const props: connection.ConnectionProperties = await connection.getConnectionProperties(netHandle);
        if (dnsList.length === 0) {
          const dnses: Array<connection.NetAddress> = props.dnses ?? [];
          for (let i = 0; i < dnses.length; i++) {
            const addr: string = dnses[i].address;
            if (addr && addr.length > 0 && !dnsList.includes(addr)) {
              dnsList.push(addr);
            }
          }
        }
        const linkAddrs: Array<connection.LinkAddress> = props.linkAddresses ?? [];
        for (let i = 0; i < linkAddrs.length; i++) {
          const link: connection.LinkAddress = linkAddrs[i];
          const addr: string = link.address.address;
          const prefixLen: number = link.prefixLength;
          if (addr && isIpv4Address(addr) && !addr.startsWith('127.') && !addr.startsWith('169.254.')) {
            const bcast: string = computeIpv4Broadcast(addr, prefixLen);
            if (bcast.length > 0 && !broadcasts.includes(bcast)) {
              broadcasts.push(bcast);
            }
            if (prefixLen >= 16 && prefixLen <= 30) {
              const hostCidr: string = `${addr}/${prefixLen}`;
              if (!subnets.includes(hostCidr)) {
                subnets.push(hostCidr);
              }
            }
          }
        }
      } catch {
        // Ignore per-network query errors.
      }
    }

    hilog.info(
      LOG_DOMAIN,
      LOG_TAG,
      'Network props: dns=%{public}s broadcasts=%{public}s subnets=%{public}s',
      dnsList.join(','),
      broadcasts.join(','),
      subnets.join(',')
    );

    try {
      libentry.setDnsServers(dnsList.join(','));
      libentry.setBroadcasts(broadcasts.join(','));
      libentry.setLocalSubnets(subnets.join(','));
      if (notifyChange) {
        libentry.networkChanged();
      }
      if (broadcasts.length > 0) {
        libentry.triggerScan();
      }
    } catch {
      // Native engine may not be ready.
    }
  }
}

export class HapticsService {
  private vibrate(durationMs: number): void {
    if (!prefsService.get().hapticsEnabled) {
      return;
    }
    try {
      const effect: vibrator.VibrateEffect = {
        type: 'time',
        duration: durationMs,
      };
      const attr: vibrator.VibrateAttribute = {
        usage: 'touch',
      };
      vibrator.startVibration(effect, attr).catch(() => {
        // Device may lack vibrator or permission.
      });
    } catch {
      // Ignore unsupported vibrator calls.
    }
  }

  tap(): void {
    this.vibrate(10);
  }

  light(): void {
    this.vibrate(8);
  }

  click(): void {
    this.vibrate(12);
  }

  medium(): void {
    this.vibrate(16);
  }

  heavy(): void {
    this.vibrate(24);
  }

  selection(): void {
    this.vibrate(6);
  }

  success(): void {
    this.vibrate(14);
  }

  error(): void {
    this.vibrate(28);
  }
}

export class ClipboardService {
  async readText(): Promise<string> {
    try {
      const sysBoard: pasteboard.SystemPasteboard = pasteboard.getSystemPasteboard();
      const data: pasteboard.PasteData = await sysBoard.getData();
      const text: string = data.getPrimaryText();
      return text ?? '';
    } catch {
      return '';
    }
  }

  async writeText(text: string): Promise<boolean> {
    try {
      const sysBoard: pasteboard.SystemPasteboard = pasteboard.getSystemPasteboard();
      const data: pasteboard.PasteData = pasteboard.createData(pasteboard.MIMETYPE_TEXT_PLAIN, text);
      await sysBoard.setData(data);
      return true;
    } catch {
      return false;
    }
  }

  async writeImage(png: ArrayBuffer): Promise<boolean> {
    try {
      const source: image.ImageSource = image.createImageSource(png);
      const pm: image.PixelMap = await source.createPixelMap();
      source.release().catch(() => {
        // Ignore release error.
      });
      const sysBoard: pasteboard.SystemPasteboard = pasteboard.getSystemPasteboard();
      const data: pasteboard.PasteData = pasteboard.createData(pasteboard.MIMETYPE_PIXELMAP, pm);
      await sysBoard.setData(data);
      return true;
    } catch {
      return false;
    }
  }

  async pushToHost(): Promise<boolean> {
    const text: string = await this.readText();
    if (text.length === 0) {
      return false;
    }
    try {
      libentry.sendClipboardText(text);
      return true;
    } catch {
      return false;
    }
  }
}

function extractFileName(uri: string, fallbackIndex: number): string {
  const clean: string = decodeURIComponent(uri);
  const slashIdx: number = clean.lastIndexOf('/');
  const rawName: string = slashIdx >= 0 ? clean.substring(slashIdx + 1) : clean;
  const sanitized: string = rawName.replace(/[\\/:*?"<>|]/g, '_').trim();
  if (sanitized.length > 0) {
    return sanitized;
  }
  return `file_${fallbackIndex}`;
}

export class FilePickerService {
  async pickFiles(): Promise<string[]> {
    const ctx: common.UIAbilityContext | undefined = getActiveAbilityContext();
    const docPicker: picker.DocumentViewPicker = ctx
      ? new picker.DocumentViewPicker(ctx)
      : new picker.DocumentViewPicker();
    const options: picker.DocumentSelectOptions = new picker.DocumentSelectOptions();
    const uris: Array<string> = await docPicker.select(options);
    if (!uris || uris.length === 0) {
      return [];
    }
    if (!ctx) {
      return uris;
    }
    const stagedPaths: string[] = [];
    const stageDir: string = `${ctx.cacheDir}/rc_outgoing`;
    try {
      fileIo.mkdirSync(stageDir, true);
    } catch {
      // Directory may already exist.
    }
    for (let i = 0; i < uris.length; i++) {
      const uri: string = uris[i];
      const fileName: string = extractFileName(uri, i);
      const destPath: string = `${stageDir}/${Date.now()}_${i}_${fileName}`;
      try {
        const srcFile: fileIo.File = fileIo.openSync(uri, fileIo.OpenMode.READ_ONLY);
        const destFile: fileIo.File = fileIo.openSync(
          destPath,
          fileIo.OpenMode.CREATE | fileIo.OpenMode.WRITE_ONLY | fileIo.OpenMode.TRUNC
        );
        try {
          fileIo.copyFileSync(srcFile.fd, destFile.fd);
          stagedPaths.push(destPath);
        } finally {
          fileIo.closeSync(destFile);
          fileIo.closeSync(srcFile);
        }
      } catch {
        hilog.warn(LOG_DOMAIN, LOG_TAG, 'Failed to stage picked file index %{public}d', i);
      }
    }
    return stagedPaths;
  }
}

export class BackgroundService {
  private running: boolean = false;

  async start(context?: common.UIAbilityContext): Promise<void> {
    if (this.running) {
      return;
    }
    const ctx: common.UIAbilityContext | undefined = context ?? getActiveAbilityContext();
    if (!ctx) {
      return;
    }
    try {
      const agentInfo: wantAgent.WantAgentInfo = {
        wants: [
          {
            bundleName: ctx.abilityInfo.bundleName,
            abilityName: ctx.abilityInfo.name,
          },
        ],
        actionType: wantAgent.OperationType.START_ABILITY,
        requestCode: 0,
        actionFlags: [wantAgent.WantAgentFlags.UPDATE_PRESENT_FLAG],
      };
      const agent: WantAgent = await wantAgent.getWantAgent(agentInfo);
      await backgroundTaskManager.startBackgroundRunning(
        ctx,
        backgroundTaskManager.BackgroundMode.DATA_TRANSFER,
        agent
      );
      this.running = true;
    } catch {
      hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Background running not available; continuing in foreground.');
    }
  }

  async stop(context?: common.UIAbilityContext): Promise<void> {
    if (!this.running) {
      return;
    }
    const ctx: common.UIAbilityContext | undefined = context ?? getActiveAbilityContext();
    this.running = false;
    if (!ctx) {
      return;
    }
    try {
      await backgroundTaskManager.stopBackgroundRunning(ctx);
    } catch {
      // Ignore stop failures.
    }
  }
}

export const prefsService: PrefsService = new PrefsService();
export const networkWatcher: NetworkWatcher = new NetworkWatcher();
export const haptics: HapticsService = new HapticsService();
export const clipboardService: ClipboardService = new ClipboardService();
export const filePickerService: FilePickerService = new FilePickerService();
export const backgroundService: BackgroundService = new BackgroundService();
