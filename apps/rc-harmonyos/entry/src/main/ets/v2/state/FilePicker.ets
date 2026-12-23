import { common } from '@kit.AbilityKit';
import { fileIo, picker } from '@kit.CoreFileKit';
import { hilog } from '@kit.PerformanceAnalysisKit';
import { getActiveAbilityContext } from '../../entryability/EntryAbility';

const LOG_DOMAIN: number = 0x0000;
const LOG_TAG: string = 'FilePicker';
const STAGE_SUBDIR: string = 'rc_outgoing';
const DEFAULT_MAX_AGE_MS: number = 24 * 60 * 60 * 1000;

export interface PickedFile {
  readonly uri: string;
  readonly name: string;
  readonly stagedPath: string;
  readonly size: number;
}

function extractFileName(uri: string, fallbackIndex: number): string {
  let clean: string = uri;
  try {
    clean = decodeURIComponent(uri);
  } catch {
    clean = uri;
  }
  const slashIdx: number = clean.lastIndexOf('/');
  const rawName: string = slashIdx >= 0 ? clean.substring(slashIdx + 1) : clean;
  const sanitized: string = rawName.replace(/[\\/:*?"<>|]/g, '_').trim();
  if (sanitized.length > 0) {
    return sanitized;
  }
  return `file_${fallbackIndex}`;
}

export class FilePicker {
  async pickFiles(maxSelectNumber?: number, context?: common.UIAbilityContext): Promise<PickedFile[]> {
    const ctx: common.UIAbilityContext | undefined = context ?? getActiveAbilityContext();
    const docPicker: picker.DocumentViewPicker = ctx
      ? new picker.DocumentViewPicker(ctx)
      : new picker.DocumentViewPicker();
    const options: picker.DocumentSelectOptions = new picker.DocumentSelectOptions();
    if (maxSelectNumber !== undefined && maxSelectNumber > 0) {
      options.maxSelectNumber = maxSelectNumber;
    }
    const uris: Array<string> = await docPicker.select(options);
    if (!uris || uris.length === 0) {
      return [];
    }
    return this.stageUris(uris, ctx);
  }

  async pickFilePaths(maxSelectNumber?: number, context?: common.UIAbilityContext): Promise<string[]> {
    const picked: PickedFile[] = await this.pickFiles(maxSelectNumber, context);
    const paths: string[] = [];
    for (let i = 0; i < picked.length; i++) {
      paths.push(picked[i].stagedPath);
    }
    return paths;
  }

  stageUris(uris: ReadonlyArray<string>, context?: common.UIAbilityContext): PickedFile[] {
    const ctx: common.UIAbilityContext | undefined = context ?? getActiveAbilityContext();
    if (!ctx) {
      hilog.warn(LOG_DOMAIN, LOG_TAG, 'Cannot stage picked files: UIAbilityContext is unavailable');
      return [];
    }

    const stageDir: string = `${ctx.cacheDir}/${STAGE_SUBDIR}`;
    try {
      fileIo.mkdirSync(stageDir, true);
    } catch {
      // Directory may already exist.
    }

    const staged: PickedFile[] = [];
    const now: number = Date.now();
    for (let i = 0; i < uris.length; i++) {
      const uri: string = uris[i];
      const fileName: string = extractFileName(uri, i);
      const destPath: string = `${stageDir}/${now}_${i}_${fileName}`;
      let srcFile: fileIo.File | undefined = undefined;
      let destFile: fileIo.File | undefined = undefined;
      try {
        srcFile = fileIo.openSync(uri, fileIo.OpenMode.READ_ONLY);
        destFile = fileIo.openSync(
          destPath,
          fileIo.OpenMode.CREATE | fileIo.OpenMode.WRITE_ONLY | fileIo.OpenMode.TRUNC,
        );
        fileIo.copyFileSync(srcFile.fd, destFile.fd);
        const stat: fileIo.Stat = fileIo.statSync(destPath);
        staged.push({
          uri,
          name: fileName,
          stagedPath: destPath,
          size: stat.size,
        });
      } catch {
        hilog.warn(LOG_DOMAIN, LOG_TAG, 'Failed to stage picked file index %{public}d', i);
      } finally {
        if (destFile !== undefined) {
          try {
            fileIo.closeSync(destFile);
          } catch {
            // Ignore close errors.
          }
        }
        if (srcFile !== undefined) {
          try {
            fileIo.closeSync(srcFile);
          } catch {
            // Ignore close errors.
          }
        }
      }
    }
    return staged;
  }

  cleanupStagedFiles(maxAgeMs: number = DEFAULT_MAX_AGE_MS, context?: common.UIAbilityContext): void {
    const ctx: common.UIAbilityContext | undefined = context ?? getActiveAbilityContext();
    if (!ctx) {
      return;
    }
    const stageDir: string = `${ctx.cacheDir}/${STAGE_SUBDIR}`;
    try {
      if (!fileIo.accessSync(stageDir)) {
        return;
      }
      const cutoffSec: number = Math.floor((Date.now() - maxAgeMs) / 1000);
      const names: string[] = fileIo.listFileSync(stageDir);
      for (let i = 0; i < names.length; i++) {
        const fullPath: string = `${stageDir}/${names[i]}`;
        try {
          const stat: fileIo.Stat = fileIo.statSync(fullPath);
          if (stat.mtime < cutoffSec) {
            fileIo.unlinkSync(fullPath);
          }
        } catch {
          // Ignore per-file cleanup errors.
        }
      }
    } catch {
      // Ignore directory listing errors.
    }
  }
}

export const filePicker: FilePicker = new FilePicker();
