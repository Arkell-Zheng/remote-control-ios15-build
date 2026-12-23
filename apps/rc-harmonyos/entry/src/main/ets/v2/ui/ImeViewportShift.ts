export interface ViewportPoint {
  readonly x: number;
  readonly y: number;
}

export interface ViewportRect {
  readonly left: number;
  readonly top: number;
  readonly right: number;
  readonly bottom: number;
}

/** Vertical displacement in video-container coordinates. A floating bar only occludes its own rectangle. */
export function imeViewportShift(
  focus: ViewportPoint,
  height: number,
  bar: ViewportRect | null,
  bottom: number,
  margin: number,
): number {
  if (height <= 0) {
    return 0;
  }
  const upperLimit = Math.max(height - bottom - margin, 0);
  let target = bottom > 0 ? Math.min(focus.y, upperLimit) : focus.y;
  if (
    bar !== null &&
    focus.x >= bar.left &&
    focus.x <= bar.right &&
    target >= bar.top - margin &&
    target <= bar.bottom + margin
  ) {
    const above = bar.top - margin;
    const below = bar.bottom + margin;
    if (below <= upperLimit && (above < margin || below - target <= target - above)) {
      target = below;
    } else if (above >= margin) {
      target = above;
    } else if (below <= upperLimit) {
      target = below;
    }
  }
  return target - focus.y;
}
