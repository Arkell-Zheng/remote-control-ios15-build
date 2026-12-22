import { BusinessError, pasteboard } from '@kit.BasicServicesKit';
import { image } from '@kit.ImageKit';
import { hilog } from '@kit.PerformanceAnalysisKit';
import { ClipboardPayload, ClipboardSyncLogic, encodeUtf8 } from './ClipboardSyncLogic';

const LOG_DOMAIN: number = 0x0000;
const LOG_TAG: string = 'ClipboardSync';
const ERR_PERMISSION_DENIED: number = 201;

export type CanSendClipboardFn = (token: number) => boolean;
export type SendClipboardFn = (token: number, payload: ClipboardPayload, manual: boolean) => void;
export type ClipboardUnavailableFn = () => void;

function isPermissionDeniedError(err: Object): boolean {
  const biz: BusinessError = err as BusinessError;
  return biz !== undefined && biz !== null && biz.code === ERR_PERMISSION_DENIED;
}

/**
 * Owns one pasteboard listener and coordinates bidirectional clipboard sync.
 * Remote payloads are written directly to HarmonyOS SystemPasteboard; local reads
 * are attempted on update / resume / explicit PasteButton trigger and silently ignore
 * error 201 (permission denied) so restricted READ_PASTEBOARD is not required.
 */
export class ClipboardSyncManager {
  private readonly canSend: CanSendClipboardFn;
  private readonly send: SendClipboardFn;
  private readonly unavailable: ClipboardUnavailableFn;
  private readonly logic: ClipboardSyncLogic = new ClipboardSyncLogic();

  private token: number | null = null;
  private remoteSequence: number = 0;
  private acceptedSequence: number = 0;
  private focused: boolean = false;
  private applying: boolean = false;
  private baseline: number | null = null;
  private baselined: boolean = false;
  private busy: boolean = false;
  private readAgain: boolean = false;
  private manual: boolean = false;
  private listening: boolean = false;

  private readonly onPasteboardUpdate: () => void = (): void => {
    if (this.focused && !this.applying) {
      this.refresh();
    }
  };

  constructor(
    canSend: CanSendClipboardFn,
    send: SendClipboardFn,
    unavailable: ClipboardUnavailableFn,
  ) {
    this.canSend = canSend;
    this.send = send;
    this.unavailable = unavailable;
  }

  session(value: number | null): void {
    if (this.token === value) {
      return;
    }
    if (this.token === null && value !== null) {
      this.attachListener();
    } else if (value === null) {
      this.detachListener();
    }
    this.token = value;
    this.acceptedSequence = ++this.remoteSequence;
    this.logic.reset();
    this.baselined = false;
    this.baseline = null;
    this.manual = false;
    this.readAgain = false;
    if (this.focused && value !== null) {
      this.captureBaseline();
    }
  }

  enabled(value: boolean): void {
    if (this.logic.enabled !== value) {
      this.acceptedSequence = ++this.remoteSequence;
    }
    this.logic.enabled = value;
    if (this.focused) {
      this.captureBaseline();
    }
  }

  focus(value: boolean): void {
    this.focused = value;
    if (value) {
      this.refresh();
    }
  }

  remote(session: number, format: number, bytes: Uint8Array): void {
    if (this.token !== session || !this.logic.enabled) {
      return;
    }
    const sequence: number = ++this.remoteSequence;
    const payload: ClipboardPayload | null = ClipboardPayload.decode(format, bytes);
    if (sequence <= this.acceptedSequence || this.token !== session || !this.logic.enabled) {
      return;
    }
    if (payload !== null) {
      this.acceptedSequence = sequence;
      this.logic.receive(payload);
    }
    if (sequence === this.remoteSequence && this.focused) {
      this.refresh();
    }
  }

  resume(): void {
    if (this.focused) {
      this.refresh();
    }
  }

  /** Triggered by an explicit user action or HarmonyOS PasteButton grant. */
  sendNow(): void {
    if (!this.focused || this.token === null || !this.canSend(this.token)) {
      this.unavailable();
      return;
    }
    this.manual = true;
    this.refresh();
  }

  close(): void {
    this.session(null);
  }

  private attachListener(): void {
    if (this.listening) {
      return;
    }
    try {
      const sysBoard: pasteboard.SystemPasteboard = pasteboard.getSystemPasteboard();
      sysBoard.on('update', this.onPasteboardUpdate);
      this.listening = true;
    } catch {
      hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Failed to attach pasteboard listener.');
    }
  }

  private detachListener(): void {
    if (!this.listening) {
      return;
    }
    this.listening = false;
    try {
      const sysBoard: pasteboard.SystemPasteboard = pasteboard.getSystemPasteboard();
      sysBoard.off('update', this.onPasteboardUpdate);
    } catch {
      // Ignore teardown errors.
    }
  }

  private readChangeCount(): number | null {
    try {
      const sysBoard: pasteboard.SystemPasteboard = pasteboard.getSystemPasteboard();
      return sysBoard.getChangeCount();
    } catch {
      return null;
    }
  }

  private captureBaseline(): void {
    this.baseline = this.readChangeCount();
    this.baselined = true;
  }

  private refresh(): void {
    const id: number | null = this.token;
    if (id === null) {
      return;
    }
    if (!this.focused || (!this.logic.enabled && !this.manual)) {
      return;
    }
    if (this.busy) {
      this.readAgain = true;
      return;
    }
    this.busy = true;
    this.runRefresh(id).finally((): void => {
      this.busy = false;
      if (this.readAgain) {
        this.readAgain = false;
        this.refresh();
      }
    });
  }

  private async runRefresh(id: number): Promise<void> {
    let explicit: boolean = false;
    try {
      const remote: ClipboardPayload | null = (this.manual || !this.canSend(id)) ? null : this.logic.pendingRemote;
      if (remote !== null) {
        const appliedOk: boolean = await this.writeRemoteToSystem(id, remote);
        if (!appliedOk && this.logic.pendingRemote === remote) {
          this.logic.discard(remote);
        }
      }
      if (!this.focused || this.token !== id || !this.canSend(id)) {
        return;
      }
      explicit = this.manual;
      this.manual = false;
      const changeCount: number | null = this.readChangeCount();
      if (!explicit && (!this.logic.enabled || !this.baselined || (changeCount !== null && this.baseline === changeCount))) {
        if (!this.baselined) {
          this.captureBaseline();
        }
        return;
      }
      this.baseline = changeCount;
      this.baselined = true;

      const payload: ClipboardPayload | null = await this.readLocalPayload();
      const afterChangeCount: number | null = this.readChangeCount();
      const unchanged: boolean = changeCount === null || afterChangeCount === null || afterChangeCount === changeCount;
      if (this.focused && this.token === id && this.canSend(id) && unchanged) {
        if (payload !== null && this.logic.outgoing(payload, explicit)) {
          this.send(id, payload, explicit);
        } else if (explicit) {
          this.unavailable();
        }
      }
    } catch (err) {
      if (isPermissionDeniedError(err as Object)) {
        hilog.info(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Pasteboard read denied (201); awaiting PasteButton.');
        if (explicit || this.manual) {
          this.unavailable();
        }
        this.manual = false;
      } else {
        hilog.warn(LOG_DOMAIN, LOG_TAG, '%{public}s', 'Clipboard sync cycle failed.');
        if (explicit) {
          this.unavailable();
        }
      }
    }
  }

  private async writeRemoteToSystem(id: number, remote: ClipboardPayload): Promise<boolean> {
    if (!this.focused || this.token !== id || !this.canSend(id) || !this.logic.enabled || this.logic.pendingRemote !== remote) {
      return false;
    }
    const sysBoard: pasteboard.SystemPasteboard = pasteboard.getSystemPasteboard();
    let pasteData: pasteboard.PasteData | null = null;
    if (remote.text !== null) {
      pasteData = pasteboard.createData(pasteboard.MIMETYPE_TEXT_PLAIN, remote.text);
    } else if (remote.format === ClipboardPayload.PNG) {
      const copyBuf: ArrayBuffer = new ArrayBuffer(remote.bytes.byteLength);
      new Uint8Array(copyBuf).set(remote.bytes);
      const source: image.ImageSource = image.createImageSource(copyBuf);
      try {
        const pm: image.PixelMap = await source.createPixelMap();
        pasteData = pasteboard.createData(pasteboard.MIMETYPE_PIXELMAP, pm);
      } finally {
        source.release().catch(() => {});
      }
    }
    if (pasteData === null) {
      return false;
    }
    if (!this.focused || this.token !== id || !this.canSend(id) || !this.logic.enabled || this.logic.pendingRemote !== remote) {
      return false;
    }
    this.applying = true;
    try {
      await sysBoard.setData(pasteData);
      this.captureBaseline();
      this.logic.applied(remote);
      return true;
    } finally {
      this.applying = false;
    }
  }

  private async readLocalPayload(): Promise<ClipboardPayload | null> {
    const sysBoard: pasteboard.SystemPasteboard = pasteboard.getSystemPasteboard();
    const data: pasteboard.PasteData = await sysBoard.getData();
    if (data.hasType(pasteboard.MIMETYPE_TEXT_PLAIN)) {
      const text: string = data.getPrimaryText();
      if (text && text.length > 0 && text.length <= ClipboardPayload.MAX_TEXT) {
        const bytes: Uint8Array = encodeUtf8(text);
        if (bytes.byteLength > 0 && bytes.byteLength <= ClipboardPayload.MAX_TEXT) {
          return ClipboardPayload.decode(ClipboardPayload.TEXT, bytes);
        }
      }
    }
    if (data.hasType(pasteboard.MIMETYPE_PIXELMAP)) {
      const pm: image.PixelMap = data.getPrimaryPixelMap();
      if (pm) {
        const packer: image.ImagePacker = image.createImagePacker();
        try {
          const packOpts: image.PackingOption = { format: 'image/png', quality: 100 };
          const packed: ArrayBuffer = await packer.packToData(pm, packOpts);
          if (packed.byteLength > 0 && packed.byteLength <= ClipboardPayload.MAX_PNG) {
            return ClipboardPayload.decode(ClipboardPayload.PNG, new Uint8Array(packed));
          }
        } finally {
          packer.release().catch(() => {});
          pm.release().catch(() => {});
        }
      }
    }
    return null;
  }
}
