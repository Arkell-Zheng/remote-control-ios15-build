import { KbmBinding, KbmBlankTapMode, KbmCameraMode, KbmControl, KbmControlHaptic, KbmControlType, KbmGyroMode, KbmImportErrorCode, KbmKeyCatalog, KbmLayouts, KbmMouseAction, KbmPillPositions, KbmProfile, KbmStickMode, KbmTriggerMode, KbmWheelSector, kbmBlankTapModeFromWire, kbmCameraModeFromWire, kbmControlHapticFromWire, kbmControlTypeFromWire, kbmGyroModeFromWire, kbmMouseActionFromWire, kbmStickModeFromWire, kbmTriggerModeFromWire, KBM_BUILTIN_IDS, KBM_DEFAULT_PROFILE_ID, KBM_BUILTIN_MMO_ID, KBM_DEFAULT_GYRO_SENSITIVITY, KBM_DEFAULT_TURBO_RATE_HZ, KBM_MAX_COMBO_KEYS, KBM_MAX_CONTROLS, KBM_MAX_LABEL_LEN, KBM_MAX_PROFILE_NAME_LEN, KBM_MAX_SHARE_BYTES, KBM_MAX_TURBO_RATE_HZ, KBM_MIN_TURBO_RATE_HZ, KBM_SCHEMA_VERSION } from './VirtualKbmModels';
import type { KbmImportResult, KbmPillPos } from './VirtualKbmModels';
class Invalid extends Error {
  readonly code: KbmImportErrorCode;
  constructor(code: KbmImportErrorCode) { super(code); this.code = code; }
}
function invalid(code: KbmImportErrorCode = KbmImportErrorCode.INVALID_SCHEMA): never { throw new Invalid(code); }
function clean(s: string, limit: number): string {
  return s.replace(/[\u0000-\u001f\u007f-\u009f]/g, '').trim().slice(0, limit).replace(/[\ud800-\udbff]$/, '');
}
function uuid(): string {
  // Profile IDs identify local layouts, not accounts or credentials.
  return 'xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx'.replace(/[xy]/g, (c: string): string => {
    const r: number = Math.floor(Math.random() * 16);
    return (c === 'x' ? r : (r & 3) | 8).toString(16);
  });
}
function newId(candidate: string, source?: string): string {
  return candidate.trim() !== '' && !KBM_BUILTIN_IDS.has(candidate) && candidate !== source ? candidate : uuid();
}
function shareSize(s: string): void {
  let bytes: number = 0;
  for (let i = 0; i < s.length; i++) {
    const n: number = s.charCodeAt(i);
    if (n < 128)
      bytes++;
    else if (n < 2048)
      bytes += 2;
    else if (n >= 0xd800 && n <= 0xdbff && s.charCodeAt(i + 1) >= 0xdc00 && s.charCodeAt(i + 1) <= 0xdfff) {
      bytes += 4;
      i++;
    }
    else
      bytes += 3;
    if (bytes > KBM_MAX_SHARE_BYTES)
      invalid(KbmImportErrorCode.TOO_LARGE);
  }
}
// Keep numeric tokens until schema validation: integer fields must not silently round fractional decimals.
class Numeric {
  readonly raw: string;
  constructor(raw: string) { this.raw = raw; }
  integer(): number {
    const value: number = Number(this.raw);
    if (!Number.isInteger(value) || value < -2147483648 || value > 2147483647)
      invalid();
    const parts: string[] = this.raw.toLowerCase().split('e');
    const dot: number = parts[0].indexOf('.');
    const digits: string = parts[0].replace(/[-.]/g, '');
    const fractional: number = (dot < 0 ? 0 : parts[0].length - dot - 1) - Number(parts[1] ?? '0');
    if (fractional > 0 && /[1-9]/.test(digits.slice(-fractional)))
      invalid();
    return value;
  }
}
class Fields extends Map<string, JsonValue> {
}
type JsonValue = Fields | JsonValue[] | Numeric | string | boolean | null;
class JsonReader {
  private pos: number = 0;
  private readonly src: string;
  constructor(src: string) { this.src = src; }
  private space(): void {
    while (this.pos < this.src.length && ' \r\t\n'.includes(this.src.charAt(this.pos)))
      this.pos++;
  }
  private take(ch: string): boolean {
    this.space();
    if (this.src.charAt(this.pos) !== ch)
      return false;
    this.pos++;
    return true;
  }
  private str(): string {
    const start: number = this.pos;
    if (this.src.charAt(this.pos++) !== '"')
      invalid(KbmImportErrorCode.INVALID_JSON);
    while (this.pos < this.src.length) {
      const c: string = this.src.charAt(this.pos++);
      if (c === '\\') {
        this.pos++;
        continue;
      }
      if (c === '"') {
        let s: string;
        try {
          s = JSON.parse(this.src.slice(start, this.pos)) as string;
        }
        catch {
          return invalid(KbmImportErrorCode.INVALID_JSON);
        }
        if (/[\ud800-\udfff]/u.test(s))
          invalid(KbmImportErrorCode.INVALID_JSON);
        return s;
      }
    }
    return invalid(KbmImportErrorCode.INVALID_JSON);
  }
  private value(depth: number): JsonValue {
    if (depth > 16)
      invalid(KbmImportErrorCode.INVALID_JSON);
    if (this.take('{')) {
      const m = new Fields();
      if (this.take('}'))
        return m;
      do {
        this.space();
        const k: string = this.str();
        if (m.has(k) || !this.take(':'))
          invalid(KbmImportErrorCode.INVALID_JSON);
        m.set(k, this.value(depth + 1));
      } while (this.take(','));
      if (!this.take('}'))
        invalid(KbmImportErrorCode.INVALID_JSON);
      return m;
    }
    if (this.take('[')) {
      const a: JsonValue[] = [];
      if (this.take(']'))
        return a;
      do {
        a.push(this.value(depth + 1));
      } while (this.take(','));
      if (!this.take(']'))
        invalid(KbmImportErrorCode.INVALID_JSON);
      return a;
    }
    if (this.src.charAt(this.pos) === '"')
      return this.str();
    const scalar: RegExp = /true|false|null|NaN|-?Infinity|-?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?/y;
    scalar.lastIndex = this.pos;
    const match = scalar.exec(this.src);
    if (match === null)
      return invalid(KbmImportErrorCode.INVALID_JSON);
    const raw: string = match[0];
    this.pos = scalar.lastIndex;
    switch (raw) {
      case 'true': return true;
      case 'false': return false;
      case 'null': return null;
    }
    if (!Number.isFinite(Math.fround(Number(raw))))
      invalid(KbmImportErrorCode.INVALID_NUMBER);
    return new Numeric(raw);
  }
  read(): JsonValue {
    const value = this.value(0);
    this.space();
    if (this.pos !== this.src.length)
      invalid(KbmImportErrorCode.INVALID_JSON);
    return value;
  }
}
function fields(v: JsonValue | undefined, allowed: string[]): Fields {
  if (!(v instanceof Fields))
    return invalid();
  for (const k of v.keys())
    if (!allowed.includes(k))
      invalid();
  return v;
}
function array(v: JsonValue | undefined): JsonValue[] { return Array.isArray(v) ? v : invalid(); }
function str(v: JsonValue | undefined): string { return typeof v === 'string' ? v : invalid(); }
function num(v: JsonValue | undefined): number { return v instanceof Numeric ? Number(wireFloat(Number(v.raw))) : invalid(); }
function int(v: JsonValue | undefined): number { return v instanceof Numeric ? v.integer() : invalid(); }
const PROFILE_FIELDS: string[] = ['v', 'id', 'builtin', 'name', 'cameraMode', 'sensitivity', 'opacity', 'layouts', 'blankTapMode', 'gyroMode', 'gyroSensitivity', 'hapticLevel'];
function decodeBinding(v: JsonValue | undefined): KbmBinding | null {
  if (v === undefined || v === null)
    return null;
  const f = fields(v, ['keyIds', 'mouseAction', 'label']);
  const mouse = f.get('mouseAction');
  const action = mouse === null || mouse === undefined ? null : kbmMouseActionFromWire(str(mouse)) ?? invalid();
  const keys: string[] = [];
  if (f.has('keyIds')) {
    const a = f.get('keyIds'), withMouse = action !== null;
    if (!Array.isArray(a) || a.length > KBM_MAX_COMBO_KEYS - (withMouse ? 1 : 0) || (!withMouse && a.length === 0))
      return invalid(KbmImportErrorCode.INVALID_KEY_BINDING);
    for (const k of a) {
      if (typeof k !== 'string' || keys.includes(k) || !(withMouse ? KbmKeyCatalog.isModifierId(k) : KbmKeyCatalog.isValidKeyId(k)))
        return invalid(KbmImportErrorCode.INVALID_KEY_BINDING);
      keys.push(k);
    }
  }
  else if (action === null)
    return invalid(KbmImportErrorCode.INVALID_KEY_BINDING);
  return new KbmBinding({ keyIds: KbmKeyCatalog.normalizeComboKeyIds(keys, action !== null), mouseAction: action,
    label: f.has('label') ? clean(str(f.get('label')), KBM_MAX_LABEL_LEN) : '' });
}
function controls(v: JsonValue | undefined): KbmControl[] {
  const a = array(v), ids = new Set<string>();
  if (a.length > KBM_MAX_CONTROLS)
    invalid(KbmImportErrorCode.TOO_MANY_CONTROLS);
  return a.map((item: JsonValue): KbmControl => {
    const f = fields(item, ['id', 'type', 'x', 'y', 'scale', 'triggerMode', 'stickMode', 'binding', 'sectors', 'turboRateHz', 'haptic']);
    const id = str(f.get('id'));
    if (!id.trim() || /[\u0000-\u001f\u007f-\u009f]/.test(id) || ids.has(id))
      invalid();
    ids.add(id);
    const type = kbmControlTypeFromWire(str(f.get('type'))) ?? invalid();
    const binding = decodeBinding(f.get('binding'));
    if (type === KbmControlType.KEY && !f.has('binding'))
      invalid();
    const slots: JsonValue[] = f.has('sectors') ? array(f.get('sectors')) : [];
    if (slots.length && type !== KbmControlType.WHEEL)
      invalid();
    const indices = new Set<number>();
    const sectors = slots.map((slot: JsonValue): KbmWheelSector => {
      const s = fields(slot, ['index', 'binding']), i = int(s.get('index'));
      if (i < 0 || i > 5 || indices.has(i))
        invalid();
      indices.add(i);
      return new KbmWheelSector(i, decodeBinding(s.get('binding')));
    });
    const c = new KbmControl({ id, type, binding, sectors, x: num(f.get('x')), y: num(f.get('y')),
      scale: f.has('scale') ? num(f.get('scale')) : 1,
      triggerMode: f.has('triggerMode') ? kbmTriggerModeFromWire(str(f.get('triggerMode'))) ?? invalid() : KbmTriggerMode.HOLD,
      stickMode: f.has('stickMode') ? kbmStickModeFromWire(str(f.get('stickMode'))) ?? invalid() : KbmStickMode.FIXED,
      turboRateHz: f.has('turboRateHz') ? int(f.get('turboRateHz')) : KBM_DEFAULT_TURBO_RATE_HZ,
      haptic: f.has('haptic') ? kbmControlHapticFromWire(str(f.get('haptic'))) ?? invalid() : KbmControlHaptic.MEDIUM });
    return type === KbmControlType.WHEEL ? c.copy({ sectors: c.normalizedSectors() }) : c;
  });
}
function decodeProfile(f: Fields, fallback: string = ''): KbmProfile {
  if (int(f.get('v')) !== KBM_SCHEMA_VERSION)
    invalid(KbmImportErrorCode.UNSUPPORTED_VERSION);
  const l = fields(f.get('layouts'), ['landscape', 'portrait']);
  return new KbmProfile({ id: '', builtin: false, name: clean(str(f.get('name')), KBM_MAX_PROFILE_NAME_LEN) || fallback,
    cameraMode: kbmCameraModeFromWire(str(f.get('cameraMode'))) ?? invalid(),
    sensitivity: num(f.get('sensitivity')), opacity: num(f.get('opacity')),
    blankTapMode: f.has('blankTapMode') ? kbmBlankTapModeFromWire(str(f.get('blankTapMode'))) ?? invalid() : KbmBlankTapMode.OFF,
    gyroMode: f.has('gyroMode') ? kbmGyroModeFromWire(str(f.get('gyroMode'))) ?? invalid() : KbmGyroMode.OFF,
    gyroSensitivity: f.has('gyroSensitivity') ? num(f.get('gyroSensitivity')) : KBM_DEFAULT_GYRO_SENSITIVITY,
    layouts: new KbmLayouts({ landscape: controls(l.get('landscape')), portrait: controls(l.get('portrait')) }) }).clamped();
}
interface WireBinding {
  keyIds?: string[];
  mouseAction?: string;
  label: string;
}
function wireBinding(b: KbmBinding | null): WireBinding | null {
  if (b === null)
    return null;
  const w: WireBinding = { label: clean(b.label, KBM_MAX_LABEL_LEN) };
  if (b.mouseAction !== null) {
    w.mouseAction = b.mouseAction;
    if (b.keyIds.length > KBM_MAX_COMBO_KEYS - 1 || !b.keyIds.every((k: string): boolean => KbmKeyCatalog.isModifierId(k)))
      invalid();
  }
  if (b.mouseAction === null || b.keyIds.length)
    w.keyIds = KbmKeyCatalog.normalizeComboKeyIds(b.keyIds, b.mouseAction !== null);
  return w;
}
// Match Android Float.toString for bounded v2 tuning/coordinates. In particular 1.0, not 1:
// expanded defaults count toward the same 32 KiB export limit on both clients.
function wireFloat(n: number): string {
  const f: number = Math.fround(n);
  if (!Number.isFinite(f))
    invalid(KbmImportErrorCode.INVALID_NUMBER);
  if (f === 0)
    return 1 / f < 0 ? '-0.0' : '0.0';
  let digits: number = 1;
  while (digits < 9 && Math.fround(Number(f.toPrecision(digits))) !== f)
    digits++;
  const shortest: number = Number(f.toPrecision(digits));
  if (Math.abs(shortest) < 0.001 || Math.abs(shortest) >= 10000000) {
    const exp: string[] = shortest.toExponential().split('e');
    return (exp[0].includes('.') ? exp[0] : exp[0] + '.0') + 'E' + Number(exp[1]);
  }
  return Number.isInteger(shortest) ? String(shortest) + '.0' : String(shortest);
}
function wireControl(c: KbmControl): string {
  let raw: string = '{"id":' + JSON.stringify(c.id) + ',"type":' + JSON.stringify(c.type) + ',"x":' + wireFloat(c.x) + ',"y":' + wireFloat(c.y) +
    ',"scale":' + wireFloat(c.scale) + ',"triggerMode":' + JSON.stringify(c.triggerMode) + ',"stickMode":' + JSON.stringify(c.stickMode);
  if (c.type === KbmControlType.KEY || c.binding !== null)
    raw += ',"binding":' + JSON.stringify(wireBinding(c.binding));
  if ((c.type === KbmControlType.KEY || c.type === KbmControlType.FIRE_AIM) &&
    (c.triggerMode === KbmTriggerMode.TURBO || c.turboRateHz !== KBM_DEFAULT_TURBO_RATE_HZ))
    raw += ',"turboRateHz":' + Math.min(KBM_MAX_TURBO_RATE_HZ, Math.max(KBM_MIN_TURBO_RATE_HZ, c.turboRateHz));
  if (c.type === KbmControlType.WHEEL)
    raw += ',"sectors":[' + c.normalizedSectors().map((s: KbmWheelSector): string => '{"index":' + s.index + ',"binding":' + JSON.stringify(wireBinding(s.binding)) + '}').join(',') + ']';
  return raw + ',"haptic":' + JSON.stringify(c.haptic) + '}';
}
function wire(p: KbmProfile, includeId: boolean = false): string {
  return '{"v":' + KBM_SCHEMA_VERSION + ',"name":' + JSON.stringify(clean(p.name, KBM_MAX_PROFILE_NAME_LEN)) +
    ',"cameraMode":' + JSON.stringify(p.cameraMode) + ',"sensitivity":' + wireFloat(p.sensitivity) + ',"opacity":' + wireFloat(p.opacity) +
    ',"blankTapMode":' + JSON.stringify(p.blankTapMode) + ',"gyroMode":' + JSON.stringify(p.gyroMode) + ',"gyroSensitivity":' + wireFloat(p.gyroSensitivity) +
    ',"layouts":{"landscape":[' + p.layouts.landscape.map(wireControl).join(',') + '],"portrait":[' + p.layouts.portrait.map(wireControl).join(',') + ']}' +
    (includeId ? ',"id":' + JSON.stringify(p.id) : '') + '}';
}
export class VirtualKbmCodec {
  static encodeShareCode(p: KbmProfile): string {
    const raw: string = wire(p);
    shareSize(raw);
    return raw;
  }
  static decodeShareCode(raw: string, idGenerator: () => string = uuid): KbmImportResult {
    try {
      shareSize(raw);
      const profile = decodeProfile(fields(new JsonReader(raw).read(), PROFILE_FIELDS), 'Imported');
      VirtualKbmCodec.encodeShareCode(profile);
      return { ok: true, profile: profile.copy({ id: newId(idGenerator()) }) };
    }
    catch (e) {
      if (e instanceof Invalid)
        return { ok: false, code: e.code };
      throw e as Error;
    }
  }
  static encodeCustomProfiles(ps: KbmProfile[]): string {
    const ids = new Set<string>(KBM_BUILTIN_IDS);
    return '[' + ps.map((p: KbmProfile): string => {
      if (p.builtin || !p.id.trim() || ids.has(p.id))
        invalid();
      ids.add(p.id);
      return wire(p, true);
    }).join(',') + ']';
  }
  static decodeCustomProfiles(raw: string, recoverIdConflicts: boolean = false): KbmProfile[] {
    const ids = new Set<string>(KBM_BUILTIN_IDS), out: KbmProfile[] = [];
    for (const item of array(new JsonReader(raw).read())) {
      let p: KbmProfile;
      try {
        const f = fields(item, PROFILE_FIELDS), id = str(f.get('id'));
        if (!id.trim())
          continue;
        p = decodeProfile(f).copy({ id });
      }
      catch (e) {
        if (e instanceof Invalid)
          continue;
        throw e as Error;
      }
      if (ids.has(p.id)) {
        if (recoverIdConflicts)
          continue;
        invalid();
      }
      ids.add(p.id);
      out.push(p);
    }
    return out;
  }
}
function key(id: string, x: number, y: number, triggerMode: KbmTriggerMode = KbmTriggerMode.HOLD): KbmControl {
  return new KbmControl({ id, type: KbmControlType.KEY, x, y, triggerMode, binding: new KbmBinding({ keyIds: id.split('+') }) });
}
function wheel(x: number, y: number, keys: string[]): KbmControl {
  return new KbmControl({ id: 'wheel', type: KbmControlType.WHEEL, x, y, sectors: keys.map((k: string, i: number): KbmWheelSector => new KbmWheelSector(i, new KbmBinding({ keyIds: k.split('+') }))) });
}
function fps(p: boolean): KbmControl[] {
  return [
    new KbmControl({ id: 'wasd', type: KbmControlType.STICK, x: p ? 23 : 15, y: 73, haptic: KbmControlHaptic.LIGHT }),
    new KbmControl({ id: 'fire', type: KbmControlType.FIRE_AIM, x: p ? 78 : 85, y: 67, scale: 1.35,
      binding: new KbmBinding({ mouseAction: KbmMouseAction.LMB }), haptic: KbmControlHaptic.STRONG }),
    new KbmControl({ id: 'aim', type: KbmControlType.KEY, x: p ? 87 : 91, y: p ? 50 : 39, binding: new KbmBinding({ mouseAction: KbmMouseAction.RMB }) }),
    key('Space', p ? 81 : 74, 86), key('Ctrl', p ? 60 : 65, 86), key('R', p ? 62 : 74, p ? 52 : 56), key('Shift', 15, p ? 52 : 41, KbmTriggerMode.TOGGLE),
    wheel(p ? 24 : 29, p ? 36 : 47, ['1', '2', '3', '4', '5', '6'])
  ];
}
function mmo(p: boolean): KbmControl[] {
  return [
    new KbmControl({ id: 'wasd', type: KbmControlType.STICK, x: p ? 23 : 15, y: 75, stickMode: KbmStickMode.FREE, haptic: KbmControlHaptic.LIGHT }),
    new KbmControl({ id: 'look', type: KbmControlType.LOOK_ORB, x: p ? 80 : 88, y: 74, haptic: KbmControlHaptic.LIGHT }),
    key('1', p ? 54 : 68, 81), key('2', p ? 51 : 70, 68), key('3', p ? 59 : 76, 56), key('4', p ? 77 : 84, p ? 51 : 45), key('F', p ? 87 : 93, p ? 40 : 42),
    key('Space', p ? 79 : 77, p ? 89 : 84), key('Z', 14, p ? 52 : 42, KbmTriggerMode.TOGGLE), wheel(p ? 25 : 29, p ? 36 : 47, ['5', '6', '7', '8', 'Q', 'E'])
  ];
}
export class VirtualKbmTemplates {
  static defaultProfile(): KbmProfile {
    return new KbmProfile({ id: KBM_DEFAULT_PROFILE_ID, name: 'FPS', builtin: true, cameraMode: KbmCameraMode.FPS_LOOK,
      layouts: new KbmLayouts({ landscape: fps(false), portrait: fps(true) }) });
  }
  static builtinProfiles(): KbmProfile[] {
    return [VirtualKbmTemplates.defaultProfile(), new KbmProfile({ id: KBM_BUILTIN_MMO_ID, name: 'MMO', builtin: true, cameraMode: KbmCameraMode.PASSTHROUGH,
        layouts: new KbmLayouts({ landscape: mmo(false), portrait: mmo(true) }) })];
  }
  static forkFrom(source: KbmProfile, customSuffix: string, idGenerator: () => string = uuid): KbmProfile {
    const suffix: string = customSuffix.replace(/[\u0000-\u001f\u007f-\u009f]/g, '').slice(0, KBM_MAX_PROFILE_NAME_LEN);
    return source.copy({ id: newId(idGenerator(), source.id), builtin: false,
      name: clean(clean(source.name, KBM_MAX_PROFILE_NAME_LEN - suffix.length) + suffix, KBM_MAX_PROFILE_NAME_LEN) });
  }
}
// The adapter stages related writes together (for ArkData, persist the batch with one flush).
export type PreferenceValue = string | number | boolean;
export interface KeyValueStore {
  get(key: string): PreferenceValue | undefined;
  put(values: ReadonlyMap<string, PreferenceValue>): void;
}
interface DeletedProfile {
  profile: KbmProfile;
  index: number;
  selected: boolean;
  at: number;
}
function fraction(v: number): number { return Math.max(0, Math.min(1, v)); }
export class VirtualKbmStore {
  private readonly templates: Map<string, KbmProfile> = new Map<string, KbmProfile>();
  private customs: KbmProfile[] = [];
  private selectedId: string;
  private pills: KbmPillPositions;
  private deleted: DeletedProfile | null = null;
  private acknowledged: boolean;
  get riskNoticeAcknowledged(): boolean { return this.acknowledged; }
  private readonly prefs: KeyValueStore | undefined;
  private readonly idGenerator: () => string;
  constructor(prefs?: KeyValueStore, idGenerator: () => string = uuid) {
    this.prefs = prefs;
    this.idGenerator = idGenerator;
    for (const p of VirtualKbmTemplates.builtinProfiles()) {
      const id: string = p.id;
      this.templates.set(id, p.copy({
        cameraMode: kbmCameraModeFromWire(this.string(id + '.cameraMode')) ?? p.cameraMode,
        sensitivity: this.number(id + '.sensitivity') ?? p.sensitivity, opacity: this.number(id + '.opacity') ?? p.opacity,
        blankTapMode: kbmBlankTapModeFromWire(this.string(id + '.blankTapMode')) ?? p.blankTapMode,
        gyroMode: kbmGyroModeFromWire(this.string(id + '.gyroMode')) ?? p.gyroMode,
        gyroSensitivity: this.number(id + '.gyroSensitivity') ?? p.gyroSensitivity
      }).clamped());
    }
    const raw: string | undefined = this.string('custom_v2');
    if (raw !== undefined) {
      try {
        this.customs = VirtualKbmCodec.decodeCustomProfiles(raw, true);
      }
      catch (e) {
        if (!(e instanceof Invalid))
          throw e as Error;
      }
    }
    const id = this.string('selected');
    this.selectedId = id !== undefined && (this.templates.has(id) || this.customs.some((c: KbmProfile): boolean => c.id === id))
      ? id : KBM_DEFAULT_PROFILE_ID;
    this.pills = new KbmPillPositions({ landscape: this.readPill('pill.land'), portrait: this.readPill('pill.port') });
    this.acknowledged = prefs?.get('risk_notice_acknowledged') === true;
  }
  private string(key: string): string | undefined {
    const v = this.prefs?.get(key);
    return typeof v === 'string' ? v : undefined;
  }
  private number(key: string): number | undefined {
    const v = this.prefs?.get(key);
    return typeof v === 'number' ? v : undefined;
  }
  private readPill(prefix: string): KbmPillPos | null {
    const x = this.number(prefix + '.x'), y = this.number(prefix + '.y');
    return x !== undefined && y !== undefined && Number.isFinite(x) && Number.isFinite(y) ? { x: fraction(x), y: fraction(y) } : null;
  }
  private getProfile(id: string): KbmProfile {
    const p = this.templates.get(id) ?? this.customs.find((v: KbmProfile): boolean => v.id === id);
    if (p === undefined)
      throw new Error('No such profile: ' + id);
    return p;
  }
  get profiles(): KbmProfile[] { return Array.from(this.templates.values()).concat(this.customs); }
  get currentProfile(): KbmProfile { return this.getProfile(this.selectedId); }
  private save(): void {
    this.prefs?.put(new Map<string, PreferenceValue>([['custom_v2', VirtualKbmCodec.encodeCustomProfiles(this.customs)], ['selected', this.selectedId]]));
  }
  private put(p: KbmProfile, select: boolean): KbmProfile {
    const i: number = this.customs.findIndex((v: KbmProfile): boolean => v.id === p.id);
    if (i < 0)
      this.customs.push(p);
    else
      this.customs[i] = p;
    if (select)
      this.selectedId = p.id;
    this.save();
    return p;
  }
  acknowledgeRiskNotice(): void {
    this.acknowledged = true;
    this.prefs?.put(new Map<string, PreferenceValue>([['risk_notice_acknowledged', true]]));
  }
  pillPositions(): KbmPillPositions { return this.pills; }
  savePillPos(portrait: boolean, pos: KbmPillPos): KbmPillPositions {
    const prefix: string = portrait ? 'pill.port' : 'pill.land';
    const value: KbmPillPos = { x: Number.isFinite(pos.x) ? fraction(pos.x) : .5, y: Number.isFinite(pos.y) ? fraction(pos.y) : .5 };
    this.pills = this.pills.withOrientation(portrait, value);
    this.prefs?.put(new Map<string, PreferenceValue>([[prefix + '.x', value.x], [prefix + '.y', value.y]]));
    return this.pills;
  }
  select(id: string): KbmProfile {
    const p = this.getProfile(id);
    this.selectedId = id;
    this.prefs?.put(new Map<string, PreferenceValue>([['selected', id]]));
    return p;
  }
  create(name: string): KbmProfile {
    return this.put(new KbmProfile({ id: newId(this.idGenerator()), name: clean(name, KBM_MAX_PROFILE_NAME_LEN), builtin: false,
      cameraMode: KbmCameraMode.PASSTHROUGH }), true);
  }
  duplicate(id: string, customSuffix: string): KbmProfile {
    return this.put(VirtualKbmTemplates.forkFrom(this.getProfile(id), customSuffix, this.idGenerator), true);
  }
  importShareCode(raw: string): KbmImportResult {
    const r = VirtualKbmCodec.decodeShareCode(raw, this.idGenerator);
    if (r.ok)
      this.put(r.profile, true);
    return r;
  }
  rename(id: string, name: string): KbmProfile {
    if (this.templates.has(id))
      throw new Error('Cannot rename a template');
    return this.put(this.getProfile(id).copy({ name: clean(name, KBM_MAX_PROFILE_NAME_LEN) }), false);
  }
  updateLayout(id: string, portrait: boolean, controls: KbmControl[], customSuffix: string): KbmProfile {
    if (controls.length > KBM_MAX_CONTROLS)
      invalid(KbmImportErrorCode.TOO_MANY_CONTROLS);
    const p = this.getProfile(id), target = p.builtin ? VirtualKbmTemplates.forkFrom(p, customSuffix, this.idGenerator) : p;
    return this.put(target.copy({ layouts: target.layouts.withOrientation(portrait, controls) }).clamped(), true);
  }
  updateSettings(id: string, cameraMode: KbmCameraMode, sensitivity: number, opacity: number, blankTapMode?: KbmBlankTapMode, gyroMode?: KbmGyroMode, gyroSensitivity?: number): KbmProfile {
    const p = this.getProfile(id).copy({ cameraMode, sensitivity, opacity, blankTapMode, gyroMode, gyroSensitivity }).clamped();
    if (!p.builtin)
      return this.put(p, false);
    this.templates.set(id, p);
    this.prefs?.put(new Map<string, PreferenceValue>([[id + '.cameraMode', p.cameraMode], [id + '.sensitivity', p.sensitivity],
      [id + '.opacity', p.opacity], [id + '.blankTapMode', p.blankTapMode], [id + '.gyroMode', p.gyroMode], [id + '.gyroSensitivity', p.gyroSensitivity]]));
    return p;
  }
  updateBlankTapMode(mode: KbmBlankTapMode): KbmProfile {
    const p = this.currentProfile;
    return this.updateSettings(p.id, p.cameraMode, p.sensitivity, p.opacity, mode);
  }
  updateGyro(mode: KbmGyroMode, sensitivity: number): KbmProfile {
    const p = this.currentProfile;
    return this.updateSettings(p.id, p.cameraMode, p.sensitivity, p.opacity, p.blankTapMode, mode, sensitivity);
  }
  // Both timestamps come from the caller's monotonic clock; wall-clock adjustments cannot extend undo.
  delete(id: string, nowMs: number): boolean {
    const i = this.customs.findIndex((p: KbmProfile): boolean => p.id === id);
    if (i < 0)
      return false;
    const selected: boolean = id === this.selectedId;
    this.deleted = { profile: this.customs.splice(i, 1)[0], index: i, selected, at: nowMs };
    if (selected)
      this.selectedId = KBM_DEFAULT_PROFILE_ID;
    this.save();
    return true;
  }
  undoDelete(nowMs: number): boolean {
    const last = this.deleted;
    this.deleted = null;
    if (last === null || nowMs - last.at < 0 || nowMs - last.at >= 3000)
      return false;
    this.customs.splice(Math.min(last.index, this.customs.length), 0, last.profile);
    if (last.selected && this.selectedId === KBM_DEFAULT_PROFILE_ID)
      this.selectedId = last.profile.id;
    this.save();
    return true;
  }
}