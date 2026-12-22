// Locked N-API contract for `libentry.so` (HarmonyOS NEXT native bridge).
// Event-driven push via napi_threadsafe_function (zero 40ms polling).

export type EventCallback = (eventJson: string) => void;
export type BinaryEventCallback = (
  kind: string,
  sessionToken: number,
  metaJson: string,
  data: ArrayBuffer
) => void;

export interface MediaStats {
  decodedFrames: number;
  droppedFrames: number;
  decodeErrors: number;
  audioUnderruns: number;
  codec: string;
  hardware: boolean;
}

// Engine lifecycle & event push registration
export function init(filesDir: string, deviceName: string): string;
export function setEventHandler(cb: EventCallback): void;
export function setBinaryHandler(cb: BinaryEventCallback): void;
export function clearEventHandlers(): void;

// Surface binding (XComponent surfaceId)
export function attachSurface(surfaceId: string): boolean;
export function detachSurface(surfaceId: string): void;
export function setSurfaceSize(surfaceId: string, width: number, height: number): void;
export function getMediaStats(): MediaStats;

// Network & lifecycle plumbing
export function setDnsServers(csv: string): void;
export function setBroadcasts(csv: string): void;
export function setLocalSubnets(csv: string): void;
export function networkChanged(): void;
export function onForeground(): void;
export function onBackground(): void;
export function diagnoseNetwork(netInfoJson: string, platform: string): Promise<string>;

// Identity, discovery, relay, EasyTier
export function setDeviceName(name: string): void;
export function setLanguage(lang: string): void;
export function setSelfForm(form: number): void;
export function renameDevice(idHex: string, alias: string): void;
export function triggerScan(): void;
export function pasteCode(text: string): Promise<string>;
export function decodeRoom(code: string): string;
export function setEasyTier(code: string): boolean;
export function setPrimaryRelay(url: string): void;
export function removeOwnRelay(url: string): void;

// Pairing / trust
export function rememberDevice(idHex: string): void;
export function forgetDevice(idHex: string): void;
export function agreeRemember(idHex: string): void;
export function refuseRemember(idHex: string): void;
export function cancelRemember(idHex: string): void;
export function retryDevice(idHex: string): void;

// Session & display
export function hasHevcHwDecoder(): boolean;
export function setHevcSupported(supported: boolean): void;
export function fallbackToH264(sessionToken: number): boolean;
export function connect(
  idHex: string,
  fitW: number,
  fitH: number,
  fps: number,
  relayOnly: boolean,
  screenW: number,
  screenH: number,
  screenHz: number,
  watchWindows: number,
  sessionToken: number,
  displayOverride: string
): string;
export function confirmInitialDisplay(sessionToken: number): boolean;
export function setRelayOnly(relayOnly: boolean): void;
export function disconnect(): void;
export function selectMonitor(index: number): void;
export function setMonitorDpi(monitorId: string, dpiPercent: number): void;
export function setRememberMonitorDpi(idHex: string, sessionToken: number, enabled: boolean): void;
export function setWatchWindows(mode: number): void;
export function focusWindow(hwnd: string): void;
export function focusWindowForPreview(sessionToken: number, hwnd: string): void;
export function finishLivePreviewFocus(sessionToken: number): void;
export function moveWindowToMonitor(hwnd: string, monitor: number): void;
export function createVirtualDisplay(
  idHex: string,
  followController: boolean,
  width: number,
  height: number,
  hz: number,
  markHasAuto: boolean,
  isAutoKind: boolean
): void;
export function closeVirtualDisplay(id: string): void;
export function installVirtualDisplayDriver(): void;
export function installGamepadDriver(): void;
export function setPrivacyScreen(on: boolean): void;
export function setAutoPrivacy(idHex: string, sessionToken: number, on: boolean): void;
export function setPrivacyOverlay(idHex: string, sessionToken: number, overlay: boolean): void;
export function setLockOnDisconnect(idHex: string, sessionToken: number, on: boolean): void;
export function sendLockOnDisconnect(idHex: string, sessionToken: number, on: boolean): void;
export function requestKeyframe(): void;
export function setQuality(
  fitW: number,
  fitH: number,
  shortSide: number,
  fps: number,
  kbps: number,
  yuv444: boolean,
  autoFps: boolean
): void;

// Audio
export function setAudioEnabled(enabled: boolean): void;
export function setAudioDeviceRate(rateHz: number): void;
export function toggleAudioEnabled(): void;
export function setAudioVolume(volume: number, commit: boolean): void;
export function setHostAudioVolume(volume: number, commit: boolean): void;
export function toggleHostAudioMute(): void;
export function setAudioOptions(lossless: boolean, channels: number): void;

// Input, IME, unlock, clipboard, files
export function sendMouseMove(x: number, y: number): void;
export function sendMouseDelta(dx: number, dy: number): void;
export function sendMouseButton(button: number, down: boolean): void;
export function sendTouchFrame(words: number[]): void;
export function sendPen(
  phase: number,
  x: number,
  y: number,
  pressure: number,
  tiltX: number,
  tiltY: number,
  flags: number
): void;
export function sendGamepadState(
  slot: number,
  activeMask: number,
  buttons: number,
  lt: number,
  rt: number,
  lx: number,
  ly: number,
  rx: number,
  ry: number
): void;
export function sendWheel(delta: number, horizontal: boolean): void;
export function sendKey(scan: number, down: boolean): void;
export function sendText(text: string): void;
export function imeTapUp(token: number, seq: number): void;
export function imeProbe(sessionId: number, seq: number, x: number, y: number): void;
export function sendUnlock(secret: string, isPin: boolean, autoUnlock: boolean): void;
export function releaseAll(): void;
export function sendClipboardText(text: string): void;
export function sendClipboardImage(png: ArrayBuffer): void;

// Files
export function sendFiles(json: string): boolean;
export function sendFileText(json: string): boolean;
export function pullFiles(json: string): boolean;
export function acceptFiles(json: string): boolean;
export function declineFiles(json: string): boolean;
