import {
  AudioState,
  DeviceItem,
  keepCardOrder,
  LiveStats,
  MonitorInfo,
  NetworkCheckLevel,
  RcUiState,
  RunningWindowItem,
  SessionPhase,
  StreamMeta,
  VdisplayPref,
} from '../model/Models';
import type {
  CursorGlyph,
  NetworkCheckItem,
  NetworkCheckReport,
  OwnRelay,
} from '../model/Models';

type JsonRecord = Record<string, Object | null | undefined>;

function asRecord(val: Object | null | undefined): JsonRecord | null {
  if (val === null || val === undefined || typeof val !== 'object' || Array.isArray(val)) {
    return null;
  }
  return val as JsonRecord;
}

function asArray(val: Object | null | undefined): Array<Object | null | undefined> {
  if (Array.isArray(val)) {
    return val as Array<Object | null | undefined>;
  }
  return [];
}

function readString(obj: JsonRecord, key: string, fallback: string = ''): string {
  const v: Object | null | undefined = obj[key];
  return typeof v === 'string' ? v : fallback;
}

function readNumber(obj: JsonRecord, key: string, fallback: number = 0): number {
  const v: Object | null | undefined = obj[key];
  if (typeof v === 'number' && Number.isFinite(v)) {
    return v;
  }
  if (typeof v === 'string' && v.trim().length > 0) {
    const parsed: number = Number(v);
    if (Number.isFinite(parsed)) {
      return parsed;
    }
  }
  return fallback;
}

function readBool(obj: JsonRecord, key: string, fallback: boolean = false): boolean {
  const v: Object | null | undefined = obj[key];
  return typeof v === 'boolean' ? v : fallback;
}

function parseJsonObject(raw: string): JsonRecord | null {
  if (raw.length === 0) {
    return null;
  }
  try {
    const parsed: Object | null = JSON.parse(raw) as Object | null;
    return asRecord(parsed);
  } catch {
    return null;
  }
}

function parseJsonArray(raw: string): Array<Object | null | undefined> {
  if (raw.length === 0) {
    return [];
  }
  try {
    const parsed: Object | null = JSON.parse(raw) as Object | null;
    return asArray(parsed);
  } catch {
    return [];
  }
}

export interface ParsedDevicesPayload {
  readonly localDeviceId: string;
  readonly ownRelayCount: number;
  readonly ownRelays: OwnRelay[];
  readonly devices: DeviceItem[];
}

export interface ParsedTransferJob {
  readonly id: string;
  readonly state: string;
  readonly paths: string[];
  readonly texts: string[];
  readonly error: string;
}

export interface ParsedFilePendingPayload {
  readonly peer: string;
  readonly batch: string;
  readonly count: number;
  readonly textCount: number;
  readonly bytes: number;
  readonly confirm: boolean;
  readonly textPreview: string;
}

export interface ParsedFileTransfersPayload {
  readonly peer: string;
  readonly jobs: ParsedTransferJob[];
}

export interface ParsedCursorShapeMeta {
  readonly id: number;
  readonly glyph: CursorGlyph;
}

export interface ParsedAppIconMeta {
  readonly appKey: string;
}

export interface ParsedWindowThumbMeta {
  readonly hwnd: number;
  readonly hwndKey: string;
}

export interface ParsedClipboardMeta {
  readonly format: number;
}

export type ParsedNativeEvent =
  | { readonly kind: 'devicesUpdated'; readonly payload: ParsedDevicesPayload }
  | { readonly kind: 'sessionState'; readonly sessionToken: number; readonly state: string; readonly phase: SessionPhase; readonly message: string }
  | { readonly kind: 'streamInfo'; readonly sessionToken: number; readonly meta: StreamMeta }
  | { readonly kind: 'decodedFrame'; readonly sessionToken: number; readonly width: number; readonly height: number }
  | { readonly kind: 'monitors'; readonly sessionToken: number; readonly monitors: MonitorInfo[]; readonly currentIndex: number }
  | { readonly kind: 'windows'; readonly sessionToken: number; readonly windows: RunningWindowItem[] }
  | { readonly kind: 'stats'; readonly sessionToken: number; readonly stats: LiveStats }
  | { readonly kind: 'hint'; readonly sessionToken: number; readonly code: number; readonly message: string }
  | { readonly kind: 'notice'; readonly sessionToken: number; readonly message: string }
  | { readonly kind: 'cursorUse'; readonly sessionToken: number; readonly id: number }
  | { readonly kind: 'cursorHidden'; readonly sessionToken: number }
  | { readonly kind: 'cursorMeta'; readonly sessionToken: number; readonly cursorKind: number }
  | { readonly kind: 'cursorPos'; readonly sessionToken: number; readonly visible: boolean; readonly x: number; readonly y: number }
  | { readonly kind: 'imeTarget'; readonly sessionToken: number; readonly seq: number; readonly field: number }
  | { readonly kind: 'relativeMouse'; readonly sessionToken: number; readonly active: boolean }
  | { readonly kind: 'touchCapability'; readonly sessionToken: number; readonly supported: boolean }
  | { readonly kind: 'hostMac'; readonly sessionToken: number; readonly mac: boolean }
  | { readonly kind: 'vdisplayError'; readonly sessionToken: number; readonly message: string }
  | { readonly kind: 'vdriverStatus'; readonly sessionToken: number; readonly status: number; readonly error: string }
  | { readonly kind: 'vdisplayPref'; readonly sessionToken: number; readonly pref: VdisplayPref }
  | { readonly kind: 'gamepadDriverStatus'; readonly sessionToken: number; readonly status: number; readonly error: string }
  | { readonly kind: 'gamepadRumble'; readonly sessionToken: number; readonly slot: number; readonly largeMotor: number; readonly smallMotor: number }
  | { readonly kind: 'privacyScreenState'; readonly sessionToken: number; readonly on: boolean; readonly allowed: boolean; readonly physical: boolean; readonly error: string }
  | { readonly kind: 'lockState'; readonly sessionToken: number; readonly locked: boolean; readonly canUnlock: boolean }
  | { readonly kind: 'unlockResult'; readonly sessionToken: number; readonly ok: boolean; readonly reasonCode: number }
  | { readonly kind: 'routeChanged'; readonly sessionToken: number; readonly relayOnly: boolean }
  | { readonly kind: 'audioState'; readonly sessionToken: number; readonly audio: AudioState }
  | { readonly kind: 'filePending'; readonly payload: ParsedFilePendingPayload }
  | { readonly kind: 'fileTransfersUpdated'; readonly payload: ParsedFileTransfersPayload };

export function parseSessionPhase(state: string): SessionPhase {
  switch (state) {
    case 'connecting':
      return SessionPhase.Connecting;
    case 'waiting_consent':
      return SessionPhase.WaitingConsent;
    case 'connected':
      return SessionPhase.Connected;
    case 'paused':
      return SessionPhase.Paused;
    case 'disconnected':
      return SessionPhase.Disconnected;
    case 'error':
      return SessionPhase.Error;
    default:
      return SessionPhase.Idle;
  }
}

export function parseDevicesPayload(rawJson: string): ParsedDevicesPayload | null {
  const root: JsonRecord | null = parseJsonObject(rawJson);
  if (root === null) {
    return null;
  }
  const localDeviceId: string = readString(root, 'device_id', '');
  const ownRelayCount: number = readNumber(root, 'own_relay_count', 0);

  const ownRelays: OwnRelay[] = [];
  const rawRelays: Array<Object | null | undefined> = asArray(root['own_relays']);
  for (let i = 0; i < rawRelays.length; i++) {
    const entry: Object | null | undefined = rawRelays[i];
    if (typeof entry === 'string') {
      ownRelays.push({ url: entry, host: entry, primary: i === 0 });
    } else {
      const rec: JsonRecord | null = asRecord(entry);
      if (rec !== null) {
        const url: string = readString(rec, 'url', '');
        const host: string = readString(rec, 'host', url);
        if (url.length > 0 || host.length > 0) {
          ownRelays.push({
            url,
            host,
            primary: readBool(rec, 'primary', false),
          });
        }
      }
    }
  }

  const devices: DeviceItem[] = [];
  const rawDevices: Array<Object | null | undefined> = asArray(root['devices']);
  for (let i = 0; i < rawDevices.length; i++) {
    const d: JsonRecord | null = asRecord(rawDevices[i]);
    if (d === null) {
      continue;
    }
    const id: string = readString(d, 'id', '');
    if (id.length === 0) {
      continue;
    }
    devices.push(new DeviceItem({
      id,
      shortId: readString(d, 'short_id', id.slice(0, 8)),
      name: readString(d, 'name', id.slice(0, 8)),
      form: readString(d, 'form', ''),
      status: readString(d, 'status', 'offline'),
      rttMs: readNumber(d, 'rtt_ms', 0),
      path: readString(d, 'path', ''),
      onLan: readBool(d, 'on_lan', false),
      remembered: readBool(d, 'remembered', false),
      hasSelfHostedRelay: readBool(d, 'has_self_hosted_relay', false),
      ask: readString(d, 'ask', 'none'),
      error: readString(d, 'error', ''),
    }));
  }

  return {
    localDeviceId,
    ownRelayCount: ownRelayCount > 0 ? ownRelayCount : ownRelays.length,
    ownRelays,
    devices,
  };
}

export function parseMonitorsPayload(rawJson: string): MonitorInfo[] {
  const arr: Array<Object | null | undefined> = parseJsonArray(rawJson);
  const monitors: MonitorInfo[] = [];
  for (let i = 0; i < arr.length; i++) {
    const m: JsonRecord | null = asRecord(arr[i]);
    if (m === null) {
      continue;
    }
    const dpiSteps: number[] = [];
    const rawSteps: Array<Object | null | undefined> = asArray(m['dpi_steps']);
    for (let j = 0; j < rawSteps.length; j++) {
      const stepVal: Object | null | undefined = rawSteps[j];
      if (typeof stepVal === 'number' && Number.isFinite(stepVal) && stepVal > 0) {
        dpiSteps.push(Math.round(stepVal));
      }
    }
    monitors.push(new MonitorInfo({
      index: Math.trunc(readNumber(m, 'index', i)),
      name: readString(m, 'name', ''),
      id: readString(m, 'id', ''),
      x: Math.trunc(readNumber(m, 'x', 0)),
      y: Math.trunc(readNumber(m, 'y', 0)),
      width: Math.trunc(readNumber(m, 'width', 0)),
      height: Math.trunc(readNumber(m, 'height', 0)),
      primary: readBool(m, 'primary', false),
      rotation: Math.trunc(readNumber(m, 'rotation', 0)),
      hz: Math.trunc(readNumber(m, 'hz', 60)),
      isVirtual: readBool(m, 'is_virtual', false),
      kind: Math.trunc(readNumber(m, 'kind', 0)),
      slot: Math.trunc(readNumber(m, 'slot', 0)),
      dpiPercent: Math.trunc(readNumber(m, 'dpi_percent', 0)),
      dpiSteps,
    }));
  }
  return monitors;
}

export function parseWindowsPayload(rawJson: string): RunningWindowItem[] {
  const arr: Array<Object | null | undefined> = parseJsonArray(rawJson);
  const windows: RunningWindowItem[] = [];
  for (let i = 0; i < arr.length; i++) {
    const w: JsonRecord | null = asRecord(arr[i]);
    if (w === null) {
      continue;
    }
    const rawHwnd: Object | null | undefined = w['hwnd'];
    let hwndNum: number = 0;
    let idStr: string = '';
    if (typeof rawHwnd === 'string') {
      idStr = rawHwnd;
      const parsedNum: number = Number(rawHwnd);
      hwndNum = Number.isFinite(parsedNum) ? parsedNum : 0;
    } else if (typeof rawHwnd === 'number' && Number.isFinite(rawHwnd)) {
      hwndNum = rawHwnd;
      idStr = String(rawHwnd);
    }
    if (idStr.length === 0) {
      idStr = readString(w, 'id', String(i));
    }
    windows.push(new RunningWindowItem({
      hwnd: hwndNum,
      id: idStr,
      appKey: readString(w, 'app_key', ''),
      appName: readString(w, 'app_name', ''),
      title: readString(w, 'title', ''),
      monitor: Math.trunc(readNumber(w, 'monitor', 0)),
      minimized: readBool(w, 'minimized', false),
      rx: readNumber(w, 'rx', 0),
      ry: readNumber(w, 'ry', 0),
      rw: readNumber(w, 'rw', 0),
      rh: readNumber(w, 'rh', 0),
    }));
  }
  return windows;
}

export function parseVdisplayPrefPayload(rawJson: string): VdisplayPref | null {
  const obj: JsonRecord | null = parseJsonObject(rawJson);
  if (obj === null) {
    return null;
  }
  const dpiMap: Map<string, number> = new Map<string, number>();
  const rawDpi: JsonRecord | null = asRecord(obj['monitor_dpi']);
  if (rawDpi !== null) {
    const keys: string[] = Object.keys(rawDpi);
    for (let i = 0; i < keys.length; i++) {
      const k: string = keys[i];
      const v: number = readNumber(rawDpi, k, 0);
      if (v > 0) {
        dpiMap.set(k, Math.round(v));
      }
    }
  }
  return new VdisplayPref({
    lastDisplayId: readString(obj, 'last_display_id', ''),
    hasAuto: readBool(obj, 'has_auto', false),
    autoMode: readBool(obj, 'auto_mode', true),
    customW: Math.trunc(readNumber(obj, 'custom_w', 1920)),
    customH: Math.trunc(readNumber(obj, 'custom_h', 1080)),
    customHz: Math.trunc(readNumber(obj, 'custom_hz', 60)),
    autoPrivacy: readBool(obj, 'auto_privacy', false),
    privacyOverlay: readBool(obj, 'privacy_overlay', true),
    lockOnDisconnect: readBool(obj, 'lock_on_disconnect', false),
    rememberMonitorDpi: readBool(obj, 'remember_monitor_dpi', false),
    monitorDpi: dpiMap,
  });
}

export function parseAudioStatePayload(rawJson: string): AudioState | null {
  const obj: JsonRecord | null = parseJsonObject(rawJson);
  if (obj === null) {
    return null;
  }
  return new AudioState({
    enabled: readBool(obj, 'enabled', true),
    volume: Math.trunc(readNumber(obj, 'volume', 100)),
    lastNonzeroVol: Math.trunc(readNumber(obj, 'lastNonzeroVol', readNumber(obj, 'last_nonzero_vol', 100))),
    channels: Math.trunc(readNumber(obj, 'channels', 2)),
    lossless: readBool(obj, 'lossless', false),
    activeRateHz: Math.trunc(readNumber(obj, 'activeRateHz', readNumber(obj, 'active_rate_hz', 48_000))),
    hostVolume: Math.trunc(readNumber(obj, 'hostVolume', readNumber(obj, 'host_volume', 100))),
    hostLastNonzeroVol: Math.trunc(readNumber(obj, 'hostLastNonzeroVol', readNumber(obj, 'host_last_nonzero_vol', 100))),
  });
}

export function parseFilePendingPayload(rawJson: string): ParsedFilePendingPayload | null {
  const obj: JsonRecord | null = parseJsonObject(rawJson);
  if (obj === null) {
    return null;
  }
  const peer: string = readString(obj, 'peer', '');
  if (peer.length === 0) {
    return null;
  }
  return {
    peer,
    batch: readString(obj, 'batch', ''),
    count: Math.trunc(readNumber(obj, 'count', 0)),
    textCount: Math.trunc(readNumber(obj, 'textCount', readNumber(obj, 'text_count', 0))),
    bytes: Math.trunc(readNumber(obj, 'bytes', 0)),
    confirm: readBool(obj, 'confirm', false),
    textPreview: readString(obj, 'textPreview', readString(obj, 'text_preview', '')),
  };
}

export function parseFileTransfersPayload(rawJson: string): ParsedFileTransfersPayload | null {
  const obj: JsonRecord | null = parseJsonObject(rawJson);
  if (obj === null) {
    return null;
  }
  const peer: string = readString(obj, 'peer', '');
  const rawJobs: Array<Object | null | undefined> = asArray(obj['jobs']);
  const jobs: ParsedTransferJob[] = [];
  for (let i = 0; i < rawJobs.length; i++) {
    const j: JsonRecord | null = asRecord(rawJobs[i]);
    if (j === null) {
      continue;
    }
    const paths: string[] = [];
    const rawPaths: Array<Object | null | undefined> = asArray(j['paths']);
    for (let k = 0; k < rawPaths.length; k++) {
      const p: Object | null | undefined = rawPaths[k];
      if (typeof p === 'string' && p.length > 0) {
        paths.push(p);
      }
    }
    const texts: string[] = [];
    const rawTexts: Array<Object | null | undefined> = asArray(j['texts']);
    for (let k = 0; k < rawTexts.length; k++) {
      const t: Object | null | undefined = rawTexts[k];
      if (typeof t === 'string') {
        texts.push(t);
      } else {
        const rec: JsonRecord | null = asRecord(t);
        if (rec !== null) {
          const textVal: string = readString(rec, 'text', '');
          if (textVal.length > 0) {
            texts.push(textVal);
          }
        }
      }
    }
    jobs.push({
      id: readString(j, 'id', ''),
      state: readString(j, 'state', ''),
      paths,
      texts,
      error: readString(j, 'error', ''),
    });
  }
  return { peer, jobs };
}

export function parseCursorShapeMeta(metaJson: string): ParsedCursorShapeMeta | null {
  const obj: JsonRecord | null = parseJsonObject(metaJson);
  if (obj === null) {
    return null;
  }
  const id: number = Math.trunc(readNumber(obj, 'id', 0));
  const width: number = Math.trunc(readNumber(obj, 'width', 0));
  const height: number = Math.trunc(readNumber(obj, 'height', 0));
  if (width <= 0 || height <= 0) {
    return null;
  }
  const dispW: number = Math.trunc(readNumber(obj, 'dispW', readNumber(obj, 'display_width', width)));
  const dispH: number = Math.trunc(readNumber(obj, 'dispH', readNumber(obj, 'display_height', height)));
  const hotX: number = Math.trunc(readNumber(obj, 'hotX', readNumber(obj, 'hot_x', 0)));
  const hotY: number = Math.trunc(readNumber(obj, 'hotY', readNumber(obj, 'hot_y', 0)));
  return {
    id,
    glyph: {
      width,
      height,
      displayWidth: dispW > 0 ? dispW : width,
      displayHeight: dispH > 0 ? dispH : height,
      hotX,
      hotY,
    },
  };
}

export function parseAppIconMeta(metaJson: string): ParsedAppIconMeta | null {
  const obj: JsonRecord | null = parseJsonObject(metaJson);
  if (obj === null) {
    return null;
  }
  const appKey: string = readString(obj, 'appKey', readString(obj, 'app_key', ''));
  return appKey.length > 0 ? { appKey } : null;
}

export function parseWindowThumbMeta(metaJson: string): ParsedWindowThumbMeta | null {
  const obj: JsonRecord | null = parseJsonObject(metaJson);
  if (obj === null) {
    return null;
  }
  const rawHwnd: Object | null | undefined = obj['hwnd'];
  if (typeof rawHwnd === 'string' && rawHwnd.length > 0) {
    const num: number = Number(rawHwnd);
    return { hwnd: Number.isFinite(num) ? num : 0, hwndKey: rawHwnd };
  }
  if (typeof rawHwnd === 'number' && Number.isFinite(rawHwnd)) {
    return { hwnd: rawHwnd, hwndKey: String(rawHwnd) };
  }
  return null;
}

export function parseClipboardMeta(metaJson: string): ParsedClipboardMeta | null {
  const obj: JsonRecord | null = parseJsonObject(metaJson);
  if (obj === null) {
    return null;
  }
  const format: number = Math.trunc(readNumber(obj, 'format', 0));
  return format > 0 ? { format } : null;
}

function parseNetworkCheckLevel(raw: string): NetworkCheckLevel {
  switch (raw.toLowerCase()) {
    case 'ok':
      return NetworkCheckLevel.Ok;
    case 'warn':
    case 'warning':
      return NetworkCheckLevel.Warn;
    case 'error':
    case 'fail':
      return NetworkCheckLevel.Error;
    default:
      return NetworkCheckLevel.Info;
  }
}

export function parseNetworkCheckReport(rawJson: string): NetworkCheckReport | null {
  const obj: JsonRecord | null = parseJsonObject(rawJson);
  if (obj === null) {
    return null;
  }
  const checks: NetworkCheckItem[] = [];
  const rawChecks: Array<Object | null | undefined> = asArray(obj['checks']);
  for (let i = 0; i < rawChecks.length; i++) {
    const c: JsonRecord | null = asRecord(rawChecks[i]);
    if (c === null) {
      continue;
    }
    checks.push({
      id: readString(c, 'id', String(i)),
      level: parseNetworkCheckLevel(readString(c, 'level', 'info')),
      title: readString(c, 'title', ''),
      value: readString(c, 'value', ''),
      detail: readString(c, 'detail', ''),
    });
  }
  return {
    ok: readBool(obj, 'ok', false),
    level: parseNetworkCheckLevel(readString(obj, 'level', 'info')),
    summary: readString(obj, 'summary', ''),
    elapsedMs: Math.trunc(readNumber(obj, 'elapsed_ms', readNumber(obj, 'elapsedMs', 0))),
    checks,
    plainText: readString(obj, 'plain_text', readString(obj, 'plainText', '')),
  };
}

export function parseNativeEvent(rawJson: string): ParsedNativeEvent | null {
  const ev: JsonRecord | null = parseJsonObject(rawJson);
  if (ev === null) {
    return null;
  }
  const type: string = readString(ev, 'type', '');
  const sessionToken: number = Math.trunc(readNumber(ev, 'sessionToken', readNumber(ev, 'session_token', 0)));

  switch (type) {
    case 'devicesUpdated': {
      const payload: ParsedDevicesPayload | null = parseDevicesPayload(readString(ev, 'devicesJson', ''));
      return payload !== null ? { kind: 'devicesUpdated', payload } : null;
    }
    case 'sessionState': {
      const state: string = readString(ev, 'state', '');
      return {
        kind: 'sessionState',
        sessionToken,
        state,
        phase: parseSessionPhase(state),
        message: readString(ev, 'message', ''),
      };
    }
    case 'streamInfo':
      return {
        kind: 'streamInfo',
        sessionToken,
        meta: new StreamMeta({
          width: Math.trunc(readNumber(ev, 'width', 1920)),
          height: Math.trunc(readNumber(ev, 'height', 1080)),
          encoder: readString(ev, 'encoder', ''),
          fps: Math.trunc(readNumber(ev, 'fps', 60)),
          maxKbps: Math.trunc(readNumber(ev, 'maxKbps', readNumber(ev, 'max_kbps', 20_000))),
        }),
      };
    case 'decodedFrame':
    case 'outputSizeChanged':
      return {
        kind: 'decodedFrame',
        sessionToken,
        width: Math.trunc(readNumber(ev, 'width', 0)),
        height: Math.trunc(readNumber(ev, 'height', 0)),
      };
    case 'monitors':
      return {
        kind: 'monitors',
        sessionToken,
        monitors: parseMonitorsPayload(readString(ev, 'monitorsJson', '')),
        currentIndex: Math.trunc(readNumber(ev, 'currentIndex', readNumber(ev, 'current_index', 0))),
      };
    case 'windows':
      return {
        kind: 'windows',
        sessionToken,
        windows: parseWindowsPayload(readString(ev, 'windowsJson', '')),
      };
    case 'stats':
      return {
        kind: 'stats',
        sessionToken,
        stats: new LiveStats({
          fps: Math.trunc(readNumber(ev, 'fps', 0)),
          kbps: Math.trunc(readNumber(ev, 'kbps', 0)),
          rttMs: Math.trunc(readNumber(ev, 'rttMs', readNumber(ev, 'rtt_ms', 0))),
          pathKind: readString(ev, 'pathKind', readString(ev, 'path_kind', '')),
        }),
      };
    case 'hint':
      return {
        kind: 'hint',
        sessionToken,
        code: Math.trunc(readNumber(ev, 'code', 0)),
        message: readString(ev, 'message', ''),
      };
    case 'notice':
      return {
        kind: 'notice',
        sessionToken,
        message: readString(ev, 'message', ''),
      };
    case 'cursorUse':
      return {
        kind: 'cursorUse',
        sessionToken,
        id: Math.trunc(readNumber(ev, 'id', 0)),
      };
    case 'cursorHidden':
      return { kind: 'cursorHidden', sessionToken };
    case 'cursorMeta':
      return {
        kind: 'cursorMeta',
        sessionToken,
        cursorKind: Math.trunc(readNumber(ev, 'kind', 0)),
      };
    case 'cursorPos':
      return {
        kind: 'cursorPos',
        sessionToken,
        visible: readBool(ev, 'visible', false),
        x: Math.trunc(readNumber(ev, 'x', 0)),
        y: Math.trunc(readNumber(ev, 'y', 0)),
      };
    case 'imeTarget':
      return {
        kind: 'imeTarget',
        sessionToken,
        seq: Math.trunc(readNumber(ev, 'seq', 0)),
        field: Math.trunc(readNumber(ev, 'field', 0)),
      };
    case 'relativeMouse':
      return {
        kind: 'relativeMouse',
        sessionToken,
        active: readBool(ev, 'active', false),
      };
    case 'touchCapability':
      return {
        kind: 'touchCapability',
        sessionToken,
        supported: readBool(ev, 'supported', false),
      };
    case 'hostMac':
      return {
        kind: 'hostMac',
        sessionToken,
        mac: readBool(ev, 'mac', false),
      };
    case 'vdisplayError':
      return {
        kind: 'vdisplayError',
        sessionToken,
        message: readString(ev, 'message', ''),
      };
    case 'vdriverStatus':
      return {
        kind: 'vdriverStatus',
        sessionToken,
        status: Math.trunc(readNumber(ev, 'status', 0)),
        error: readString(ev, 'error', ''),
      };
    case 'vdisplayPref': {
      const pref: VdisplayPref | null = parseVdisplayPrefPayload(readString(ev, 'prefJson', ''));
      return pref !== null ? { kind: 'vdisplayPref', sessionToken, pref } : null;
    }
    case 'gamepadDriverStatus':
      return {
        kind: 'gamepadDriverStatus',
        sessionToken,
        status: Math.trunc(readNumber(ev, 'status', -1)),
        error: readString(ev, 'error', ''),
      };
    case 'gamepadRumble':
      return {
        kind: 'gamepadRumble',
        sessionToken,
        slot: Math.trunc(readNumber(ev, 'slot', 0)),
        largeMotor: Math.trunc(readNumber(ev, 'largeMotor', readNumber(ev, 'large_motor', 0))),
        smallMotor: Math.trunc(readNumber(ev, 'smallMotor', readNumber(ev, 'small_motor', 0))),
      };
    case 'privacyScreenState':
      return {
        kind: 'privacyScreenState',
        sessionToken,
        on: readBool(ev, 'on', false),
        allowed: readBool(ev, 'allowed', false),
        physical: readBool(ev, 'physical', false),
        error: readString(ev, 'error', ''),
      };
    case 'lockState':
      return {
        kind: 'lockState',
        sessionToken,
        locked: readBool(ev, 'locked', false),
        canUnlock: readBool(ev, 'canUnlock', readBool(ev, 'can_unlock', false)),
      };
    case 'unlockResult':
      return {
        kind: 'unlockResult',
        sessionToken,
        ok: readBool(ev, 'ok', false),
        reasonCode: readNumber(ev, 'reason', 0),
      };
    case 'routeChanged':
      return {
        kind: 'routeChanged',
        sessionToken,
        relayOnly: readBool(ev, 'relayOnly', readBool(ev, 'relay_only', false)),
      };
    case 'audioState': {
      const audio: AudioState | null = parseAudioStatePayload(readString(ev, 'audioJson', ''));
      return audio !== null ? { kind: 'audioState', sessionToken, audio } : null;
    }
    case 'filePending': {
      const payload: ParsedFilePendingPayload | null = parseFilePendingPayload(readString(ev, 'json', ''));
      return payload !== null ? { kind: 'filePending', payload } : null;
    }
    case 'fileTransfersUpdated': {
      const payload: ParsedFileTransfersPayload | null = parseFileTransfersPayload(readString(ev, 'json', ''));
      return payload !== null ? { kind: 'fileTransfersUpdated', payload } : null;
    }
    default:
      return null;
  }
}

/**
 * Pure decoded-frame reducer matching Android `RcViewModel.withDecodedFrame`.
 * Preserves exact object identity (`===`) when `frameToken !== activeToken` so a
 * delayed first frame from a previous session can never replace a new session's size.
 */
export function withDecodedFrame(
  current: RcUiState,
  activeToken: number,
  frameToken: number,
  width: number,
  height: number,
): RcUiState {
  if (frameToken !== activeToken) {
    return current;
  }
  const hasSize: boolean = width > 0 && height > 0;
  const sizeChanged: boolean = hasSize && (width !== current.streamMeta.width || height !== current.streamMeta.height);
  if (current.hasFirstFrame && !sizeChanged) {
    return current;
  }
  const nextMeta: StreamMeta = sizeChanged
    ? new StreamMeta({
      width,
      height,
      encoder: current.streamMeta.encoder,
      fps: current.streamMeta.fps,
      maxKbps: current.streamMeta.maxKbps,
    })
    : current.streamMeta;
  return current.copy({
    hasFirstFrame: true,
    streamMeta: nextMeta,
  });
}

export function reduceSessionState(
  current: RcUiState,
  phase: SessionPhase,
  message: string,
): RcUiState {
  const nextHintCode: number = phase === SessionPhase.Connected ? current.hintCode : 0;
  const nextHintMsg: string = phase === SessionPhase.Connected ? current.hintMessage : '';
  const nextHasFirstFrame: boolean = phase === SessionPhase.Connecting ? false : current.hasFirstFrame;
  return current.copy({
    sessionPhase: phase,
    sessionMessage: message,
    hintCode: nextHintCode,
    hintMessage: nextHintMsg,
    hasFirstFrame: nextHasFirstFrame,
  });
}

export function reduceStreamInfo(current: RcUiState, meta: StreamMeta): RcUiState {
  return current.copy({ streamMeta: meta });
}

export function reduceMonitors(
  current: RcUiState,
  monitors: MonitorInfo[],
  currentIndex: number,
): RcUiState {
  const safeIndex: number = monitors.length === 0
    ? 0
    : Math.max(0, Math.min(currentIndex, monitors.length - 1));
  return current.copy({
    monitors,
    currentMonitorIndex: safeIndex,
  });
}

export function reduceWindows(
  current: RcUiState,
  incoming: RunningWindowItem[],
  preserveCardOrder: boolean,
): RcUiState {
  const ordered: RunningWindowItem[] = preserveCardOrder && current.windows.length > 0
    ? keepCardOrder(current.windows.map((w: RunningWindowItem): number => w.hwnd), incoming)
    : incoming;
  let nextActive: RunningWindowItem | null = current.activeWindow;
  if (nextActive !== null) {
    const activeId: string = nextActive.id;
    let found: RunningWindowItem | null = null;
    for (let i = 0; i < ordered.length; i++) {
      if (ordered[i].id === activeId) {
        found = ordered[i];
        break;
      }
    }
    nextActive = found;
  }
  return current.copy({
    windows: ordered,
    activeWindow: nextActive,
  });
}
