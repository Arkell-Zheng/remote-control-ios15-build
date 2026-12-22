import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import { vdisplaySpecValid } from '../../entry/src/main/ets/v2/model/Models.ts';

describe('model/VdisplaySpecTest', () => {
  it('model/VdisplaySpecTest.sizesTheHostRejectsAreRejectedHere', () => {
    assert.equal(vdisplaySpecValid(680, 1080, 60), false);
    assert.equal(vdisplaySpecValid(720, 1080, 60), false);
    assert.equal(vdisplaySpecValid(1280, 600, 60), false);
    assert.equal(vdisplaySpecValid(4096, 2160, 60), false);
    assert.equal(vdisplaySpecValid(1920, 1080, 59), false);
  });

  it('model/VdisplaySpecTest.eitherOrientationWorks', () => {
    assert.equal(vdisplaySpecValid(1080, 1280, 60), true);
    assert.equal(vdisplaySpecValid(1280, 720, 60), true);
    assert.equal(vdisplaySpecValid(720, 1280, 60), true);
    assert.equal(vdisplaySpecValid(1080, 2400, 120), true);
    assert.equal(vdisplaySpecValid(3840, 2160, 240), true);
  });
});
