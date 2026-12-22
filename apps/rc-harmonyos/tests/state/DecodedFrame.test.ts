import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import { RcUiState, SessionPhase, StreamMeta } from '../../entry/src/main/ets/v2/model/Models';
import { withDecodedFrame } from '../../entry/src/main/ets/v2/state/NativeEventMap';

describe('DecodedFrame', () => {
  it('delayedFirstFrameCannotReplaceANewSessionsSize', () => {
    const waiting: RcUiState = new RcUiState({
      sessionPhase: SessionPhase.Connected,
      hasFirstFrame: false,
      streamMeta: new StreamMeta({ width: 1920, height: 1080 }),
    });

    const delayed = (state: RcUiState): RcUiState =>
      withDecodedFrame(state, 2, 1, 1920, 1080);

    // Delayed frame from old session token 1 must be ignored with exact identity preservation.
    assert.strictEqual(delayed(waiting), waiting);

    // Frame from active session token 2 updates first-frame flag and stream dimensions.
    const live: RcUiState = withDecodedFrame(waiting, 2, 2, 720, 1280);
    assert.strictEqual(live.hasFirstFrame, true);
    assert.strictEqual(live.streamMeta.width, 720);
    assert.strictEqual(live.streamMeta.height, 1280);

    // A stale token 1 callback arriving after token 2 is live must still return exact `live`.
    assert.strictEqual(delayed(live), live);
  });
});
