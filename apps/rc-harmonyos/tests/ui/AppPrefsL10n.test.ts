import test from 'node:test';
import assert from 'node:assert/strict';
import {
  AppLanguage,
  MonitorInfo,
  ThemeMode,
  appLanguageFromPref,
  themeModeFromPref,
} from '../../entry/src/main/ets/v2/model/Models.ts';
import {
  EnRcStrings,
  ZhRcStrings,
  kbmShareError,
  resolveAppLanguage,
  resolveRcStrings,
  stringsFor,
  virtualMonitorOrdinal,
} from '../../entry/src/main/ets/v2/ui/AppStrings.ts';
import { KbmImportErrorCode } from '../../entry/src/main/ets/v2/input/VirtualKbmModels.ts';

test('themeModeRoundTripsPrefs', () => {
  assert.equal(themeModeFromPref(null), ThemeMode.System);
  assert.equal(themeModeFromPref('unknown'), ThemeMode.System);
  assert.equal(themeModeFromPref(ThemeMode.Light), ThemeMode.Light);
  assert.equal(themeModeFromPref(ThemeMode.Dark), ThemeMode.Dark);
});

test('appLanguageRoundTripsPrefsAndResolves', () => {
  assert.equal(appLanguageFromPref(null), AppLanguage.System);
  assert.equal(appLanguageFromPref(AppLanguage.Zh), AppLanguage.Zh);
  assert.equal(appLanguageFromPref(AppLanguage.En), AppLanguage.En);

  assert.equal(resolveAppLanguage(AppLanguage.Zh, false), 'zh');
  assert.equal(resolveAppLanguage(AppLanguage.En, true), 'en');
  assert.equal(resolveAppLanguage(AppLanguage.System, true), 'zh');
  assert.equal(resolveAppLanguage(AppLanguage.System, false), 'en');

  assert.equal(stringsFor('zh').isEn, false);
  assert.equal(stringsFor('en').isEn, true);
  assert.equal(resolveRcStrings(AppLanguage.Zh).isEn, false);
  assert.equal(resolveRcStrings(AppLanguage.En).isEn, true);
});

test('localizedFormatHelpersProduceExpectedCopy', () => {
  assert.equal(ZhRcStrings.monitorTitle(0, true, false, 0), '主屏 1');
  assert.equal(ZhRcStrings.monitorTitle(1, false, false, 0), '屏幕 2');
  assert.equal(ZhRcStrings.monitorTitle(2, false, true, 1), '虚拟屏 1');
  assert.equal(EnRcStrings.monitorTitle(0, true, false, 0), 'Main 1');
  assert.equal(EnRcStrings.monitorTitle(1, false, false, 0), 'Display 2');
  assert.equal(EnRcStrings.monitorTitle(2, false, true, 1), 'Virtual 1');

  assert.equal(ZhRcStrings.countDevices(2), '2 台');
  assert.equal(EnRcStrings.countDevices(2), '2');

  assert.equal(
    EnRcStrings.localizeNativeMessage('连接码已识别，但中转握手失败：timeout'),
    'Connection code recognized, but relay handshake failed: timeout',
  );
  assert.equal(
    kbmShareError(EnRcStrings.kbmStrings, KbmImportErrorCode.TOO_LARGE),
    'Share code exceeds 32 KiB',
  );
  assert.equal(
    kbmShareError(ZhRcStrings.kbmStrings, KbmImportErrorCode.TOO_MANY_CONTROLS),
    '每个布局最多允许 24 个控件',
  );
});

test('virtualDisplayNumberingIsSequentialAmongVirtualMonitors', () => {
  const mk = (index: number, primary: boolean, isVirtual: boolean, slot: number): MonitorInfo =>
    new MonitorInfo({ index, primary, isVirtual, slot });

  // Single virtual display with high slot/index still shows 虚拟屏 1 / Virtual 1.
  const single = [mk(0, true, false, 0), mk(3, false, true, 5)];
  assert.equal(virtualMonitorOrdinal(single, 0), 0);
  assert.equal(virtualMonitorOrdinal(single, 1), 1);
  assert.equal(ZhRcStrings.monitorTitle(single[1].index, single[1].primary, single[1].isVirtual, virtualMonitorOrdinal(single, 1)), '虚拟屏 1');
  assert.equal(EnRcStrings.monitorTitle(single[1].index, single[1].primary, single[1].isVirtual, virtualMonitorOrdinal(single, 1)), 'Virtual 1');

  // After creating 1, 2, 3 and deleting 1, remaining slots 2 and 3 renumber to 1 and 2.
  const afterDeleteFirst = [
    mk(0, true, false, 0),
    mk(1, false, true, 2),
    mk(2, false, true, 3),
  ];
  assert.equal(ZhRcStrings.monitorTitle(afterDeleteFirst[0].index, afterDeleteFirst[0].primary, afterDeleteFirst[0].isVirtual, virtualMonitorOrdinal(afterDeleteFirst, 0)), '主屏 1');
  assert.equal(ZhRcStrings.monitorTitle(afterDeleteFirst[1].index, afterDeleteFirst[1].primary, afterDeleteFirst[1].isVirtual, virtualMonitorOrdinal(afterDeleteFirst, 1)), '虚拟屏 1');
  assert.equal(ZhRcStrings.monitorTitle(afterDeleteFirst[2].index, afterDeleteFirst[2].primary, afterDeleteFirst[2].isVirtual, virtualMonitorOrdinal(afterDeleteFirst, 2)), '虚拟屏 2');
  assert.equal(EnRcStrings.monitorTitle(afterDeleteFirst[1].index, afterDeleteFirst[1].primary, afterDeleteFirst[1].isVirtual, virtualMonitorOrdinal(afterDeleteFirst, 1)), 'Virtual 1');
  assert.equal(EnRcStrings.monitorTitle(afterDeleteFirst[2].index, afterDeleteFirst[2].primary, afterDeleteFirst[2].isVirtual, virtualMonitorOrdinal(afterDeleteFirst, 2)), 'Virtual 2');
});
