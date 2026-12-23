import { SessionStats } from '../core/Models';
import { RC_RADII } from '../theme/Theme';

/**
 * Minimal live FPS + RTT HUD badge matching Android `StatsHudBadge` (FullscreenOverlays.kt:336-367).
 * Displays ONLY `${fps} fps` and `${rttMs} ms` joined by ` · ` (omits either if <= 0; hides if empty).
 * Flat translucent pill with no status dot, no backdrop blur, and `HitTestMode.None`.
 */
@Component
export struct StatsHud {
  @StorageProp('rcStats') stats: SessionStats | undefined = undefined;
  @StorageProp('rcSafeTop') safeTop: number = 0;
  @StorageProp('rcSafeLeft') safeLeft: number = 0;

  private buildHudText(): string {
    const s = this.stats;
    if (!s) {
      return '';
    }
    const fps = Math.round(s.fps);
    const rtt = Math.round(s.rttMs);
    if (fps > 0 && rtt > 0) {
      return `${fps} fps · ${rtt} ms`;
    }
    if (fps > 0) {
      return `${fps} fps`;
    }
    if (rtt > 0) {
      return `${rtt} ms`;
    }
    return '';
  }

  build() {
    if (this.buildHudText().length > 0) {
      Row() {
        Text(this.buildHudText())
          .fontSize(11.5)
          .fontWeight(FontWeight.Medium)
          .fontColor('#E6FFFFFF')
          .fontFeature('"tnum" 1')
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
      }
      .padding({ left: 9, right: 9, top: 4, bottom: 4 })
      .alignItems(VerticalAlign.Center)
      .borderRadius(RC_RADII.pill)
      .backgroundColor('#730E1014')
      .border({
        width: 0.5,
        color: '#2BFFFFFF',
        radius: RC_RADII.pill,
      })
      .margin({
        left: this.safeLeft + 12,
        top: this.safeTop + 12,
      })
      .hitTestBehavior(HitTestMode.None)
    }
  }
}
