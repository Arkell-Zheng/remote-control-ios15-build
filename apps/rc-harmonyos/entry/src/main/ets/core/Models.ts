import { image } from '@kit.ImageKit';
import { AppLang } from '../theme/Strings';

export type TouchMode = 'trackpad' | 'direct';
export type ThemeMode = 'system' | 'light' | 'dark';
export type ControlCenterPage = 'main' | 'display' | 'quality' | 'audio' | 'input' | 'privacy';

export interface DeviceInfo {
  id: string;
  name: string;
  form: string;
  status: string;
  path: string;
  rttMs: number;
  remembered: boolean;
  ask: string;
  error: string;
  isOnline: boolean;
}

export interface MonitorInfo {
  index: number;
  id: string;
  width: number;
  height: number;
  hz: number;
  primary: boolean;
  isVirtual: boolean;
  slot: number;
  kind: number;
  scalePercent: number;
}

export interface WindowInfo {
  hwnd: string;
  id: string;
  appKey: string;
  appName: string;
  title: string;
  monitor: number;
  minimized: boolean;
}

export interface StreamInfo {
  width: number;
  height: number;
  fps: number;
  encoder: string;
  codec?: string;
  maxKbps?: number;
}

export interface SessionStats {
  fps: number;
  kbps: number;
  rttMs: number;
  pathKind: string;
  codec?: string;
}

export interface CursorShapeEntry {
  pixelMap: image.PixelMap;
  width: number;
  height: number;
  dispW: number;
  dispH: number;
  hotX: number;
  hotY: number;
}

export interface CursorState {
  posVisible: boolean;
  shapeVisible: boolean;
  normX: number;
  normY: number;
  x: number;
  y: number;
  shapeId: number;
  width: number;
  height: number;
  dispW: number;
  dispH: number;
  hotspotX: number;
  hotspotY: number;
  metaKind: number;
  pixelMap?: image.PixelMap;
}

export interface ImeTargetState {
  seq: number;
  field: string;
}

export interface AudioState {
  enabled: boolean;
  volume: number;
  hostVolume: number;
  hostMuted: boolean;
  lossless: boolean;
  channels: number;
}

export interface PrivacyScreenState {
  active: boolean;
  allowed: boolean;
  physical: boolean;
  autoEnable: boolean;
  lockOnDisconnect: boolean;
  error: string;
}

export interface LockState {
  locked: boolean;
  canUnlock: boolean;
  error: string;
}

export interface AppPrefs {
  themeMode: ThemeMode;
  language: AppLang;
  deviceName: string;
  touchMode: TouchMode;
  trackpadSensitivity: number;
  naturalScroll: boolean;
  showStatsHud: boolean;
  defaultQuality: string;
  defaultFps: number;
  primaryRelayUrl: string;
  easyTierCode: string;
  hapticsEnabled: boolean;
}

export interface DoctorCheck {
  level: string;
  title: string;
  value: string;
  detail: string;
}

export interface DoctorReport {
  level: string;
  summary: string;
  elapsedMs: number;
  checks: DoctorCheck[];
}

export interface FilePendingInfo {
  id: string;
  peerId: string;
  peerName: string;
  count: number;
  totalBytes: number;
  names: string[];
  isText: boolean;
  textPreview: string;
}

export interface FileTransferJob {
  id: string;
  peerId: string;
  name: string;
  direction: string;
  status: string;
  bytesDone: number;
  bytesTotal: number;
  error: string;
}

export function createDefaultPrefs(): AppPrefs {
  return {
    themeMode: 'system',
    language: 'system',
    deviceName: '',
    touchMode: 'trackpad',
    trackpadSensitivity: 1.0,
    naturalScroll: true,
    showStatsHud: false,
    defaultQuality: 'auto',
    defaultFps: 60,
    primaryRelayUrl: '',
    easyTierCode: '',
    hapticsEnabled: true,
  };
}

export function createEmptyStreamInfo(): StreamInfo {
  return {
    width: 1920,
    height: 1080,
    fps: 60,
    encoder: '',
    codec: '',
    maxKbps: 0,
  };
}

export function createEmptyStats(): SessionStats {
  return {
    fps: 0,
    kbps: 0,
    rttMs: 0,
    pathKind: '',
    codec: '',
  };
}

export function createDefaultAudioState(): AudioState {
  return {
    enabled: true,
    volume: 100,
    hostVolume: 100,
    hostMuted: false,
    lossless: false,
    channels: 2,
  };
}

export function createDefaultPrivacyState(): PrivacyScreenState {
  return {
    active: false,
    allowed: true,
    physical: false,
    autoEnable: false,
    lockOnDisconnect: false,
    error: '',
  };
}

export function createDefaultLockState(): LockState {
  return {
    locked: false,
    canUnlock: false,
    error: '',
  };
}

export function createDefaultCursorState(): CursorState {
  return {
    posVisible: false,
    shapeVisible: false,
    normX: 0.5,
    normY: 0.5,
    x: 0,
    y: 0,
    shapeId: 0,
    width: 0,
    height: 0,
    dispW: 0,
    dispH: 0,
    hotspotX: 0,
    hotspotY: 0,
    metaKind: 0,
  };
}
