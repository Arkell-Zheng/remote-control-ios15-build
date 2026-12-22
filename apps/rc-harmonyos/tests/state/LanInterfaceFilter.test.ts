import { test } from 'node:test';
import assert from 'node:assert/strict';
import { isActiveLan, isLanInterfaceName } from '../../entry/src/main/ets/v2/state/LanInterfaceFilter';

test('state/LanInterfaceFilterTest.rejectsVpnEvenOnLanNamedInterfaces', () => {
  assert.equal(isActiveLan('wlan0', false, false), true);
  assert.equal(isActiveLan('wlan0', true, false), false);
  assert.equal(isActiveLan('tun0', false, false), false);
  assert.equal(isActiveLan('eth0', false, true), false);
  assert.equal(isActiveLan(null, false, false), false);
});

test('state/LanInterfaceFilterTest.acceptsWifiHotspotAndUsbTetherInterfaces', () => {
  for (const name of ['wlan0', 'wlan1', 'ap0', 'swlan0', 'softap0', 'rndis0', 'ncm0', 'eth0', 'bt-pan']) {
    assert.equal(isLanInterfaceName(name), true, name);
  }
});

test('state/LanInterfaceFilterTest.rejectsCellularVpnAndLoopbackInterfaces', () => {
  for (const name of ['', 'lo', 'rmnet_data0', 'r_rmnet_data1', 'ccmni0', 'tun0', 'wg0', 'tailscale0',
    'clat4', 'v4-rmnet_data0', 'dummy0', 'ims0', 'TUN0', 'LO']) {
    assert.equal(isLanInterfaceName(name), false, name);
  }
});
