import { image } from '@kit.ImageKit';
import { LengthMetricsUnit } from '@kit.ArkUI';

export interface DockIconAsset {
  bitmap: image.PixelMap;
}

export class DockIconNormalizer {
  static async normalize(src: image.PixelMap): Promise<DockIconAsset> {
    const info: image.ImageInfo = await src.getImageInfo();
    const w: number = info.size.width;
    const h: number = info.size.height;
    if (w <= 0 || h <= 0) {
      return { bitmap: src };
    }

    // PixelMap.readPixels supplies BGRA_8888; reuse at most 64 KiB, even for a single wide row.
    const tileW: number = Math.min(w, 16 * 1024);
    const tileH: number = Math.min(h, Math.floor(16 * 1024 / tileW));
    const buf: ArrayBuffer = new ArrayBuffer(tileW * tileH * 4);
    const pixels: Uint8Array = new Uint8Array(buf);
    let minX: number = w;
    let maxX: number = -1;
    let minY: number = h;
    let maxY: number = -1;
    let count: number = 0;
    for (let top: number = 0; top < h; top += tileH) {
      const rows: number = Math.min(tileH, h - top);
      for (let left: number = 0; left < w; left += tileW) {
        const cols: number = Math.min(tileW, w - left);
        const area: image.PositionArea = {
          pixels: buf, offset: 0, stride: cols * 4,
          region: { x: left, y: top, size: { width: cols, height: rows } },
        };
        await src.readPixels(area);
        for (let y: number = 0; y < rows; y++) {
          for (let x: number = 0; x < cols; x++) {
            if (pixels[(y * cols + x) * 4 + 3] >= 16) {
              minX = Math.min(minX, left + x);
              maxX = Math.max(maxX, left + x);
              minY = Math.min(minY, top + y);
              maxY = Math.max(maxY, top + y);
              count++;
            }
          }
        }
      }
    }
    if (count === 0) {
      return { bitmap: src };
    }

    const out: number = 128;
    const cw: number = maxX - minX + 1;
    const ch: number = maxY - minY + 1;
    const fill: number = count / (cw * ch);
    const frac: number = Math.max(0.84, Math.min(0.94, 0.96 - 0.13 * fill));
    const scale: number = out * frac / Math.max(cw, ch);
    const dstW: number = cw * scale;
    const dstH: number = ch * scale;
    const canvas: OffscreenCanvas = new OffscreenCanvas(out, out, LengthMetricsUnit.PX);
    const ctx: OffscreenCanvasRenderingContext2D = canvas.getContext('2d', new RenderingContextSettings(true));
    ctx.imageSmoothingEnabled = true;
    ctx.shadowColor = 'rgba(10, 14, 24, 0.243137)';
    ctx.shadowBlur = 4.5;
    ctx.shadowOffsetY = 3;
    ctx.drawImage(src, minX, minY, cw, ch, (out - dstW) / 2, (out - dstH) / 2 - 1, dstW, dstH);
    return { bitmap: ctx.getPixelMap(0, 0, out, out) };
  }
}
