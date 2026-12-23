import { GameMouseCursor } from '../input/MouseMath';
import { MonitorInfo, TouchMode } from '../model/Models';
import { HostCursorStore, hostCursorStore } from '../state/HostCursorStore';
import {
  computeCursorOverlayRect,
  CursorOverlayRect,
  hostDesktopToScreenScale,
  mapStreamToScreen,
  MIN_CURSOR_BOX_DP,
  Offset,
} from './CoordinateMapping';

const VECTOR_STROKE_VP: number = 2.6;
const VECTOR_STROKE_PAD_VP: number = VECTOR_STROKE_VP * 0.6;

/**
 * Isolated ArkUI V2 software cursor overlay.
 *
 * Subscribes exclusively to `hostCursorStore` (plus viewport transform `@Param`s)
 * so 60 Hz host cursor motion never re-renders `FullscreenScreen`.
 * Uses `.translate({ x, y })` from TopStart (zero layout reflow) and stacked
 * `Polygon` vector arrow fallback (never `Path.commands()`).
 */
@ComponentV2
export struct CursorOverlay {
  @Param containerWidth: number = 0;
  @Param containerHeight: number = 0;
  @Param streamWidth: number = 1920;
  @Param streamHeight: number = 1080;
  @Param activeMonitor: MonitorInfo | null = null;
  @Param zoomScale: number = 1;
  @Param panX: number = 0;
  @Param panY: number = 0;
  @Param touchMode: TouchMode = TouchMode.Trackpad;
  @Param localCursorX: number = 0.5;
  @Param localCursorY: number = 0.5;
  @Param externalMouseActive: boolean = false;
  @Param cursorMode: GameMouseCursor = GameMouseCursor.SESSION;

  private readonly cursorStore: HostCursorStore = hostCursorStore;

  @Computed
  get shouldShow(): boolean {
    if (this.externalMouseActive || this.cursorMode !== GameMouseCursor.SESSION) {
      return false;
    }
    if (this.containerWidth <= 0 || this.containerHeight <= 0) {
      return false;
    }
    if (!this.cursorStore.shapeVisible && this.touchMode !== TouchMode.Trackpad) {
      return false;
    }
    if (!this.cursorStore.posVisible && this.touchMode !== TouchMode.Trackpad) {
      return false;
    }
    return true;
  }

  @Computed
  get screenPos(): Offset | null {
    if (!this.shouldShow) {
      return null;
    }
    const nx: number = this.cursorStore.posVisible ? this.cursorStore.normX : this.localCursorX;
    const ny: number = this.cursorStore.posVisible ? this.cursorStore.normY : this.localCursorY;
    return mapStreamToScreen(
      nx,
      ny,
      this.containerWidth,
      this.containerHeight,
      this.streamWidth,
      this.streamHeight,
      this.zoomScale,
      this.panX,
      this.panY,
    );
  }

  @Computed
  get hostToScreen(): number {
    return hostDesktopToScreenScale(
      this.containerWidth,
      this.containerHeight,
      this.streamWidth,
      this.streamHeight,
      this.activeMonitor,
      this.zoomScale,
    );
  }

  @Computed
  get usePrimaryGlyph(): boolean {
    return (
      this.cursorStore.shapeVisible &&
      this.cursorStore.glyphPixelMap !== null &&
      this.cursorStore.glyphWidth > 0 &&
      this.cursorStore.glyphHeight > 0
    );
  }

  @Computed
  get useArrowGlyph(): boolean {
    return (
      !this.usePrimaryGlyph &&
      this.touchMode === TouchMode.Trackpad &&
      this.cursorStore.arrowPixelMap !== null &&
      this.cursorStore.arrowWidth > 0 &&
      this.cursorStore.arrowHeight > 0
    );
  }

  @Computed
  get primaryGlyphRect(): CursorOverlayRect | null {
    const pos: Offset | null = this.screenPos;
    if (pos === null || !this.usePrimaryGlyph) {
      return null;
    }
    return computeCursorOverlayRect(
      pos.x,
      pos.y,
      this.cursorStore.glyphRawWidth,
      this.cursorStore.glyphRawHeight,
      this.cursorStore.glyphWidth,
      this.cursorStore.glyphHeight,
      this.cursorStore.hotspotX,
      this.cursorStore.hotspotY,
      this.hostToScreen,
      MIN_CURSOR_BOX_DP,
    );
  }

  @Computed
  get arrowGlyphRect(): CursorOverlayRect | null {
    const pos: Offset | null = this.screenPos;
    if (pos === null || !this.useArrowGlyph) {
      return null;
    }
    return computeCursorOverlayRect(
      pos.x,
      pos.y,
      this.cursorStore.arrowRawWidth,
      this.cursorStore.arrowRawHeight,
      this.cursorStore.arrowWidth,
      this.cursorStore.arrowHeight,
      this.cursorStore.arrowHotX,
      this.cursorStore.arrowHotY,
      this.hostToScreen,
      MIN_CURSOR_BOX_DP,
    );
  }

  @Computed
  get vectorCursorScale(): number {
    return Math.max(17 * this.hostToScreen, MIN_CURSOR_BOX_DP * 0.6) / 1.12;
  }

  @Computed
  get vectorBoxW(): number {
    return this.vectorCursorScale * 0.76 + VECTOR_STROKE_PAD_VP * 2;
  }

  @Computed
  get vectorBoxH(): number {
    return this.vectorCursorScale * 1.12 + VECTOR_STROKE_PAD_VP * 2;
  }

  @Computed
  get vectorArrowPoints(): Array<[number, number]> {
    const s: number = this.vectorCursorScale;
    const pad: number = VECTOR_STROKE_PAD_VP;
    return [
      [pad, pad],
      [pad, pad + s],
      [pad + s * 0.28, pad + s * 0.74],
      [pad + s * 0.50, pad + s * 1.12],
      [pad + s * 0.66, pad + s * 1.04],
      [pad + s * 0.44, pad + s * 0.66],
      [pad + s * 0.76, pad + s * 0.62],
    ];
  }

  build() {
    Stack({ alignContent: Alignment.TopStart }) {
      if (this.screenPos !== null) {
        if (this.usePrimaryGlyph && this.primaryGlyphRect !== null && this.cursorStore.glyphPixelMap !== null) {
          Image(this.cursorStore.glyphPixelMap)
            .width(this.primaryGlyphRect.drawW)
            .height(this.primaryGlyphRect.drawH)
            .objectFit(ImageFit.Fill)
            .interpolation(ImageInterpolation.High)
            .draggable(false)
            .hitTestBehavior(HitTestMode.None)
            .translate({ x: this.primaryGlyphRect.offX, y: this.primaryGlyphRect.offY })
        } else if (this.useArrowGlyph && this.arrowGlyphRect !== null && this.cursorStore.arrowPixelMap !== null) {
          Image(this.cursorStore.arrowPixelMap)
            .width(this.arrowGlyphRect.drawW)
            .height(this.arrowGlyphRect.drawH)
            .objectFit(ImageFit.Fill)
            .interpolation(ImageInterpolation.High)
            .draggable(false)
            .hitTestBehavior(HitTestMode.None)
            .translate({ x: this.arrowGlyphRect.offX, y: this.arrowGlyphRect.offY })
        } else {
          Stack({ alignContent: Alignment.TopStart }) {
            Polygon({ width: this.vectorBoxW, height: this.vectorBoxH })
              .points(this.vectorArrowPoints)
              .fill(Color.Transparent)
              .stroke('#CC0D0D12')
              .strokeWidth(VECTOR_STROKE_VP)
              .strokeLineJoin(LineJoinStyle.Round)
              .antiAlias(true)
            Polygon({ width: this.vectorBoxW, height: this.vectorBoxH })
              .points(this.vectorArrowPoints)
              .fill('#FFFFFFFF')
              .antiAlias(true)
          }
          .width(this.vectorBoxW)
          .height(this.vectorBoxH)
          .hitTestBehavior(HitTestMode.None)
          .translate({
            x: this.screenPos.x - VECTOR_STROKE_PAD_VP,
            y: this.screenPos.y - VECTOR_STROKE_PAD_VP,
          })
        }
      }
    }
    .width('100%')
    .height('100%')
    .hitTestBehavior(HitTestMode.None)
  }
}
