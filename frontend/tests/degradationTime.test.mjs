import test from 'node:test'
import assert from 'node:assert/strict'
import { activeSignOut, degradationDuration, degradationStart } from '../src/degradationTime.ts'

const prior = { time: '2026-12-29T15:59:54.123456789+00:00', outcome: 'disabled', sign_out: 'requested' }
const current = { ...prior, sign_out_requested_at: '2026-12-29T16:00:09.321Z' }
const start = Date.parse(current.sign_out_requested_at)

test('use the sign-out acknowledgement time, or the original time for old data, in Beijing', () => {
  assert.deepEqual(degradationStart(current), { ms: start, date: '2026/12/30 00:00:09', legacy: false })
  assert.deepEqual(degradationStart(prior), {
    ms: start - 15198, date: '2026/12/29 23:59:54', legacy: true,
  })
  assert.equal(degradationStart({ ...prior, time: '2026-12-30T00:00:09.321+08:00' }).ms, start)
})

test('the badge requires both successful actions and an active disable record', () => {
  for (const sign_out of [undefined, 'pending', 'skipped', 'list_failed', 'unconfirmed', 'rejected', 'reauthorize', 'unsupported']) {
    assert.equal(degradationStart({ ...current, sign_out }), null)
  }
  for (const outcome of ['skipped', 'unconfirmed', 'rejected', undefined]) {
    assert.equal(degradationStart({ ...current, outcome }), null)
  }
  for (const sign_out_requested_at of ['', 'bad data', '2026-12-29', 0]) {
    assert.equal(degradationStart({ ...current, sign_out_requested_at }), null)
  }
  assert.equal(degradationStart({ ...prior, time: undefined }), null)
  const account = { enabled: false, state: { last_disable: current } }
  assert.equal(activeSignOut(account), current)
  assert.equal(activeSignOut({ ...account, enabled: true }), null)
  const ended = { ...current, ended_at: '2026-12-29T18:01:09Z' }
  assert.equal(activeSignOut({ enabled:false, state:{last_disable:ended} }), null)
  assert.equal(degradationStart(ended), null)
  assert.equal(activeSignOut({ enabled:false, state:{} }), null)
})

test('elapsed time uses complete minutes and never resets at midnight or after a day', () => {
  const hour = 3600000
  for (const [ms, text] of [
    [0, '<1m'], [59999, '<1m'], [60000, '1m'], [35 * 60000, '35m'],
    [hour - 1, '59m'], [hour, '1h'], [5 * hour + 12 * 60000, '5h 12m'],
    [24 * hour - 1, '23h 59m'], [24 * hour, '24h'], [36 * hour, '36h'],
    [36 * hour + 60000, '36h 1m'], [1024 * hour + 60000, '1024h 1m'],
  ]) assert.equal(degradationDuration(start, start + ms).label, '已降智 ' + text)
  assert.equal(degradationDuration(start, start + 36 * hour + 245999).full, '36 小时 4 分 5 秒')
  assert.equal(degradationDuration(start, start - 1), null)
  assert.equal(degradationDuration(NaN, start), null)
})
