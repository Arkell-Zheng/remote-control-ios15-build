import { windowEnv, WindowEnvStore } from '../state/WindowEnvStore';
import {
  FROSTED_DARK_GLASS_FILL,
  FROSTED_LIGHT_GLASS_FILL,
  OVERLAY_DARK_GLASS_FILL,
  PLAIN_DARK_GLASS_FILL,
  PLAIN_LIGHT_GLASS_FILL,
} from './Theme';

/** HarmonyOS ArkUI provides native GPU backdropBlur on all supported API 12+ targets. */
export const supportsBackdropBlur: boolean = true;

/**
 * Shared frosted backdrop state handle matching Android `GlassBackdrop` (`GlassBackdrop.kt`).
 * Callers can toggle `active = false` during heavy scrolling for zero-cost frames.
 */
@ObservedV2
export class GlassBackdrop {
  @Trace active: boolean = true;
  @Trace radius: number = 18;
  @Trace saturation: number = 1.0;

  constructor(active: boolean = true, radius: number = 18, saturation: number = 1.0) {
    this.active = active;
    this.radius = radius;
    this.saturation = saturation;
  }
}

export function createGlassBackdrop(
  active: boolean = true,
  radius: number = 18,
  saturation: number = 1.0,
): GlassBackdrop {
  return new GlassBackdrop(active, radius, saturation);
}

/**
 * Reusable `@ComponentV2` frosted glass backdrop surface matching Android `GlassBackdrop.kt`.
 * Uses native `.backdropBlur(blurRadius)` when `active` is true, layered with tinted glass fill,
 * optional 22% top specular sheen, and pixel-aligned native ArkUI specular rim.
 */
@ComponentV2
export struct GlassBackdropSurface {
  @Param cornerRadius: number = 20;
  @Param blurRadius: number = 18;
  @Param darkOverlay: boolean = false;
  @Param active: boolean = true;
  @Param backdrop: GlassBackdrop | undefined = undefined;
  @Param showSheen: boolean = true;
  @Param showRim: boolean = true;
  @Param rimWidth: number = 0.9;
  @BuilderParam content: () => void = this.defaultEmptyBuilder;

  @Local private boxW: number = 0;
  @Local private boxH: number = 0;
  private env: WindowEnvStore = windowEnv;

  @Builder
  private defaultEmptyBuilder(): void {
  }

  @Computed
  get isDarkGlass(): boolean {
    return this.darkOverlay || this.env.isDark;
  }

  @Computed
  get isFrosted(): boolean {
    if (!supportsBackdropBlur || !this.active) {
      return false;
    }
    if (this.backdrop !== undefined) {
      return this.backdrop.active;
    }
    return true;
  }

  @Computed
  get effectiveBlurRadius(): number {
    if (!this.isFrosted) {
      return 0;
    }
    const r = this.backdrop !== undefined ? this.backdrop.radius : this.blurRadius;
    return Math.max(0, r);
  }

  @Computed
  get effectiveRadius(): number {
    if (this.boxW > 0 && this.boxH > 0) {
      return Math.min(this.cornerRadius, Math.min(this.boxW, this.boxH) / 2);
    }
    return this.cornerRadius;
  }

  @Computed
  get fillStops(): Array<[string, number]> {
    if (this.isFrosted) {
      return this.isDarkGlass ? FROSTED_DARK_GLASS_FILL : FROSTED_LIGHT_GLASS_FILL;
    }
    if (this.darkOverlay) {
      return OVERLAY_DARK_GLASS_FILL;
    }
    return this.env.isDark ? PLAIN_DARK_GLASS_FILL : PLAIN_LIGHT_GLASS_FILL;
  }

  @Computed
  get sheenStops(): Array<[string, number]> {
    return [
      [this.isDarkGlass ? '#2EFFFFFF' : '#6BFFFFFF', 0.0],
      ['#00FFFFFF', 0.22],
      ['#00FFFFFF', 1.0],
    ];
  }

  @Builder
  private buildSheenOverlay(): void {
    if (this.showSheen && this.boxW > 0 && this.boxH > 0) {
      Column()
        .width(this.boxW)
        .height(this.boxH)
        .borderRadius(this.effectiveRadius)
        .clip(true)
        .linearGradient({
          angle: 180,
          colors: this.sheenStops,
        })
        .hitTestBehavior(HitTestMode.None)
    }
  }

  build() {
    Stack({ alignContent: Alignment.TopStart }) {
      this.content()
    }
    .borderRadius(this.effectiveRadius)
    .clip(true)
    .backdropBlur(this.effectiveBlurRadius)
    .linearGradient({
      angle: 180,
      colors: this.fillStops,
    })
    .border(
      this.showRim
        ? {
          width: this.rimWidth,
          color: this.isDarkGlass ? '#38FFFFFF' : '#CCFFFFFF',
          radius: this.effectiveRadius,
        }
        : { width: 0, color: '#00000000' },
    )
    .onAreaChange((_oldArea: Area, newArea: Area) => {
      const w: number = typeof newArea.width === 'number' ? newArea.width : 0;
      const h: number = typeof newArea.height === 'number' ? newArea.height : 0;
      if (w > 0 && h > 0 && (Math.abs(w - this.boxW) > 0.5 || Math.abs(h - this.boxH) > 0.5)) {
        this.boxW = w;
        this.boxH = h;
      }
    })
  }
}
