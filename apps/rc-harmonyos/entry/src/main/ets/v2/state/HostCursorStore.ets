import { image } from '@kit.ImageKit';
import type { CursorGlyph } from '../model/Models';
import { HostCursor } from '../model/Models';

const MAX_CACHED_CURSOR_GLYPHS: number = 64;

interface CursorGlyphAsset {
  readonly glyph: CursorGlyph;
  readonly pixelMap: image.PixelMap;
}

function releasePixelMapQuietly(pm: image.PixelMap | null | undefined): void {
  if (pm === null || pm === undefined) {
    return;
  }
  try {
    pm.release().catch(() => {});
  } catch {
    // Ignore release error on already-freed PixelMap.
  }
}

/**
 * ArkUI State Management V2 store dedicated to high-frequency host cursor position
 * (up to 60 Hz) and cursor shape/glyph rendering. Kept completely separate from
 * RcAppStore so cursor motion never triggers re-renders of low-frequency chrome.
 */
@ObservedV2
export class HostCursorStore {
  // Position channel (updated up to 60 Hz)
  @Trace normX: number = 0.5;
  @Trace normY: number = 0.5;
  @Trace posVisible: boolean = false;

  // Shape channel (updated on cursor shape / visibility / meta changes)
  @Trace shapeVisible: boolean = true;
  @Trace currentCursorId: number = 0;
  @Trace cursorHiddenSeq: number = 0;
  /** 0 other/custom, 1 interactive/hand/resize, 2 text ibeam, 3 standard arrow */
  @Trace cursorMetaKind: number = 0;
  @Trace glyphRevision: number = 0;
  @Trace hotspotX: number = 0;
  @Trace hotspotY: number = 0;
  @Trace glyphRawWidth: number = 0;
  @Trace glyphRawHeight: number = 0;
  @Trace glyphWidth: number = 0;
  @Trace glyphHeight: number = 0;
  @Trace glyphPixelMap: image.PixelMap | null = null;

  // Cached arrow glyph for fallback when host switches to standard arrow
  @Trace arrowRawWidth: number = 0;
  @Trace arrowRawHeight: number = 0;
  @Trace arrowWidth: number = 0;
  @Trace arrowHeight: number = 0;
  @Trace arrowHotX: number = 0;
  @Trace arrowHotY: number = 0;
  @Trace arrowPixelMap: image.PixelMap | null = null;

  private readonly glyphCache: Map<number, CursorGlyphAsset> = new Map<number, CursorGlyphAsset>();
  private sessionGeneration: number = 0;
  private shapeSelectionSeq: number = 0;

  getSessionGeneration(): number {
    return this.sessionGeneration;
  }

  getShapeSelectionSeq(): number {
    return this.shapeSelectionSeq;
  }

  hideHostCursor(): void {
    if (this.posVisible) {
      this.posVisible = false;
    }
  }

  updatePosition(visible: boolean, rawX: number, rawY: number): void {
    const cursor: HostCursor = HostCursor.fromRaw(visible, rawX, rawY);
    if (this.posVisible !== cursor.visible) {
      this.posVisible = cursor.visible;
    }
    if (this.normX !== cursor.normX) {
      this.normX = cursor.normX;
    }
    if (this.normY !== cursor.normY) {
      this.normY = cursor.normY;
    }
  }

  useCursor(cursorId: number): void {
    this.shapeSelectionSeq += 1;
    this.currentCursorId = cursorId;
    this.shapeVisible = true;
    const cached: CursorGlyphAsset | undefined = this.glyphCache.get(cursorId);
    if (cached !== undefined) {
      this.applyActiveGlyph(cached);
    } else if (this.glyphPixelMap !== null) {
      this.glyphPixelMap = null;
      this.glyphRawWidth = 0;
      this.glyphRawHeight = 0;
      this.glyphWidth = 0;
      this.glyphHeight = 0;
      this.hotspotX = 0;
      this.hotspotY = 0;
      this.glyphRevision += 1;
    }
  }

  setCursorHidden(): void {
    this.shapeSelectionSeq += 1;
    this.shapeVisible = false;
    this.cursorHiddenSeq += 1;
    if (this.glyphPixelMap !== null || this.glyphWidth !== 0 || this.glyphHeight !== 0) {
      this.glyphPixelMap = null;
      this.glyphRawWidth = 0;
      this.glyphRawHeight = 0;
      this.glyphWidth = 0;
      this.glyphHeight = 0;
      this.hotspotX = 0;
      this.hotspotY = 0;
    }
    this.glyphRevision += 1;
  }

  setCursorMeta(kind: number): void {
    if (this.cursorMetaKind !== kind) {
      this.cursorMetaKind = kind;
    }
    if (kind === 3 && this.currentCursorId !== 0) {
      const cached: CursorGlyphAsset | undefined = this.glyphCache.get(this.currentCursorId);
      if (cached !== undefined) {
        this.applyArrowGlyph(cached);
      }
    }
  }

  /**
   * Commits an asynchronously decoded cursor PixelMap.
   * Guarded by `generation` so late decodes from a previous session are released immediately,
   * and guarded by `shapeVisible` + `currentCursorId` so a late decode never overwrites a
   * subsequent `cursorHidden` or cursor switch.
   */
  putDecodedGlyph(
    generation: number,
    cursorId: number,
    glyph: CursorGlyph,
    pixelMap: image.PixelMap,
  ): void {
    if (generation !== this.sessionGeneration) {
      releasePixelMapQuietly(pixelMap);
      return;
    }

    const existing: CursorGlyphAsset | undefined = this.glyphCache.get(cursorId);
    if (existing !== undefined && existing.pixelMap !== pixelMap) {
      this.releaseIfUnreferenced(existing.pixelMap);
    }
    this.glyphCache.set(cursorId, { glyph, pixelMap });
    this.evictOverflow(cursorId);

    const isCurrentVisible: boolean = this.shapeVisible && this.currentCursorId === cursorId;
    if (isCurrentVisible) {
      this.applyActiveGlyph({ glyph, pixelMap });
    }
    if (this.cursorMetaKind === 3 && this.currentCursorId === cursorId) {
      this.applyArrowGlyph({ glyph, pixelMap });
    }
  }

  reset(): void {
    this.sessionGeneration += 1;
    this.shapeSelectionSeq += 1;

    const toRelease: Set<image.PixelMap> = new Set<image.PixelMap>();
    this.glyphCache.forEach((asset: CursorGlyphAsset): void => {
      toRelease.add(asset.pixelMap);
    });
    if (this.glyphPixelMap !== null) {
      toRelease.add(this.glyphPixelMap);
    }
    if (this.arrowPixelMap !== null) {
      toRelease.add(this.arrowPixelMap);
    }
    this.glyphCache.clear();

    this.normX = 0.5;
    this.normY = 0.5;
    this.posVisible = false;
    this.shapeVisible = true;
    this.currentCursorId = 0;
    this.cursorHiddenSeq = 0;
    this.cursorMetaKind = 0;
    this.hotspotX = 0;
    this.hotspotY = 0;
    this.glyphRawWidth = 0;
    this.glyphRawHeight = 0;
    this.glyphWidth = 0;
    this.glyphHeight = 0;
    this.glyphPixelMap = null;
    this.arrowRawWidth = 0;
    this.arrowRawHeight = 0;
    this.arrowWidth = 0;
    this.arrowHeight = 0;
    this.arrowHotX = 0;
    this.arrowHotY = 0;
    this.arrowPixelMap = null;
    this.glyphRevision += 1;

    toRelease.forEach((pm: image.PixelMap): void => {
      releasePixelMapQuietly(pm);
    });
  }

  private applyActiveGlyph(asset: CursorGlyphAsset): void {
    this.glyphPixelMap = asset.pixelMap;
    this.glyphRawWidth = asset.glyph.width;
    this.glyphRawHeight = asset.glyph.height;
    this.glyphWidth = asset.glyph.displayWidth;
    this.glyphHeight = asset.glyph.displayHeight;
    this.hotspotX = asset.glyph.hotX;
    this.hotspotY = asset.glyph.hotY;
    this.glyphRevision += 1;
  }

  private applyArrowGlyph(asset: CursorGlyphAsset): void {
    const prevArrow: image.PixelMap | null = this.arrowPixelMap;
    this.arrowPixelMap = asset.pixelMap;
    this.arrowRawWidth = asset.glyph.width;
    this.arrowRawHeight = asset.glyph.height;
    this.arrowWidth = asset.glyph.displayWidth;
    this.arrowHeight = asset.glyph.displayHeight;
    this.arrowHotX = asset.glyph.hotX;
    this.arrowHotY = asset.glyph.hotY;
    if (prevArrow !== null && prevArrow !== asset.pixelMap) {
      this.releaseIfUnreferenced(prevArrow);
    }
  }

  private evictOverflow(keepId: number): void {
    if (this.glyphCache.size <= MAX_CACHED_CURSOR_GLYPHS) {
      return;
    }
    const keys: number[] = Array.from(this.glyphCache.keys());
    for (let i = 0; i < keys.length && this.glyphCache.size > MAX_CACHED_CURSOR_GLYPHS; i++) {
      const candidateId: number = keys[i];
      if (candidateId === keepId || candidateId === this.currentCursorId) {
        continue;
      }
      const removed: CursorGlyphAsset | undefined = this.glyphCache.get(candidateId);
      this.glyphCache.delete(candidateId);
      if (removed !== undefined) {
        this.releaseIfUnreferenced(removed.pixelMap);
      }
    }
  }

  private releaseIfUnreferenced(pm: image.PixelMap): void {
    if (pm === this.glyphPixelMap || pm === this.arrowPixelMap) {
      return;
    }
    let stillCached: boolean = false;
    this.glyphCache.forEach((asset: CursorGlyphAsset): void => {
      if (asset.pixelMap === pm) {
        stillCached = true;
      }
    });
    if (!stillCached) {
      releasePixelMapQuietly(pm);
    }
  }
}

export const hostCursorStore: HostCursorStore = new HostCursorStore();
