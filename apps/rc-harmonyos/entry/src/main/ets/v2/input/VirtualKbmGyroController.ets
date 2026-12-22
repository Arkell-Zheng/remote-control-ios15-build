import { sensor } from '@kit.SensorServiceKit';
import { VirtualKbmGyroMath, GyroRotation } from './VirtualKbmGyroMath';
import { KBM_DEFAULT_GYRO_SENSITIVITY, KBM_MAX_GYRO_SENSITIVITY, KBM_MIN_GYRO_SENSITIVITY } from './VirtualKbmModels';
export class VirtualKbmGyroController {
  readonly hasGyroscope: boolean;
  private started: boolean = false;
  private active: boolean = false;
  private registered: boolean = false;
  private sensitivity: number = KBM_DEFAULT_GYRO_SENSITIVITY;
  private rotation: number = GyroRotation.R0;
  private lastTimestampNs: number = 0;
  private remX: number = 0;
  private remY: number = 0;
  private readonly onMouseDelta: (dx: number, dy: number) => void;
  private readonly shouldEmit?: () => boolean;
  constructor(onMouseDelta: (dx: number, dy: number) => void, shouldEmit?: () => boolean) {
    this.onMouseDelta = onMouseDelta;
    this.shouldEmit = shouldEmit;
    try {
      this.hasGyroscope = sensor.getSensorListSync().some((s: sensor.Sensor): boolean => s.sensorId === sensor.SensorId.GYROSCOPE);
    } catch (e) {
      this.hasGyroscope = false;
      console.warn('Virtual KBM gyroscope discovery: ' + (e as Error).message);
    }
  }
  private listener = (sample: sensor.GyroscopeResponse): void => {
    if (!this.started || !this.active)
      return;
    const prev: number = this.lastTimestampNs;
    this.lastTimestampNs = sample.timestamp;
    if (prev === 0 || sample.timestamp <= prev)
      return;
    if (this.shouldEmit !== undefined && !this.shouldEmit()) {
      this.remX = 0;
      this.remY = 0;
      return;
    }
    const r = VirtualKbmGyroMath.mapAngularVelocityToMouseDelta(sample.x, sample.y, sample.z, (sample.timestamp - prev) * 1e-9, this.rotation, this.sensitivity, VirtualKbmGyroMath.DEFAULT_DEADZONE_RAD_PER_SEC, this.remX, this.remY);
    this.remX = r.newRemX;
    this.remY = r.newRemY;
    if (r.dx !== 0 || r.dy !== 0)
      this.onMouseDelta(r.dx, r.dy);
  };
  start(): void {
    if (this.started)
      return;
    this.started = true;
    this.reset();
    this.syncRegistration();
  }
  stop(): void {
    if (!this.started && !this.registered)
      return;
    this.started = false;
    this.reset();
    this.syncRegistration();
  }
  updateConfig(active: boolean, sensitivity: number, displayRotation: number): void {
    const changed: boolean = this.active !== active;
    if (changed || displayRotation !== this.rotation)
      this.reset();
    this.active = active;
    this.rotation = displayRotation;
    this.sensitivity = Number.isFinite(sensitivity)
      ? Math.min(KBM_MAX_GYRO_SENSITIVITY, Math.max(KBM_MIN_GYRO_SENSITIVITY, sensitivity)) : KBM_DEFAULT_GYRO_SENSITIVITY;
    if (changed)
      this.syncRegistration();
  }
  private reset(): void {
    this.lastTimestampNs = 0;
    this.remX = 0;
    this.remY = 0;
  }
  private syncRegistration(): void {
    const enable: boolean = this.hasGyroscope && this.started && this.active;
    if (enable === this.registered)
      return;
    try {
      if (enable)
        sensor.on(sensor.SensorId.GYROSCOPE, this.listener, { interval: 'game' });
      else
        sensor.off(sensor.SensorId.GYROSCOPE, this.listener);
      this.registered = enable;
    }
    catch (e) {
      console.warn('Virtual KBM gyroscope subscription: ' + (e as Error).message);
    }
  }
}