import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import { SessionPhase, backLeavesAtOnce } from '../../entry/src/main/ets/v2/model/Models.ts';

describe('model/SessionPhaseTest', () => {
  it('model/SessionPhaseTest.backCancelsAWaitAtOnce', () => {
    assert.equal(backLeavesAtOnce(SessionPhase.Connecting), true);
    assert.equal(backLeavesAtOnce(SessionPhase.WaitingConsent), true);
    assert.equal(backLeavesAtOnce(SessionPhase.Error), true);
    assert.equal(backLeavesAtOnce(SessionPhase.Disconnected), true);
    assert.equal(backLeavesAtOnce(SessionPhase.Idle), true);
  });

  it('model/SessionPhaseTest.backAsksTwiceBeforeCuttingALiveSession', () => {
    assert.equal(backLeavesAtOnce(SessionPhase.Connected), false);
    assert.equal(backLeavesAtOnce(SessionPhase.Paused), false);
  });
});
