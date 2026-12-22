import { LiveStats } from '../model/Models';

/**
 * ArkUI State Management V2 store for native-pushed live stream telemetry
 * (fps, bitrate, RTT, path kind). Updated solely on native `stats` push events
 * with zero artificial polling timers.
 */
@ObservedV2
export class LiveStatsStore {
  @Trace fps: number = 0;
  @Trace kbps: number = 0;
  @Trace rttMs: number = 0;
  @Trace pathKind: string = '';

  push(fps: number, kbps: number, rttMs: number, pathKind: string): void {
    if (this.fps !== fps) {
      this.fps = fps;
    }
    if (this.kbps !== kbps) {
      this.kbps = kbps;
    }
    if (this.rttMs !== rttMs) {
      this.rttMs = rttMs;
    }
    if (this.pathKind !== pathKind) {
      this.pathKind = pathKind;
    }
  }

  apply(stats: LiveStats): void {
    this.push(stats.fps, stats.kbps, stats.rttMs, stats.pathKind);
  }

  reset(): void {
    this.push(0, 0, 0, '');
  }

  snapshot(): LiveStats {
    return new LiveStats({
      fps: this.fps,
      kbps: this.kbps,
      rttMs: this.rttMs,
      pathKind: this.pathKind,
    });
  }
}

export const liveStatsStore: LiveStatsStore = new LiveStatsStore();
