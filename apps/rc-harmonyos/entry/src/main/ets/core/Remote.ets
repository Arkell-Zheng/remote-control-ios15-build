import { display, LengthMetricsUnit } from '@kit.ArkUI';
import { util } from '@kit.ArkTS';
import { image } from '@kit.ImageKit';
import { hilog } from '@kit.PerformanceAnalysisKit';
import * as libentry from 'libentry.so';
import {
  AudioState,
  createDefaultAudioState,
  createDefaultCursorState,
  createDefaultLockState,
  createDefaultPrivacyState,
  createEmptyStats,
  createEmptyStreamInfo,
  CursorShapeEntry,
  CursorState,
  DeviceInfo,
  DoctorCheck,
  DoctorReport,
  FilePendingInfo,
  FileTransferJob,
  ImeTargetState,
  LockState,
  MonitorInfo,
  PrivacyScreenState,
  SessionStats,
  StreamInfo,
  WindowInfo,
} from './Models';
import { clipboardService } from './Services';

const LOG_DOMAIN: number = 0x0000;
const LOG_TAG: string = 'RemoteCore';
const HOST_COORD_MAX: number = 65535;
const APP_ICON_CAP: number = 64;
const WINDOW_THUMB_CAP: number = 32;
const CURSOR_SHAPE_CAP: number = 32;

const textDecoder: util.TextDecoder = util.TextDecoder.create('utf-8', { ignoreBOM: true });

function readString(obj: Record<string, Object>, key: string, fallback: string = ''): string {
  const val: Object | undefined = obj[key];
  if (typeof val === 'string') {
    return val;
  }
  if (typeof val === 'number' && Number.isFinite(val)) {
    return String(val);
  }
  return fallback;
}

function readNumber(obj: Record<string, Object>, key: string, fallback: number = 0): number {
  const val: Object | undefined = obj[key];
  if (typeof val === 'number' && Number.isFinite(val)) {
    return val;
  }
  if (typeof val === 'string' && val.length > 0) {
    const parsed: number = Number(val);
    if (Number.isFinite(parsed)) {
      return parsed;
    }
  }
  return fallback;
}

function readBool(obj: Record<string, Object>, key: string, fallback: boolean = false): boolean {
  const val: Object | undefined = obj[key];
  if (typeof val === 'boolean') {
    return val;
  }
  return fallback;
}

function clamp01(v: number): number {
  if (v < 0) {
    return 0;
  }
  if (v > 1) {
    return 1;
  }
  return v;
}

function parseObject(raw: string): Record<string, Object> | null {
  if (!raw || raw.length === 0) {
    return null;
  }
  try {
    const parsed: Object = JSON.parse(raw) as Object;
    if (parsed !== null && typeof parsed === 'object' && !Array.isArray(parsed)) {
      return parsed as Record<string, Object>;
    }
  } catch {
    // Ignore malformed JSON payloads.
  }
  return null;
}

function parseArray(raw: string): Array<Object> {
  if (!raw || raw.length === 0) {
    return [];
  }
  try {
    const parsed: Object = JSON.parse(raw) as Object;
    if (Array.isArray(parsed)) {
      return parsed as Array<Object>;
    }
  } catch {
    // Ignore malformed JSON arrays.
  }
  return [];
}

function safeReleasePixelMap(pm: image.PixelMap | undefined): void {
  if (!pm) {
    return;
  }
  try {
    pm.release().catch(() => {
      // Ignore double-release or native teardown errors.
    });
  } catch {
    // Ignore synchronous release failures.
  }
}

function lruGet<K, V>(cache: Map<K, V>, key: K): V | undefined {
  const value: V | undefined = cache.get(key);
  if (value !== undefined) {
    cache.delete(key);
    cache.set(key, value);
  }
  return value;
}

function lruPut<K, V>(
  cache: Map<K, V>,
  key: K,
  value: V,
  maxSize: number,
  onEvict: (evicted: V) => void
): void {
  const existing: V | undefined = cache.get(key);
  if (existing !== undefined) {
    cache.delete(key);
    onEvict(existing);
  }
  cache.set(key, value);
  while (cache.size > maxSize) {
    const iter: IteratorResult<K> = cache.keys().next();
    if (iter.done) {
      break;
    }
    const oldestKey: K = iter.value;
    const oldestVal: V | undefined = cache.get(oldestKey);
    cache.delete(oldestKey);
    if (oldestVal !== undefined) {
      onEvict(oldestVal);
    }
  }
}

function mapDeviceInfo(obj: Record<string, Object>): DeviceInfo {
  const id: string = readString(obj, 'id') || readString(obj, 'idHex') || readString(obj, 'id_hex');
  const status: string = readString(obj, 'status', 'offline');
  const onlineVal: Object | undefined = obj['isOnline'] !== undefined ? obj['isOnline'] : obj['online'];
  const isOnline: boolean = typeof onlineVal === 'boolean' ? onlineVal : status === 'online';
  const rttMs: number = readNumber(obj, 'rttMs', readNumber(obj, 'rtt_ms', 0));
  return {
    id: id,
    name: readString(obj, 'name', id),
    form: readString(obj, 'form', 'desktop'),
    status: status,
    path: readString(obj, 'path'),
    rttMs: rttMs,
    remembered: readBool(obj, 'remembered', false),
    ask: readString(obj, 'ask', 'none'),
    error: readString(obj, 'error'),
    isOnline: isOnline,
  };
}

function mapMonitorInfo(obj: Record<string, Object>, fallbackIndex: number): MonitorInfo {
  const idx: number = readNumber(obj, 'index', fallbackIndex);
  const isVirtRaw: Object | undefined = obj['isVirtual'] !== undefined ? obj['isVirtual'] : obj['is_virtual'];
  const isVirtual: boolean = typeof isVirtRaw === 'boolean'
    ? isVirtRaw
    : readBool(obj, 'virtual', false);
  const scaleRaw: number = readNumber(
    obj,
    'scalePercent',
    readNumber(obj, 'scale_percent', readNumber(obj, 'dpiPercent', readNumber(obj, 'dpi_percent', 100)))
  );
  return {
    index: idx,
    id: readString(obj, 'id', ''),
    width: readNumber(obj, 'width', 0),
    height: readNumber(obj, 'height', 0),
    hz: readNumber(obj, 'hz', readNumber(obj, 'refreshHz', 60)),
    primary: readBool(obj, 'primary', false),
    isVirtual: isVirtual,
    slot: readNumber(obj, 'slot', 0),
    kind: readNumber(obj, 'kind', 0),
    scalePercent: scaleRaw,
  };
}

function mapWindowInfo(obj: Record<string, Object>): WindowInfo {
  const hwnd: string = readString(obj, 'hwnd');
  const id: string = readString(obj, 'id', hwnd);
  return {
    hwnd: hwnd,
    id: id,
    appKey: readString(obj, 'appKey', readString(obj, 'app_key')),
    appName: readString(obj, 'appName', readString(obj, 'app_name')),
    title: readString(obj, 'title'),
    monitor: readNumber(obj, 'monitor', 0),
    minimized: readBool(obj, 'minimized', false),
  };
}

function mapFilePending(obj: Record<string, Object>): FilePendingInfo | undefined {
  const id: string = readString(obj, 'batch', readString(obj, 'id'));
  if (id.length === 0) {
    return undefined;
  }
  const namesRaw: Object | undefined = obj['names'];
  const names: string[] = [];
  if (Array.isArray(namesRaw)) {
    const arr: Array<Object> = namesRaw as Array<Object>;
    for (let i = 0; i < arr.length; i++) {
      if (typeof arr[i] === 'string') {
        names.push(arr[i] as string);
      }
    }
  }
  const textCount: number = readNumber(obj, 'textCount', readNumber(obj, 'text_count', 0));
  return {
    id: id,
    peerId: readString(obj, 'peer', readString(obj, 'peerId', readString(obj, 'peer_id'))),
    peerName: readString(obj, 'peerName', readString(obj, 'peer_name')),
    count: readNumber(obj, 'count', names.length),
    totalBytes: readNumber(obj, 'bytes', readNumber(obj, 'totalBytes', readNumber(obj, 'total_bytes', 0))),
    names: names,
    isText: readBool(obj, 'isText', readBool(obj, 'is_text', textCount > 0 && names.length === 0)),
    textPreview: readString(obj, 'textPreview', readString(obj, 'text_preview')),
  };
}

function mapFileTransferJob(obj: Record<string, Object>): FileTransferJob {
  return {
    id: readString(obj, 'id'),
    peerId: readString(obj, 'peerId', readString(obj, 'peer_id')),
    name: readString(obj, 'name'),
    direction: readString(obj, 'direction'),
    status: readString(obj, 'status'),
    bytesDone: readNumber(obj, 'bytesDone', readNumber(obj, 'bytes_done', 0)),
    bytesTotal: readNumber(obj, 'bytesTotal', readNumber(obj, 'bytes_total', 0)),
    error: readString(obj, 'error'),
  };
}

function mapDoctorReport(raw: string): DoctorReport {
  const obj: Record<string, Object> | null = parseObject(raw);
  if (obj === null) {
    return {
      level: 'warn',
      summary: raw,
      elapsedMs: 0,
      checks: [],
    };
  }
  const checks: DoctorCheck[] = [];
  const rawChecks: Object | undefined = obj['checks'];
  if (Array.isArray(rawChecks)) {
    const arr: Array<Object> = rawChecks as Array<Object>;
    for (let i = 0; i < arr.length; i++) {
      const item: Object = arr[i];
      if (item !== null && typeof item === 'object' && !Array.isArray(item)) {
        const rec: Record<string, Object> = item as Record<string, Object>;
        checks.push({
          level: readString(rec, 'level', 'info'),
          title: readString(rec, 'title', readString(rec, 'name')),
          value: readString(rec, 'value', readString(rec, 'status')),
          detail: readString(rec, 'detail', readString(rec, 'message')),
        });
      }
    }
  }
  return {
    level: readString(obj, 'level', 'ok'),
    summary: readString(obj, 'summary'),
    elapsedMs: readNumber(obj, 'elapsedMs', readNumber(obj, 'elapsed_ms', 0)),
    checks: checks,
  };
}

export class RemoteController {
  private initialized: boolean = false;
  private localDeviceId: string = '';
  private nextSessionToken: number = 1;
  private activeSessionToken: number = 0;
  private mediaRevision: number = 0;
  private mediaRevTimerId: number = -1;

  private appIcons: Map<string, image.PixelMap> = new Map<string, image.PixelMap>();
  private dockIcons: Map<string, image.PixelMap> = new Map<string, image.PixelMap>();
  private windowThumbs: Map<string, image.PixelMap> = new Map<string, image.PixelMap>();
  private cursorShapes: Map<number, CursorShapeEntry> = new Map<number, CursorShapeEntry>();

  private cursorSelection: number = 0;
  private cursorState: CursorState = createDefaultCursorState();
  private audioState: AudioState = createDefaultAudioState();
  private privacyState: PrivacyScreenState = createDefaultPrivacyState();
  private lockState: LockState = createDefaultLockState();
  private streamInfo: StreamInfo = createEmptyStreamInfo();
  private stats: SessionStats = createEmptyStats();

  constructor() {
    this.seedAppStorage();
  }

  private seedAppStorage(): void {
    AppStorage.setOrCreate('rcDevices', [] as DeviceInfo[]);
    AppStorage.setOrCreate('rcActivePeerId', '');
    AppStorage.setOrCreate('rcSessionToken', 0);
    AppStorage.setOrCreate('rcSessionState', 'idle');
    AppStorage.setOrCreate('rcSessionMessage', '');
    AppStorage.setOrCreate('rcStreamInfo', this.streamInfo);
    AppStorage.setOrCreate('rcMonitors', [] as MonitorInfo[]);
    AppStorage.setOrCreate('rcCurrentMonitor', 0);
    AppStorage.setOrCreate('rcWindows', [] as WindowInfo[]);
    AppStorage.setOrCreate('rcStats', this.stats);
    AppStorage.setOrCreate('rcHint', '');
    AppStorage.setOrCreate('rcHintCode', 0);
    AppStorage.setOrCreate('rcVdriverStatus', 0);
    AppStorage.setOrCreate('rcVdriverError', '');
    AppStorage.setOrCreate('rcNotice', '');
    AppStorage.setOrCreate('rcCursor', this.cursorState);
    AppStorage.setOrCreate('rcImeTarget', undefined);
    AppStorage.setOrCreate('rcRelativeMouse', false);
    AppStorage.setOrCreate('rcTouchSupported', false);
    AppStorage.setOrCreate('rcHostMac', false);
    AppStorage.setOrCreate('rcAudio', this.audioState);
    AppStorage.setOrCreate('rcPrivacy', this.privacyState);
    AppStorage.setOrCreate('rcLockState', this.lockState);
    AppStorage.setOrCreate('rcRelayOnly', false);
    AppStorage.setOrCreate('rcMediaRevision', 0);
    AppStorage.setOrCreate('rcFilePending', undefined);
    AppStorage.setOrCreate('rcFileTransfers', [] as FileTransferJob[]);
  }

  private bumpMediaRevision(): void {
    if (this.mediaRevTimerId >= 0) {
      return;
    }
    this.mediaRevTimerId = setTimeout((): void => {
      this.mediaRevTimerId = -1;
      this.mediaRevision += 1;
      AppStorage.setOrCreate('rcMediaRevision', this.mediaRevision);
    }, 50);
  }

  private flushMediaRevision(): void {
    if (this.mediaRevTimerId >= 0) {
      clearTimeout(this.mediaRevTimerId);
      this.mediaRevTimerId = -1;
    }
    this.mediaRevision += 1;
    AppStorage.setOrCreate('rcMediaRevision', this.mediaRevision);
  }

  private publishCursor(): void {
    const snapshot: CursorState = {
      posVisible: this.cursorState.posVisible,
      shapeVisible: this.cursorState.shapeVisible,
      normX: this.cursorState.normX,
      normY: this.cursorState.normY,
      x: this.cursorState.x,
      y: this.cursorState.y,
      shapeId: this.cursorState.shapeId,
      width: this.cursorState.width,
      height: this.cursorState.height,
      dispW: this.cursorState.dispW,
      dispH: this.cursorState.dispH,
      hotspotX: this.cursorState.hotspotX,
      hotspotY: this.cursorState.hotspotY,
      metaKind: this.cursorState.metaKind,
      pixelMap: this.cursorState.pixelMap,
    };
    AppStorage.setOrCreate('rcCursor', snapshot);
  }

  private publishAudio(): void {
    const snapshot: AudioState = {
      enabled: this.audioState.enabled,
      volume: this.audioState.volume,
      hostVolume: this.audioState.hostVolume,
      hostMuted: this.audioState.hostMuted,
      lossless: this.audioState.lossless,
      channels: this.audioState.channels,
    };
    AppStorage.setOrCreate('rcAudio', snapshot);
  }

  private publishPrivacy(): void {
    const snapshot: PrivacyScreenState = {
      active: this.privacyState.active,
      allowed: this.privacyState.allowed,
      physical: this.privacyState.physical,
      autoEnable: this.privacyState.autoEnable,
      lockOnDisconnect: this.privacyState.lockOnDisconnect,
      error: this.privacyState.error,
    };
    AppStorage.setOrCreate('rcPrivacy', snapshot);
  }

  private publishLock(): void {
    const snapshot: LockState = {
      locked: this.lockState.locked,
      canUnlock: this.lockState.canUnlock,
      error: this.lockState.error,
    };
    AppStorage.setOrCreate('rcLockState', snapshot);
  }

  private clearSessionMedia(): void {
    this.appIcons.forEach((pm: image.PixelMap) => {
      safeReleasePixelMap(pm);
    });
    this.appIcons.clear();
    this.dockIcons.forEach((pm: image.PixelMap) => {
      safeReleasePixelMap(pm);
    });
    this.dockIcons.clear();
    this.windowThumbs.forEach((pm: image.PixelMap) => {
      safeReleasePixelMap(pm);
    });
    this.windowThumbs.clear();
    this.cursorShapes.forEach((entry: CursorShapeEntry) => {
      safeReleasePixelMap(entry.pixelMap);
    });
    this.cursorShapes.clear();
    this.cursorSelection = 0;
    this.cursorState = createDefaultCursorState();
    this.publishCursor();
    this.flushMediaRevision();
  }

  private resetSessionState(): void {
    this.activeSessionToken = 0;
    this.streamInfo = createEmptyStreamInfo();
    this.stats = createEmptyStats();
    this.audioState = createDefaultAudioState();
    this.privacyState = createDefaultPrivacyState();
    this.lockState = createDefaultLockState();
    AppStorage.setOrCreate('rcSessionToken', 0);
    AppStorage.setOrCreate('rcSessionState', 'idle');
    AppStorage.setOrCreate('rcSessionMessage', '');
    AppStorage.setOrCreate('rcActivePeerId', '');
    AppStorage.setOrCreate('rcStreamInfo', this.streamInfo);
    AppStorage.setOrCreate('rcMonitors', [] as MonitorInfo[]);
    AppStorage.setOrCreate('rcCurrentMonitor', 0);
    AppStorage.setOrCreate('rcWindows', [] as WindowInfo[]);
    AppStorage.setOrCreate('rcStats', this.stats);
    AppStorage.setOrCreate('rcHint', '');
    AppStorage.setOrCreate('rcHintCode', 0);
    AppStorage.setOrCreate('rcVdriverStatus', 0);
    AppStorage.setOrCreate('rcVdriverError', '');
    AppStorage.setOrCreate('rcImeTarget', undefined);
    AppStorage.setOrCreate('rcRelativeMouse', false);
    AppStorage.setOrCreate('rcTouchSupported', false);
    AppStorage.setOrCreate('rcHostMac', false);
    this.publishAudio();
    this.publishPrivacy();
    this.publishLock();
    this.clearSessionMedia();
  }

  private isStaleSession(sessionToken: number): boolean {
    return sessionToken > 0 && sessionToken !== this.activeSessionToken;
  }

  init(filesDir: string, deviceName: string): string {
    if (this.initialized) {
      if (deviceName.length > 0) {
        this.setDeviceName(deviceName);
      }
      return '';
    }
    this.seedAppStorage();
    libentry.setEventHandler((eventJson: string): void => {
      this.handleNativeEvent(eventJson);
    });
    libentry.setBinaryHandler((kind: string, sessionToken: number, metaJson: string, data: ArrayBuffer): void => {
      this.handleBinaryEvent(kind, sessionToken, metaJson, data);
    });

    const raw: string = libentry.init(filesDir, deviceName);
    this.initialized = true;

    if (raw.length === 0) {
      return '';
    }
    const parsed: Record<string, Object> | null = parseObject(raw);
    if (parsed !== null) {
      const errMsg: string = readString(parsed, 'error');
      const devId: string = readString(parsed, 'deviceId', readString(parsed, 'id', readString(parsed, 'idHex')));
      if (devId.length > 0) {
        this.localDeviceId = devId;
      }
      if (errMsg.length > 0) {
        return errMsg;
      }
      return '';
    }

    const lower: string = raw.toLowerCase();
    if (lower.startsWith('err') || raw.includes('失败')) {
      return raw;
    }
    this.localDeviceId = raw;
    return '';
  }

  getLocalDeviceId(): string {
    return this.localDeviceId;
  }

  getAppIcon(appKey: string): image.PixelMap | undefined {
    if (appKey.length === 0) {
      return undefined;
    }
    return lruGet(this.appIcons, appKey);
  }

  getDockIcon(appKey: string): image.PixelMap | undefined {
    if (appKey.length === 0) {
      return undefined;
    }
    const normalized: image.PixelMap | undefined = lruGet(this.dockIcons, appKey);
    if (normalized !== undefined) {
      return normalized;
    }
    return lruGet(this.appIcons, appKey);
  }

  getWindowThumb(hwnd: string): image.PixelMap | undefined {
    if (hwnd.length === 0) {
      return undefined;
    }
    return lruGet(this.windowThumbs, hwnd);
  }

  private handleNativeEvent(eventJson: string): void {
    const ev: Record<string, Object> | null = parseObject(eventJson);
    if (ev === null) {
      return;
    }
    const type: string = readString(ev, 'type');
    const sessionToken: number = readNumber(ev, 'sessionToken', 0);

    switch (type) {
      case 'devicesUpdated': {
        const rawPayload: string = readString(ev, 'devicesJson');
        const payloadObj: Record<string, Object> | null = parseObject(rawPayload);
        let rawList: Array<Object> = [];
        if (payloadObj !== null) {
          const devId: string = readString(payloadObj, 'device_id', readString(payloadObj, 'deviceId'));
          if (devId.length > 0) {
            this.localDeviceId = devId;
          }
          const rawRelays: Object | undefined = payloadObj['own_relays'];
          if (Array.isArray(rawRelays)) {
            const relayUrls: string[] = [];
            const relayArr: Array<Object> = rawRelays as Array<Object>;
            for (let i = 0; i < relayArr.length; i++) {
              const entry: Object = relayArr[i];
              if (typeof entry === 'string' && entry.length > 0) {
                relayUrls.push(entry);
              } else if (entry !== null && typeof entry === 'object' && !Array.isArray(entry)) {
                const url: string = readString(entry as Record<string, Object>, 'url');
                if (url.length > 0) {
                  relayUrls.push(url);
                }
              }
            }
            AppStorage.setOrCreate('rcOwnRelays', relayUrls);
          }
          const devicesField: Object | undefined = payloadObj['devices'];
          if (Array.isArray(devicesField)) {
            rawList = devicesField as Array<Object>;
          }
        } else {
          rawList = parseArray(rawPayload);
        }
        const list: DeviceInfo[] = [];
        for (let i = 0; i < rawList.length; i++) {
          const item: Object = rawList[i];
          if (item !== null && typeof item === 'object' && !Array.isArray(item)) {
            list.push(mapDeviceInfo(item as Record<string, Object>));
          }
        }
        AppStorage.setOrCreate('rcDevices', list);
        break;
      }
      case 'sessionState': {
        if (this.isStaleSession(sessionToken)) {
          return;
        }
        const state: string = readString(ev, 'state', 'idle');
        const message: string = readString(ev, 'message');
        if (state === 'connecting' && sessionToken > 0) {
          this.activeSessionToken = sessionToken;
          AppStorage.setOrCreate('rcSessionToken', sessionToken);
        }
        AppStorage.setOrCreate('rcSessionState', state);
        AppStorage.setOrCreate('rcSessionMessage', message);
        if (state === 'disconnected' || state === 'error') {
          this.clearSessionMedia();
        }
        break;
      }
      case 'streamInfo': {
        if (this.isStaleSession(sessionToken)) {
          return;
        }
        const encoder: string = readString(ev, 'encoder');
        this.streamInfo = {
          width: readNumber(ev, 'width', 1920),
          height: readNumber(ev, 'height', 1080),
          fps: readNumber(ev, 'fps', 60),
          encoder: encoder,
          codec: encoder,
          maxKbps: readNumber(ev, 'maxKbps', 0),
        };
        AppStorage.setOrCreate('rcStreamInfo', this.streamInfo);
        break;
      }
      case 'monitors': {
        if (this.isStaleSession(sessionToken)) {
          return;
        }
        const rawMons: Array<Object> = parseArray(readString(ev, 'monitorsJson'));
        const monitors: MonitorInfo[] = [];
        for (let i = 0; i < rawMons.length; i++) {
          const item: Object = rawMons[i];
          if (item !== null && typeof item === 'object' && !Array.isArray(item)) {
            monitors.push(mapMonitorInfo(item as Record<string, Object>, i));
          }
        }
        const rawCurrent: number = readNumber(ev, 'currentIndex', 0);
        const clampedCurrent: number = monitors.length > 0
          ? Math.max(0, Math.min(monitors.length - 1, rawCurrent))
          : 0;
        AppStorage.setOrCreate('rcMonitors', monitors);
        AppStorage.setOrCreate('rcCurrentMonitor', clampedCurrent);
        break;
      }
      case 'windows': {
        if (this.isStaleSession(sessionToken)) {
          return;
        }
        const rawWins: Array<Object> = parseArray(readString(ev, 'windowsJson'));
        const wins: WindowInfo[] = [];
        for (let i = 0; i < rawWins.length; i++) {
          const item: Object = rawWins[i];
          if (item !== null && typeof item === 'object' && !Array.isArray(item)) {
            wins.push(mapWindowInfo(item as Record<string, Object>));
          }
        }
        AppStorage.setOrCreate('rcWindows', wins);
        break;
      }
      case 'stats': {
        if (this.isStaleSession(sessionToken)) {
          return;
        }
        this.stats = {
          fps: readNumber(ev, 'fps', 0),
          kbps: readNumber(ev, 'kbps', 0),
          rttMs: readNumber(ev, 'rttMs', 0),
          pathKind: readString(ev, 'pathKind'),
          codec: this.streamInfo.encoder,
        };
        AppStorage.setOrCreate('rcStats', this.stats);
        break;
      }
      case 'hint': {
        if (this.isStaleSession(sessionToken)) {
          return;
        }
        AppStorage.setOrCreate('rcHint', readString(ev, 'message'));
        AppStorage.setOrCreate('rcHintCode', readNumber(ev, 'code', 0));
        break;
      }
      case 'notice': {
        AppStorage.setOrCreate('rcNotice', readString(ev, 'message'));
        break;
      }
      case 'cursorUse': {
        if (this.isStaleSession(sessionToken)) {
          return;
        }
        this.cursorSelection += 1;
        const id: number = readNumber(ev, 'id', 0);
        const shape: CursorShapeEntry | undefined = lruGet(this.cursorShapes, id);
        this.cursorState.shapeId = id;
        this.cursorState.shapeVisible = true;
        if (shape !== undefined) {
          this.cursorState.pixelMap = shape.pixelMap;
          this.cursorState.width = shape.width;
          this.cursorState.height = shape.height;
          this.cursorState.dispW = shape.dispW;
          this.cursorState.dispH = shape.dispH;
          this.cursorState.hotspotX = shape.hotX;
          this.cursorState.hotspotY = shape.hotY;
        }
        this.publishCursor();
        break;
      }
      case 'cursorHidden': {
        if (this.isStaleSession(sessionToken)) {
          return;
        }
        this.cursorSelection += 1;
        this.cursorState.posVisible = false;
        this.cursorState.shapeVisible = false;
        this.publishCursor();
        break;
      }
      case 'cursorMeta': {
        if (this.isStaleSession(sessionToken)) {
          return;
        }
        this.cursorState.metaKind = readNumber(ev, 'kind', 0);
        this.publishCursor();
        break;
      }
      case 'cursorPos': {
        if (this.isStaleSession(sessionToken)) {
          return;
        }
        const visible: boolean = readBool(ev, 'visible', false);
        const x: number = readNumber(ev, 'x', 0);
        const y: number = readNumber(ev, 'y', 0);
        this.cursorState.posVisible = visible;
        this.cursorState.x = x;
        this.cursorState.y = y;
        this.cursorState.normX = clamp01(x / HOST_COORD_MAX);
        this.cursorState.normY = clamp01(y / HOST_COORD_MAX);
        this.publishCursor();
        break;
      }
      case 'imeTarget': {
        if (this.isStaleSession(sessionToken)) {
          return;
        }
        const target: ImeTargetState = {
          seq: readNumber(ev, 'seq', 0),
          field: readString(ev, 'field'),
        };
        AppStorage.setOrCreate('rcImeTarget', target);
        break;
      }
      case 'relativeMouse': {
        if (this.isStaleSession(sessionToken)) {
          return;
        }
        const active: boolean = readBool(ev, 'active', false);
        AppStorage.setOrCreate('rcRelativeMouse', active);
        if (active && this.cursorState.posVisible) {
          this.cursorState.posVisible = false;
          this.publishCursor();
        }
        break;
      }
      case 'touchCapability': {
        if (this.isStaleSession(sessionToken)) {
          return;
        }
        AppStorage.setOrCreate('rcTouchSupported', readBool(ev, 'supported', false));
        break;
      }
      case 'hostMac': {
        if (this.isStaleSession(sessionToken)) {
          return;
        }
        AppStorage.setOrCreate('rcHostMac', readBool(ev, 'mac', false));
        break;
      }
      case 'vdisplayError': {
        if (this.isStaleSession(sessionToken)) {
          return;
        }
        const errMsg: string = readString(ev, 'message');
        if (errMsg.length > 0) {
          AppStorage.setOrCreate('rcNotice', errMsg);
        }
        break;
      }
      case 'vdriverStatus': {
        if (this.isStaleSession(sessionToken)) {
          return;
        }
        const status: number = readNumber(ev, 'status', 0);
        const err: string = readString(ev, 'error');
        AppStorage.setOrCreate('rcVdriverStatus', status);
        AppStorage.setOrCreate('rcVdriverError', err);
        if (err.length > 0) {
          AppStorage.setOrCreate('rcNotice', err);
        }
        break;
      }
      case 'gamepadDriverStatus': {
        if (this.isStaleSession(sessionToken)) {
          return;
        }
        const err: string = readString(ev, 'error');
        if (err.length > 0) {
          AppStorage.setOrCreate('rcNotice', err);
        }
        break;
      }
      case 'privacyScreenState': {
        if (this.isStaleSession(sessionToken)) {
          return;
        }
        this.privacyState.active = readBool(ev, 'on', false);
        this.privacyState.allowed = readBool(ev, 'allowed', true);
        this.privacyState.physical = readBool(ev, 'physical', false);
        this.privacyState.error = readString(ev, 'error');
        this.publishPrivacy();
        break;
      }
      case 'lockState': {
        if (this.isStaleSession(sessionToken)) {
          return;
        }
        this.lockState.locked = readBool(ev, 'locked', false);
        this.lockState.canUnlock = readBool(ev, 'canUnlock', false);
        if (!this.lockState.locked) {
          this.lockState.error = '';
        }
        this.publishLock();
        break;
      }
      case 'unlockResult': {
        if (this.isStaleSession(sessionToken)) {
          return;
        }
        const ok: boolean = readBool(ev, 'ok', false);
        const reason: number = readNumber(ev, 'reason', 0);
        if (ok) {
          this.lockState.locked = false;
          this.lockState.error = '';
        } else {
          this.lockState.error = reason !== 0 ? `Unlock failed (${reason})` : 'Unlock failed';
        }
        this.publishLock();
        break;
      }
      case 'routeChanged': {
        if (this.isStaleSession(sessionToken)) {
          return;
        }
        AppStorage.setOrCreate('rcRelayOnly', readBool(ev, 'relayOnly', false));
        break;
      }
      case 'audioState': {
        if (this.isStaleSession(sessionToken)) {
          return;
        }
        const obj: Record<string, Object> | null = parseObject(readString(ev, 'audioJson'));
        if (obj !== null) {
          this.audioState.enabled = readBool(obj, 'enabled', this.audioState.enabled);
          this.audioState.volume = readNumber(obj, 'volume', this.audioState.volume);
          this.audioState.hostVolume = readNumber(
            obj,
            'hostVolume',
            readNumber(obj, 'host_volume', this.audioState.hostVolume)
          );
          const hasHostMuted: boolean = obj['hostMuted'] !== undefined || obj['host_muted'] !== undefined;
          this.audioState.hostMuted = hasHostMuted
            ? readBool(obj, 'hostMuted', readBool(obj, 'host_muted', this.audioState.hostMuted))
            : (this.audioState.hostVolume === 0);
          this.audioState.lossless = readBool(obj, 'lossless', this.audioState.lossless);
          this.audioState.channels = readNumber(obj, 'channels', this.audioState.channels);
          this.publishAudio();
        }
        break;
      }
      case 'filePending': {
        const obj: Record<string, Object> | null = parseObject(readString(ev, 'json'));
        const pending: FilePendingInfo | undefined = obj !== null ? mapFilePending(obj) : undefined;
        AppStorage.setOrCreate('rcFilePending', pending);
        break;
      }
      case 'fileTransfersUpdated': {
        const rawJson: string = readString(ev, 'json');
        const payloadObj: Record<string, Object> | null = parseObject(rawJson);
        let arr: Array<Object> = [];
        let fallbackPeer: string = '';
        if (payloadObj !== null) {
          fallbackPeer = readString(payloadObj, 'peer', readString(payloadObj, 'peerId'));
          const jobsField: Object | undefined = payloadObj['jobs'];
          if (Array.isArray(jobsField)) {
            arr = jobsField as Array<Object>;
          }
        } else {
          arr = parseArray(rawJson);
        }
        const jobs: FileTransferJob[] = [];
        for (let i = 0; i < arr.length; i++) {
          const item: Object = arr[i];
          if (item !== null && typeof item === 'object' && !Array.isArray(item)) {
            const job: FileTransferJob = mapFileTransferJob(item as Record<string, Object>);
            if (job.peerId.length === 0 && fallbackPeer.length > 0) {
              job.peerId = fallbackPeer;
            }
            if (job.status.length === 0) {
              job.status = readString(item as Record<string, Object>, 'state');
            }
            jobs.push(job);
          }
        }
        AppStorage.setOrCreate('rcFileTransfers', jobs);
        break;
      }
      default:
        break;
    }
  }

  private handleBinaryEvent(kind: string, sessionToken: number, metaJson: string, data: ArrayBuffer): void {
    const meta: Record<string, Object> | null = parseObject(metaJson);
    if (kind === 'appIcon') {
      if (this.isStaleSession(sessionToken) || meta === null || data.byteLength === 0) {
        return;
      }
      const appKey: string = readString(meta, 'appKey');
      if (appKey.length === 0) {
        return;
      }
      this.decodePngToCache(data, (pm: image.PixelMap): void => {
        if (this.isStaleSession(sessionToken) || (sessionToken > 0 && this.activeSessionToken === 0)) {
          safeReleasePixelMap(pm);
          return;
        }
        lruPut(this.appIcons, appKey, pm, APP_ICON_CAP, safeReleasePixelMap);
        this.bumpMediaRevision();
        this.normalizeDockIconAsync(pm).then((normPm: image.PixelMap | undefined): void => {
          if (normPm === undefined) {
            return;
          }
          if (this.isStaleSession(sessionToken) || (sessionToken > 0 && this.activeSessionToken === 0)) {
            safeReleasePixelMap(normPm);
            return;
          }
          lruPut(this.dockIcons, appKey, normPm, APP_ICON_CAP, safeReleasePixelMap);
          this.bumpMediaRevision();
        }).catch(() => {
          // Fallback to raw appIcons entry if normalization fails.
        });
      });
    } else if (kind === 'windowThumb') {
      if (this.isStaleSession(sessionToken) || meta === null || data.byteLength === 0) {
        return;
      }
      const hwnd: string = readString(meta, 'hwnd');
      if (hwnd.length === 0) {
        return;
      }
      this.decodePngToCache(data, (pm: image.PixelMap): void => {
        if (this.isStaleSession(sessionToken)) {
          safeReleasePixelMap(pm);
          return;
        }
        lruPut(this.windowThumbs, hwnd, pm, WINDOW_THUMB_CAP, safeReleasePixelMap);
        this.bumpMediaRevision();
      });
    } else if (kind === 'cursorShape') {
      if (this.isStaleSession(sessionToken) || meta === null || data.byteLength === 0) {
        return;
      }
      const id: number = readNumber(meta, 'id', 0);
      const width: number = readNumber(meta, 'width', 0);
      const height: number = readNumber(meta, 'height', 0);
      const dispW: number = readNumber(meta, 'dispW', width);
      const dispH: number = readNumber(meta, 'dispH', height);
      const hotX: number = readNumber(meta, 'hotX', 0);
      const hotY: number = readNumber(meta, 'hotY', 0);
      if (width <= 0 || height <= 0) {
        return;
      }
      const selection: number = ++this.cursorSelection;
      this.decodeCursorRgba(data, width, height, (pm: image.PixelMap): void => {
        if (this.isStaleSession(sessionToken)) {
          safeReleasePixelMap(pm);
          return;
        }
        const entry: CursorShapeEntry = {
          pixelMap: pm,
          width: width,
          height: height,
          dispW: dispW,
          dispH: dispH,
          hotX: hotX,
          hotY: hotY,
        };
        lruPut(this.cursorShapes, id, entry, CURSOR_SHAPE_CAP, (old: CursorShapeEntry): void => {
          safeReleasePixelMap(old.pixelMap);
        });
        if (selection === this.cursorSelection) {
          this.cursorState.shapeId = id;
          this.cursorState.pixelMap = pm;
          this.cursorState.width = width;
          this.cursorState.height = height;
          this.cursorState.dispW = dispW;
          this.cursorState.dispH = dispH;
          this.cursorState.hotspotX = hotX;
          this.cursorState.hotspotY = hotY;
          this.cursorState.shapeVisible = true;
          this.publishCursor();
        }
      });
    } else if (kind === 'clipboard') {
      if (this.isStaleSession(sessionToken) || meta === null || data.byteLength === 0) {
        return;
      }
      const format: number = readNumber(meta, 'format', 0);
      if (format === 1) {
        try {
          const text: string = textDecoder.decodeToString(new Uint8Array(data));
          if (text.length > 0) {
            clipboardService.writeText(text).catch(() => {
              // Ignore pasteboard write errors.
            });
          }
        } catch {
          hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Failed to decode clipboard UTF-8 text.');
        }
      } else if (format === 2) {
        clipboardService.writeImage(data).catch(() => {
          // Ignore pasteboard image errors.
        });
      }
    }
  }

  private decodePngToCache(data: ArrayBuffer, onDecoded: (pm: image.PixelMap) => void): void {
    try {
      const source: image.ImageSource = image.createImageSource(data);
      const decodeOpts: image.DecodingOptions = {
        desiredPixelFormat: image.PixelMapFormat.RGBA_8888,
      };
      source.createPixelMap(decodeOpts).then((pm: image.PixelMap): void => {
        source.release().catch(() => {
          // Ignore source release error.
        });
        onDecoded(pm);
      }).catch(() => {
        source.release().catch(() => {
          // Ignore source release error.
        });
      });
    } catch {
      hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Failed to decode PNG image.');
    }
  }

  private async normalizeDockIconAsync(src: image.PixelMap): Promise<image.PixelMap | undefined> {
    try {
      const info: image.ImageInfo = await src.getImageInfo();
      const w: number = info.size.width;
      const h: number = info.size.height;
      if (w <= 0 || h <= 0) {
        return undefined;
      }

      const buf: ArrayBuffer = new ArrayBuffer(w * h * 4);
      await src.readPixelsToBuffer(buf);
      const bytes: Uint8Array = new Uint8Array(buf);

      let minX: number = w;
      let minY: number = h;
      let maxX: number = -1;
      let maxY: number = -1;
      let opaqueCount: number = 0;

      for (let y = 0; y < h; y++) {
        const rowOffset: number = y * w * 4;
        for (let x = 0; x < w; x++) {
          if (bytes[rowOffset + x * 4 + 3] >= 16) {
            opaqueCount += 1;
            if (x < minX) {
              minX = x;
            }
            if (x > maxX) {
              maxX = x;
            }
            if (y < minY) {
              minY = y;
            }
            if (y > maxY) {
              maxY = y;
            }
          }
        }
      }

      if (opaqueCount === 0 || maxX < minX || maxY < minY) {
        return undefined;
      }

      const outSize: number = 128;
      const cw: number = maxX - minX + 1;
      const ch: number = maxY - minY + 1;
      const fillRatio: number = opaqueCount / Math.max(1, cw * ch);
      const targetFrac: number = Math.max(0.82, Math.min(0.94, 0.96 - 0.14 * fillRatio));
      const scale: number = (outSize * targetFrac) / Math.max(cw, ch);
      const dstW: number = cw * scale;
      const dstH: number = ch * scale;
      const left: number = (outSize - dstW) * 0.5;
      const top: number = (outSize - dstH) * 0.5 - 1.0;

      const offscreen: OffscreenCanvas = new OffscreenCanvas(outSize, outSize, LengthMetricsUnit.PX);
      const ctx: OffscreenCanvasRenderingContext2D = offscreen.getContext('2d');
      ctx.clearRect(0, 0, outSize, outSize);
      ctx.shadowColor = 'rgba(10, 14, 24, 0.2431)';
      ctx.shadowBlur = 4.5;
      ctx.shadowOffsetX = 0;
      ctx.shadowOffsetY = 3.0;
      ctx.drawImage(src, minX, minY, cw, ch, left, top, dstW, dstH);
      return ctx.getPixelMap(0, 0, outSize, outSize);
    } catch {
      return undefined;
    }
  }

  private decodeCursorRgba(
    data: ArrayBuffer,
    width: number,
    height: number,
    onDecoded: (pm: image.PixelMap) => void
  ): void {
    try {
      const opts: image.InitializationOptions = {
        size: { width: width, height: height },
        srcPixelFormat: image.PixelMapFormat.RGBA_8888,
        pixelFormat: image.PixelMapFormat.RGBA_8888,
        alphaType: image.AlphaType.UNPREMUL,
      };
      image.createPixelMap(data, opts).then((pm: image.PixelMap): void => {
        onDecoded(pm);
      }).catch(() => {
        hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Failed to create cursor PixelMap.');
      });
    } catch {
      hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Failed to initialize cursor PixelMap.');
    }
  }

  // ---- Surface binding ----

  attachSurface(surfaceId: string): boolean {
    return libentry.attachSurface(surfaceId);
  }

  detachSurface(surfaceId: string): void {
    libentry.detachSurface(surfaceId);
  }

  setSurfaceSize(surfaceId: string, width: number, height: number): void {
    libentry.setSurfaceSize(surfaceId, width, height);
  }

  getMediaStats(): libentry.MediaStats {
    return libentry.getMediaStats();
  }

  // ---- Network diagnostics ----

  async diagnoseNetwork(): Promise<DoctorReport> {
    const info: Record<string, Object> = {};
    const raw: string = await libentry.diagnoseNetwork(JSON.stringify(info), 'harmonyos');
    return mapDoctorReport(raw);
  }

  // ---- Identity, discovery, relay, EasyTier ----

  setDeviceName(name: string): void {
    libentry.setDeviceName(name);
  }

  setLanguage(lang: string): void {
    libentry.setLanguage(lang);
  }

  setSelfForm(form: number): void {
    libentry.setSelfForm(form);
  }

  renameDevice(idHex: string, alias: string): void {
    libentry.renameDevice(idHex, alias);
  }

  triggerScan(): void {
    libentry.triggerScan();
  }

  pasteCode(text: string): string {
    return libentry.pasteCode(text);
  }

  decodeRoom(code: string): string {
    return libentry.decodeRoom(code);
  }

  setEasyTier(code: string): boolean {
    return libentry.setEasyTier(code);
  }

  setPrimaryRelay(url: string): void {
    libentry.setPrimaryRelay(url);
  }

  removeOwnRelay(url: string): void {
    libentry.removeOwnRelay(url);
  }

  // ---- Pairing / trust ----

  rememberDevice(idHex: string): void {
    libentry.rememberDevice(idHex);
  }

  forgetDevice(idHex: string): void {
    libentry.forgetDevice(idHex);
  }

  agreeRemember(idHex: string): void {
    libentry.agreeRemember(idHex);
  }

  refuseRemember(idHex: string): void {
    libentry.refuseRemember(idHex);
  }

  cancelRemember(idHex: string): void {
    libentry.cancelRemember(idHex);
  }

  retryDevice(idHex: string): void {
    libentry.retryDevice(idHex);
  }

  // ---- Session & display ----

  connectDevice(idHex: string, relayOnly: boolean = false, displayOverride?: string): string {
    let screenW: number = 1920;
    let screenH: number = 1080;
    let screenHz: number = 60;
    try {
      const disp: display.Display = display.getDefaultDisplaySync();
      if (disp.width > 0 && disp.height > 0) {
        screenW = disp.width;
        screenH = disp.height;
      }
      if (disp.refreshRate > 0) {
        screenHz = Math.round(disp.refreshRate);
      }
    } catch {
      // Use fallback defaults if display query fails.
    }

    this.streamInfo = createEmptyStreamInfo();
    this.stats = createEmptyStats();
    this.privacyState = createDefaultPrivacyState();
    this.lockState = createDefaultLockState();
    const token: number = this.nextSessionToken;
    this.nextSessionToken += 1;
    this.activeSessionToken = token;
    AppStorage.setOrCreate('rcActivePeerId', idHex);
    AppStorage.setOrCreate('rcSessionToken', token);
    AppStorage.setOrCreate('rcSessionState', 'connecting');
    AppStorage.setOrCreate('rcSessionMessage', '');
    AppStorage.setOrCreate('rcRelayOnly', relayOnly);
    AppStorage.setOrCreate('rcStreamInfo', this.streamInfo);
    AppStorage.setOrCreate('rcStats', this.stats);
    AppStorage.setOrCreate('rcMonitors', [] as MonitorInfo[]);
    AppStorage.setOrCreate('rcCurrentMonitor', 0);
    AppStorage.setOrCreate('rcWindows', [] as WindowInfo[]);
    AppStorage.setOrCreate('rcHostMac', false);
    AppStorage.setOrCreate('rcHint', '');
    AppStorage.setOrCreate('rcHintCode', 0);
    AppStorage.setOrCreate('rcVdriverStatus', 0);
    AppStorage.setOrCreate('rcVdriverError', '');
    this.publishPrivacy();
    this.publishLock();
    this.clearSessionMedia();

    try {
      libentry.setHevcSupported(true);
    } catch {
      // Ignore if native HEVC toggle is unavailable.
    }

    const fitW: number = screenW;
    const fitH: number = screenH;
    const overrideStr: string = displayOverride ?? '';
    const err: string = libentry.connect(
      idHex,
      fitW,
      fitH,
      60,
      relayOnly,
      screenW,
      screenH,
      screenHz,
      2,
      token,
      overrideStr
    );
    if (err.length > 0) {
      AppStorage.setOrCreate('rcSessionState', 'error');
      AppStorage.setOrCreate('rcSessionMessage', err);
    } else {
      this.setQuality(0, 0, 720, 15, 1500, false, false);
    }
    return err;
  }

  setHevcSupported(supported: boolean): void {
    libentry.setHevcSupported(supported);
  }

  fallbackToH264(sessionToken: number): boolean {
    return libentry.fallbackToH264(sessionToken);
  }

  confirmInitialDisplay(sessionToken: number): boolean {
    return libentry.confirmInitialDisplay(sessionToken);
  }

  setRelayOnly(relayOnly: boolean): void {
    AppStorage.setOrCreate('rcRelayOnly', relayOnly);
    libentry.setRelayOnly(relayOnly);
  }

  disconnect(): void {
    libentry.disconnect();
    this.resetSessionState();
  }

  selectMonitor(index: number): void {
    AppStorage.setOrCreate('rcCurrentMonitor', index);
    libentry.selectMonitor(index);
  }

  setMonitorDpi(monitorId: string, dpiPercent: number): void {
    libentry.setMonitorDpi(monitorId, dpiPercent);
  }

  setRememberMonitorDpi(idHex: string, sessionToken: number, enabled: boolean): void {
    libentry.setRememberMonitorDpi(idHex, sessionToken, enabled);
  }

  setWatchWindows(mode: number): void {
    libentry.setWatchWindows(mode);
  }

  focusWindow(hwnd: string): void {
    libentry.focusWindow(hwnd);
  }

  focusWindowForPreview(sessionToken: number, hwnd: string): void {
    libentry.focusWindowForPreview(sessionToken, hwnd);
  }

  finishLivePreviewFocus(sessionToken: number): void {
    libentry.finishLivePreviewFocus(sessionToken);
  }

  moveWindowToMonitor(hwnd: string, monitor: number): void {
    const targetIdx: number = Math.max(0, Math.min(255, Math.round(monitor)));
    libentry.moveWindowToMonitor(hwnd, targetIdx);
    const current: WindowInfo[] | undefined = AppStorage.get<WindowInfo[]>('rcWindows');
    if (current !== undefined && current.length > 0) {
      let changed: boolean = false;
      const next: WindowInfo[] = [];
      for (let i = 0; i < current.length; i++) {
        const w: WindowInfo = current[i];
        if (w.hwnd === hwnd) {
          changed = true;
          next.push({
            hwnd: w.hwnd,
            id: w.id,
            appKey: w.appKey,
            appName: w.appName,
            title: w.title,
            monitor: targetIdx,
            minimized: false,
          });
        } else {
          next.push(w);
        }
      }
      if (changed) {
        AppStorage.setOrCreate('rcWindows', next);
      }
    }
  }

  createVirtualDisplay(
    idHex: string,
    followController: boolean,
    width: number,
    height: number,
    hz: number,
    markHasAuto: boolean,
    isAutoKind: boolean
  ): void {
    libentry.createVirtualDisplay(idHex, followController, width, height, hz, markHasAuto, isAutoKind);
  }

  closeVirtualDisplay(id: string): void {
    libentry.closeVirtualDisplay(id);
  }

  installVirtualDisplayDriver(): void {
    libentry.installVirtualDisplayDriver();
  }

  installGamepadDriver(): void {
    libentry.installGamepadDriver();
  }

  setPrivacyScreen(on: boolean): void {
    this.privacyState.active = on;
    this.publishPrivacy();
    libentry.setPrivacyScreen(on);
  }

  setAutoPrivacy(idHex: string, sessionToken: number, on: boolean): void {
    this.privacyState.autoEnable = on;
    this.publishPrivacy();
    libentry.setAutoPrivacy(idHex, sessionToken, on);
  }

  setPrivacyOverlay(idHex: string, sessionToken: number, overlay: boolean): void {
    libentry.setPrivacyOverlay(idHex, sessionToken, overlay);
  }

  setLockOnDisconnect(idHex: string, sessionToken: number, on: boolean): void {
    this.privacyState.lockOnDisconnect = on;
    this.publishPrivacy();
    libentry.setLockOnDisconnect(idHex, sessionToken, on);
  }

  sendLockOnDisconnect(idHex: string, sessionToken: number, on: boolean): void {
    this.privacyState.lockOnDisconnect = on;
    this.publishPrivacy();
    libentry.sendLockOnDisconnect(idHex, sessionToken, on);
  }

  requestKeyframe(): void {
    libentry.requestKeyframe();
  }

  setQuality(
    fitW: number,
    fitH: number,
    shortSide: number,
    fps: number,
    kbps: number,
    yuv444: boolean,
    autoFps: boolean
  ): void {
    libentry.setQuality(fitW, fitH, shortSide, fps, kbps, yuv444, autoFps);
  }

  // ---- Audio ----

  setAudioEnabled(enabled: boolean): void {
    this.audioState.enabled = enabled;
    this.publishAudio();
    libentry.setAudioEnabled(enabled);
  }

  setAudioDeviceRate(rateHz: number): void {
    libentry.setAudioDeviceRate(rateHz);
  }

  toggleAudioEnabled(): void {
    this.audioState.enabled = !this.audioState.enabled;
    this.publishAudio();
    libentry.toggleAudioEnabled();
  }

  setAudioVolume(volume: number, commit: boolean): void {
    this.audioState.volume = volume;
    this.publishAudio();
    libentry.setAudioVolume(volume, commit);
  }

  setHostAudioVolume(volume: number, commit: boolean): void {
    this.audioState.hostVolume = volume;
    this.publishAudio();
    libentry.setHostAudioVolume(volume, commit);
  }

  toggleHostAudioMute(): void {
    this.audioState.hostMuted = !this.audioState.hostMuted;
    this.publishAudio();
    libentry.toggleHostAudioMute();
  }

  setAudioOptions(lossless: boolean, channels: number): void {
    this.audioState.lossless = lossless;
    this.audioState.channels = channels;
    this.publishAudio();
    libentry.setAudioOptions(lossless, channels);
  }

  // ---- Input, IME, unlock, clipboard ----

  sendMouseMove(x: number, y: number): void {
    if (this.cursorState.posVisible) {
      this.cursorState.posVisible = false;
      this.publishCursor();
    }
    libentry.sendMouseMove(x, y);
  }

  sendMouseDelta(dx: number, dy: number): void {
    if (dx !== 0 || dy !== 0) {
      if (this.cursorState.posVisible) {
        this.cursorState.posVisible = false;
        this.publishCursor();
      }
      libentry.sendMouseDelta(dx, dy);
    }
  }

  sendMouseButton(button: number, down: boolean): void {
    libentry.sendMouseButton(button, down);
  }

  sendTouchFrame(words: number[]): void {
    libentry.sendTouchFrame(words);
  }

  sendPen(
    phase: number,
    x: number,
    y: number,
    pressure: number,
    tiltX: number,
    tiltY: number,
    flags: number
  ): void {
    libentry.sendPen(phase, x, y, pressure, tiltX, tiltY, flags);
  }

  sendGamepadState(
    slot: number,
    activeMask: number,
    buttons: number,
    lt: number,
    rt: number,
    lx: number,
    ly: number,
    rx: number,
    ry: number
  ): void {
    libentry.sendGamepadState(slot, activeMask, buttons, lt, rt, lx, ly, rx, ry);
  }

  sendWheel(delta: number, horizontal: boolean): void {
    libentry.sendWheel(delta, horizontal);
  }

  sendKey(scan: number, down: boolean): void {
    libentry.sendKey(scan, down);
  }

  sendText(text: string): void {
    libentry.sendText(text);
  }

  imeTapUp(token: number, seq: number): void {
    libentry.imeTapUp(token, seq);
  }

  imeProbe(sessionId: number, seq: number, x: number, y: number): void {
    libentry.imeProbe(sessionId, seq, x, y);
  }

  sendUnlock(secret: string, isPin: boolean, autoUnlock: boolean): void {
    libentry.sendUnlock(secret, isPin, autoUnlock);
  }

  releaseAll(): void {
    libentry.releaseAll();
  }

  sendClipboardText(text: string): void {
    libentry.sendClipboardText(text);
  }

  sendClipboardImage(png: ArrayBuffer): void {
    libentry.sendClipboardImage(png);
  }

  // ---- File transfer ----

  private generateTransferId(): string {
    const hexChars: string = '0123456789abcdef';
    let out: string = '';
    for (let i = 0; i < 32; i++) {
      out += hexChars.charAt(Math.floor(Math.random() * 16));
    }
    return out;
  }

  sendFiles(peerId: string, paths: string[]): boolean {
    const payload: string = JSON.stringify({
      peer: peerId,
      id: this.generateTransferId(),
      sources: paths,
    });
    return libentry.sendFiles(payload);
  }

  sendFileText(peerId: string, text: string): boolean {
    const payload: string = JSON.stringify({
      peer: peerId,
      id: this.generateTransferId(),
      text: text,
    });
    return libentry.sendFileText(payload);
  }

  pullFiles(json: string): boolean {
    return libentry.pullFiles(json);
  }

  acceptFiles(json: string): boolean {
    return libentry.acceptFiles(json);
  }

  declineFiles(json: string): boolean {
    return libentry.declineFiles(json);
  }
}

export const remote: RemoteController = new RemoteController();
