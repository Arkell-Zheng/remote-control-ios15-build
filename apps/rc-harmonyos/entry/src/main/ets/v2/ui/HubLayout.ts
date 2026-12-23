export interface DpBox {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface HubLayoutResult {
  sideBySide: boolean;
  tv: DpBox;
  list: DpBox;
  columns: number;
}

export interface HubStageFitResult {
  tray: boolean;
  x: number;
  y: number;
  w: number;
  h: number;
  radius: number;
  pad: number;
}

function clamp(value: number, lo: number, hi: number): number {
  return Math.min(hi, Math.max(lo, value));
}

export class HubStageFit {
  static compute(fw: number, fh: number, pw: number, ph: number, outerR: number = 14): HubStageFitResult {
    const safeFw: number = Math.max(1, fw);
    const safeFh: number = Math.max(1, fh);
    const safePw: number = Number.isFinite(pw) && pw > 0.5 ? pw : safeFw;
    const safePh: number = Number.isFinite(ph) && ph > 0.5 ? ph : safeFh;
    const boxR: number = Math.fround(safeFw / safeFh);
    const picR: number = Math.fround(safePw / safePh);
    // Preserve Kotlin Float rounding at the inclusive 4% full-bleed boundary.
    const mismatch: number = Math.fround(Math.max(boxR / picR, picR / boxR)) - 1;
    if (mismatch <= 0.04) {
      return { tray: false, x: 0, y: 0, w: safeFw, h: safeFh, radius: outerR, pad: 0 };
    }

    const pad: number = clamp(Math.round(Math.min(safeFw, safeFh) * 0.055), 6, 14);
    const aw: number = Math.max(1, safeFw - pad * 2);
    const ah: number = Math.max(1, safeFh - pad * 2);
    const w: number = aw / ah > picR ? ah * picR : aw;
    const h: number = aw / ah > picR ? ah : aw / picR;
    const radius: number = clamp(Math.round(Math.min(outerR - pad * 0.38, Math.min(w, h) * 0.12)), 5, 10);
    return { tray: true, x: (safeFw - w) / 2, y: (safeFh - h) / 2, w: w, h: h, radius: radius, pad: pad };
  }
}

export class HubLayout {
  static readonly GAP: number = 12;
  static readonly CARD_GAP: number = 12;
  static readonly CARD_MIN_W: number = 150;
  static readonly CARD_MAX_W: number = 240;
  static readonly SIDE_LIST_MIN_W: number = 314;
  static readonly TV_MAX_FRACTION: number = 0.66;
  static readonly SIDE_BIAS: number = 0.9;
  static readonly DOCK_ROOM: number = 72;

  static cardHeight(cardW: number): number {
    return cardW * 10.8 / 16;
  }

  static columnsFor(listW: number): number {
    const byMin: number = clamp(Math.floor((listW + HubLayout.CARD_GAP) / (HubLayout.CARD_MIN_W + HubLayout.CARD_GAP)), 1, 4);
    const byMax: number = Math.ceil((listW + HubLayout.CARD_GAP) / (HubLayout.CARD_MAX_W + HubLayout.CARD_GAP));
    return clamp(Math.max(byMin, byMax), 1, 5);
  }

  static compute(w: number, h: number, pcRatio: number, dockRoom: number = HubLayout.DOCK_ROOM,
    forceSide: boolean | null = null, stackedH: number | null = null): HubLayoutResult {
    const ratio: number = Number.isFinite(pcRatio) && pcRatio > 0.1 ? pcRatio : 16 / 9;
    const aw: number = Math.max(w, 1);
    const ah: number = Math.max(h, 1);
    const sah: number = stackedH !== null ? Math.max(stackedH, 1) : ah;
    const sideAvailH: number = Math.max(1, ah - dockRoom);
    const listMin: number = Math.max(HubLayout.SIDE_LIST_MIN_W, 2 * HubLayout.CARD_MIN_W + HubLayout.CARD_GAP,
      Math.min(370, Math.round(aw * 0.34)));
    const sideW: number = Math.max(0, Math.min(sideAvailH * ratio, aw - HubLayout.GAP - listMin));
    const sideArea: number = sideW * (sideW / ratio);

    const topCols: number = Math.max(2, HubLayout.columnsFor(aw));
    const cardW: number = (aw - (topCols - 1) * HubLayout.CARD_GAP) / topCols;
    const minRow: number = HubLayout.cardHeight(cardW) + dockRoom;
    const topH: number = Math.max(0, Math.min(aw / ratio, sah * HubLayout.TV_MAX_FRACTION, sah - HubLayout.GAP - minRow));
    const topArea: number = Math.min(aw, topH * ratio) * topH;
    if (forceSide ?? (sideArea >= HubLayout.SIDE_BIAS * topArea && sideW > 0)) {
      const tvW: number = clamp(sideW, aw * 0.35, Math.max(aw * 0.35, aw - HubLayout.GAP - listMin));
      const tvH: number = Math.min(sideAvailH, tvW / ratio);
      const list: DpBox = { x: tvW + HubLayout.GAP, y: 0, w: Math.max(1, aw - tvW - HubLayout.GAP), h: ah };
      const tv: DpBox = { x: 0, y: Math.max(0, (sideAvailH - tvH) / 2), w: tvW, h: tvH };
      return { sideBySide: true, tv: tv, list: list, columns: HubLayout.columnsFor(list.w) };
    }
    const tvH: number = Math.max(topH, 60);
    const tvW: number = Math.min(aw, tvH * ratio);
    const tv: DpBox = { x: Math.max(0, (aw - tvW) / 2), y: 0, w: tvW, h: tvH };
    const list: DpBox = { x: 0, y: tvH + HubLayout.GAP, w: aw, h: Math.max(1, sah - tvH - HubLayout.GAP) };
    return { sideBySide: false, tv: tv, list: list, columns: topCols };
  }
}

export interface DockMetrics {
  tileDp: number;
  gapDp: number;
  needsScroll: boolean;
}

export function computeDockMetrics(availW: number, totalIcons: number, compact: boolean): DockMetrics {
  const baseTile: number = compact ? 42 : 48;
  const minTile: number = compact ? 34 : 38;
  const baseGap: number = compact ? 6 : 8;
  const minGap: number = 4;
  const fixed: number = (compact ? 8 : 10) * 2 + 5;
  const fullNeed: number = fixed + totalIcons * (baseTile + baseGap);
  const minNeed: number = fixed + totalIcons * (minTile + minGap);
  if (availW <= 0 || fullNeed <= availW) {
    return { tileDp: baseTile, gapDp: baseGap, needsScroll: false };
  }
  if (minNeed <= availW) {
    const frac: number = clamp((availW - minNeed) / Math.max(1, fullNeed - minNeed), 0, 1);
    return {
      tileDp: clamp(minTile + frac * (baseTile - minTile), minTile, baseTile),
      gapDp: clamp(minGap + frac * (baseGap - minGap), minGap, baseGap),
      needsScroll: false,
    };
  }
  return { tileDp: minTile, gapDp: minGap, needsScroll: true };
}
