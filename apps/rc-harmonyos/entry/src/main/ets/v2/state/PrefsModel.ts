import {
  AppLanguage,
  appLanguageFromPref,
  FeedbackPrefs,
  FullscreenOrientation,
  fullscreenOrientationFromPref,
  QualityPrefs,
  ThemeMode,
  themeModeFromPref,
  TouchMode,
  touchModeFromPref,
} from '../model/Models';
import { KBM_DEFAULT_PROFILE_ID } from '../input/VirtualKbmModels';

/** Cold-boot preferences store and key shared with EntryAbility.ets. */
export const PREFS_STORE_NAME: string = 'rc_app_prefs';
export const PREFS_KEY_JSON: string = 'prefs_json';

export const SETTINGS_PREFS_STORE: string = 'rc_settings';
export const QUALITY_PREFS_STORE: string = 'rc_quality_prefs';
export const FEEDBACK_PREFS_STORE: string = FeedbackPrefs.PREFS_NAME;
export const HOST_MAC_PREFIX: string = 'host_mac_';
export const MAX_DEVICE_NAME_LEN: number = 32;

const VALID_RES_PRESETS: ReadonlyArray<number> = [0, 1, 1440, 1080, 720];
const VALID_FPS_PRESETS: ReadonlyArray<number> = [0, 30, 60, 90, 120, 144];
const VALID_MBPS_PRESETS: ReadonlyArray<number> = [0, 5, 10, 20, 40, 80];

export function deviceQualityPrefix(deviceId: string): string {
  return `dev_${deviceId.trim()}_`;
}

export function sanitizeQualityPrefs(
  rawRes: number,
  rawFps: number,
  rawMbps: number,
  yuv444: boolean,
  relayOnly: boolean,
  showStatsHud: boolean,
): QualityPrefs {
  const resPreset: number = VALID_RES_PRESETS.indexOf(rawRes) >= 0 ? rawRes : 0;
  const fpsPreset: number = VALID_FPS_PRESETS.indexOf(rawFps) >= 0 ? rawFps : 0;
  const mbpsPreset: number = VALID_MBPS_PRESETS.indexOf(rawMbps) >= 0 ? rawMbps : 0;
  return new QualityPrefs({
    resPreset,
    fpsPreset,
    mbpsPreset,
    yuv444,
    relayOnly,
    showStatsHud,
  });
}

export interface AppPrefsSnapshotInit {
  themeMode?: ThemeMode;
  language?: AppLanguage;
  deviceName?: string;
  touchMode?: TouchMode;
  fullscreenOrientation?: FullscreenOrientation;
  trackpadSensitivity?: number;
  naturalScroll?: boolean;
  showStatsHud?: boolean;
  defaultQuality?: string;
  defaultFps?: number;
  primaryRelayUrl?: string;
  easyTierCode?: string;
  easyTierEnabled?: boolean;
  hapticsEnabled?: boolean;
  clipboardSyncEnabled?: boolean;
  nativeMultiTouch?: boolean;
  virtualKbmActiveProfileId?: string;
  virtualKbmRiskNoticeAcknowledged?: boolean;
}

export class AppPrefsSnapshot {
  readonly themeMode: ThemeMode;
  readonly language: AppLanguage;
  readonly deviceName: string;
  readonly touchMode: TouchMode;
  readonly fullscreenOrientation: FullscreenOrientation;
  readonly trackpadSensitivity: number;
  readonly naturalScroll: boolean;
  readonly showStatsHud: boolean;
  readonly defaultQuality: string;
  readonly defaultFps: number;
  readonly primaryRelayUrl: string;
  readonly easyTierCode: string;
  readonly easyTierEnabled: boolean;
  readonly hapticsEnabled: boolean;
  readonly clipboardSyncEnabled: boolean;
  readonly nativeMultiTouch: boolean;
  readonly virtualKbmActiveProfileId: string;
  readonly virtualKbmRiskNoticeAcknowledged: boolean;

  constructor(init?: AppPrefsSnapshotInit) {
    this.themeMode = init !== undefined && init.themeMode !== undefined ? init.themeMode : ThemeMode.System;
    this.language = init !== undefined && init.language !== undefined ? init.language : AppLanguage.System;
    this.deviceName = init !== undefined && init.deviceName !== undefined ? init.deviceName : '';
    this.touchMode = init !== undefined && init.touchMode !== undefined ? init.touchMode : TouchMode.Trackpad;
    this.fullscreenOrientation = init !== undefined && init.fullscreenOrientation !== undefined
      ? init.fullscreenOrientation
      : FullscreenOrientation.Auto;
    this.trackpadSensitivity = init !== undefined && init.trackpadSensitivity !== undefined
      ? init.trackpadSensitivity
      : 1.0;
    this.naturalScroll = init !== undefined && init.naturalScroll !== undefined ? init.naturalScroll : false;
    this.showStatsHud = init !== undefined && init.showStatsHud !== undefined ? init.showStatsHud : false;
    this.defaultQuality = init !== undefined && init.defaultQuality !== undefined ? init.defaultQuality : 'auto';
    this.defaultFps = init !== undefined && init.defaultFps !== undefined ? init.defaultFps : 60;
    this.primaryRelayUrl = init !== undefined && init.primaryRelayUrl !== undefined ? init.primaryRelayUrl : '';
    this.easyTierCode = init !== undefined && init.easyTierCode !== undefined ? init.easyTierCode : '';
    this.easyTierEnabled = init !== undefined && init.easyTierEnabled !== undefined ? init.easyTierEnabled : false;
    this.hapticsEnabled = init !== undefined && init.hapticsEnabled !== undefined ? init.hapticsEnabled : true;
    this.clipboardSyncEnabled = init !== undefined && init.clipboardSyncEnabled !== undefined
      ? init.clipboardSyncEnabled
      : true;
    this.nativeMultiTouch = init !== undefined && init.nativeMultiTouch !== undefined ? init.nativeMultiTouch : false;
    this.virtualKbmActiveProfileId = init !== undefined && init.virtualKbmActiveProfileId !== undefined
      ? init.virtualKbmActiveProfileId
      : KBM_DEFAULT_PROFILE_ID;
    this.virtualKbmRiskNoticeAcknowledged = init !== undefined && init.virtualKbmRiskNoticeAcknowledged !== undefined
      ? init.virtualKbmRiskNoticeAcknowledged
      : false;
  }

  copy(patch?: AppPrefsSnapshotInit): AppPrefsSnapshot {
    return new AppPrefsSnapshot({
      themeMode: patch !== undefined && patch.themeMode !== undefined ? patch.themeMode : this.themeMode,
      language: patch !== undefined && patch.language !== undefined ? patch.language : this.language,
      deviceName: patch !== undefined && patch.deviceName !== undefined ? patch.deviceName : this.deviceName,
      touchMode: patch !== undefined && patch.touchMode !== undefined ? patch.touchMode : this.touchMode,
      fullscreenOrientation: patch !== undefined && patch.fullscreenOrientation !== undefined
        ? patch.fullscreenOrientation
        : this.fullscreenOrientation,
      trackpadSensitivity: patch !== undefined && patch.trackpadSensitivity !== undefined
        ? patch.trackpadSensitivity
        : this.trackpadSensitivity,
      naturalScroll: patch !== undefined && patch.naturalScroll !== undefined ? patch.naturalScroll : this.naturalScroll,
      showStatsHud: patch !== undefined && patch.showStatsHud !== undefined ? patch.showStatsHud : this.showStatsHud,
      defaultQuality: patch !== undefined && patch.defaultQuality !== undefined ? patch.defaultQuality : this.defaultQuality,
      defaultFps: patch !== undefined && patch.defaultFps !== undefined ? patch.defaultFps : this.defaultFps,
      primaryRelayUrl: patch !== undefined && patch.primaryRelayUrl !== undefined ? patch.primaryRelayUrl : this.primaryRelayUrl,
      easyTierCode: patch !== undefined && patch.easyTierCode !== undefined ? patch.easyTierCode : this.easyTierCode,
      easyTierEnabled: patch !== undefined && patch.easyTierEnabled !== undefined ? patch.easyTierEnabled : this.easyTierEnabled,
      hapticsEnabled: patch !== undefined && patch.hapticsEnabled !== undefined ? patch.hapticsEnabled : this.hapticsEnabled,
      clipboardSyncEnabled: patch !== undefined && patch.clipboardSyncEnabled !== undefined
        ? patch.clipboardSyncEnabled
        : this.clipboardSyncEnabled,
      nativeMultiTouch: patch !== undefined && patch.nativeMultiTouch !== undefined
        ? patch.nativeMultiTouch
        : this.nativeMultiTouch,
      virtualKbmActiveProfileId: patch !== undefined && patch.virtualKbmActiveProfileId !== undefined
        ? patch.virtualKbmActiveProfileId
        : this.virtualKbmActiveProfileId,
      virtualKbmRiskNoticeAcknowledged: patch !== undefined && patch.virtualKbmRiskNoticeAcknowledged !== undefined
        ? patch.virtualKbmRiskNoticeAcknowledged
        : this.virtualKbmRiskNoticeAcknowledged,
    });
  }
}

export interface ParsedPrefsPayload {
  readonly snapshot: AppPrefsSnapshot;
  readonly rawFields: Map<string, Object>;
}

function readStringField(obj: Record<string, Object>, key: string, fallback: string): string {
  const val: Object | undefined = obj[key];
  return typeof val === 'string' ? val as string : fallback;
}

function readNumberField(obj: Record<string, Object>, key: string, fallback: number): number {
  const val: Object | undefined = obj[key];
  return typeof val === 'number' && !Number.isNaN(val) ? val as number : fallback;
}

function readBoolField(obj: Record<string, Object>, key: string, fallback: boolean): boolean {
  const val: Object | undefined = obj[key];
  return typeof val === 'boolean' ? val as boolean : fallback;
}

/**
 * Parses `prefs_json` from `rc_app_prefs`, keeping EntryAbility's `themeMode` and `language`
 * schema intact and preserving any unrecognized keys for non-destructive re-serialization.
 */
export function parsePrefsJson(raw: string): ParsedPrefsPayload {
  const defaults: AppPrefsSnapshot = new AppPrefsSnapshot();
  const rawFields: Map<string, Object> = new Map<string, Object>();
  if (raw.length === 0) {
    return { snapshot: defaults, rawFields };
  }
  try {
    const parsed: Object = JSON.parse(raw) as Object;
    if (parsed === null || typeof parsed !== 'object' || Array.isArray(parsed)) {
      return { snapshot: defaults, rawFields };
    }
    const obj: Record<string, Object> = parsed as Record<string, Object>;
    const keys: string[] = Object.keys(obj);
    for (let i = 0; i < keys.length; i++) {
      const k: string = keys[i];
      rawFields.set(k, obj[k]);
    }
    const snapshot: AppPrefsSnapshot = new AppPrefsSnapshot({
      themeMode: themeModeFromPref(typeof obj['themeMode'] === 'string' ? obj['themeMode'] as string : null),
      language: appLanguageFromPref(typeof obj['language'] === 'string' ? obj['language'] as string : null),
      deviceName: readStringField(obj, 'deviceName', defaults.deviceName),
      touchMode: touchModeFromPref(typeof obj['touchMode'] === 'string' ? obj['touchMode'] as string : null),
      fullscreenOrientation: fullscreenOrientationFromPref(
        typeof obj['fullscreenOrientation'] === 'string' ? obj['fullscreenOrientation'] as string : null,
      ),
      trackpadSensitivity: readNumberField(obj, 'trackpadSensitivity', defaults.trackpadSensitivity),
      naturalScroll: readBoolField(obj, 'naturalScroll', defaults.naturalScroll),
      showStatsHud: readBoolField(obj, 'showStatsHud', defaults.showStatsHud),
      defaultQuality: readStringField(obj, 'defaultQuality', defaults.defaultQuality),
      defaultFps: readNumberField(obj, 'defaultFps', defaults.defaultFps),
      primaryRelayUrl: readStringField(obj, 'primaryRelayUrl', defaults.primaryRelayUrl),
      easyTierCode: readStringField(obj, 'easyTierCode', defaults.easyTierCode),
      easyTierEnabled: readBoolField(obj, 'easyTierEnabled', defaults.easyTierEnabled),
      hapticsEnabled: readBoolField(obj, 'hapticsEnabled', defaults.hapticsEnabled),
      clipboardSyncEnabled: readBoolField(obj, 'clipboardSyncEnabled', defaults.clipboardSyncEnabled),
      nativeMultiTouch: readBoolField(obj, 'nativeMultiTouch', defaults.nativeMultiTouch),
      virtualKbmActiveProfileId: readStringField(
        obj,
        'virtualKbmActiveProfileId',
        defaults.virtualKbmActiveProfileId,
      ),
      virtualKbmRiskNoticeAcknowledged: readBoolField(
        obj,
        'virtualKbmRiskNoticeAcknowledged',
        defaults.virtualKbmRiskNoticeAcknowledged,
      ),
    });
    return { snapshot, rawFields };
  } catch {
    return { snapshot: defaults, rawFields };
  }
}

/**
 * Serializes `AppPrefsSnapshot` into `prefs_json`, preserving any extra fields
 * previously present in the store so EntryAbility or sibling modules are never clobbered.
 */
export function serializePrefsJson(
  snapshot: AppPrefsSnapshot,
  preservedFields?: ReadonlyMap<string, Object>,
): string {
  const out: Record<string, Object> = {};
  if (preservedFields !== undefined) {
    preservedFields.forEach((value: Object, key: string): void => {
      out[key] = value;
    });
  }
  out['themeMode'] = snapshot.themeMode;
  out['language'] = snapshot.language;
  out['deviceName'] = snapshot.deviceName;
  out['touchMode'] = snapshot.touchMode;
  out['fullscreenOrientation'] = snapshot.fullscreenOrientation;
  out['trackpadSensitivity'] = snapshot.trackpadSensitivity;
  out['naturalScroll'] = snapshot.naturalScroll;
  out['showStatsHud'] = snapshot.showStatsHud;
  out['defaultQuality'] = snapshot.defaultQuality;
  out['defaultFps'] = snapshot.defaultFps;
  out['primaryRelayUrl'] = snapshot.primaryRelayUrl;
  out['easyTierCode'] = snapshot.easyTierCode;
  out['easyTierEnabled'] = snapshot.easyTierEnabled;
  out['hapticsEnabled'] = snapshot.hapticsEnabled;
  out['clipboardSyncEnabled'] = snapshot.clipboardSyncEnabled;
  out['nativeMultiTouch'] = snapshot.nativeMultiTouch;
  out['virtualKbmActiveProfileId'] = snapshot.virtualKbmActiveProfileId;
  out['virtualKbmRiskNoticeAcknowledged'] = snapshot.virtualKbmRiskNoticeAcknowledged;
  return JSON.stringify(out);
}
