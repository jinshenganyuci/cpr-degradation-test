// Run with Node 24: node --test frontend/tests/runFeedback.test.mjs
import test from 'node:test'
import assert from 'node:assert/strict'
import { accuracy, questionResults, batchSummary, questionOutcome, newRunId, recordOutcome } from '../src/runFeedback.ts'

test('use the native implementation when possible', () => {
  assert.equal(newRunId({ randomUUID: () => 'native' }), 'native')
})

test('a browser without randomUUID can still create independent run IDs for ten accounts', () => {
  const source = { getRandomValues: bytes => globalThis.crypto.getRandomValues(bytes) }
  const ids = new Set(Array.from({ length: 10 }, () => newRunId(source)))
  assert.equal(ids.size, 10)
  for (const id of ids) assert.match(id, /^[a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}$/)
  assert.throws(() => newRunId({}), /HTTPS/)
})

test('only this run and all its requested attempts count; a wrong answer is a completed attempt', () => {
  const rows = [
    { run_id: 'old.0', status: 'failed', error: 'old failure' },
    { run_id: 'current.0', status: 'completed', ok: false },
  ]
  assert.equal(questionOutcome(rows, 'current', 1).kind, 'done')
  assert.equal(questionOutcome(rows, 'current', 2).kind, 'unknown')
  assert.equal(questionOutcome(rows, 'other', 1).kind, 'unknown')
  rows.push({ run_id: 'current.1', status: 'failed', error: 'timeout' })
  assert.deepEqual(questionOutcome(rows, 'current', 2), { kind: 'failed', reason: 'timeout' })
})

test('completed wrong answers are distinct from request failures', () => {
  assert.equal(recordOutcome({ status: 'completed', ok: false }).kind, 'done')
  assert.equal(recordOutcome({ status: 'failed', error: 'timeout' }).kind, 'failed')
  assert.equal(recordOutcome(undefined).kind, 'unknown')
})

test('a stopped, empty, failed, unconfirmed or skipped batch cannot produce a success banner', () => {
  const done = { kind: 'done' }
  const failed = { kind: 'failed', reason: 'timeout' }
  const summary = (outcomes, remaining = 0) => batchSummary('测试', outcomes, remaining)
  for (const items of [[], [failed], [{kind:'skipped'}], [done, {kind:'unknown'}]]) {
    assert.equal(summary(items).ok, false)
  }
  assert.equal(summary([done], 2).ok, false)
  assert.equal(summary([done, done]).ok, true)
  assert.match(summary([{kind:'queued'}]).text, /加入后台队列 1/)
  const mixed = summary([done, failed, {kind:'skipped'}])
  assert.equal(mixed.ok, false)
  assert.match(mixed.text, /已取得结果 1，请求失败 1，已跳过 1。timeout/)
})

test('Tibo and candy have independent marks and scores even when run IDs match', () => {
  const record = { run_id: 'a.0', status: 'completed', model: 'm', effort: 'low', ok: true }
  const account = { state: { results: [record] }, audios: [record] }
  assert.deepEqual(questionResults(account, 'tibo'), [])
  account.tibo_results = [{ ...record, ok: false }, { ...record, effort: 'high' },
    { ...record, skipped: true }, { ...record, status: 'failed', error: 'timeout' },
    { ...record, model: 'm2' }, { ...record, run_id: 'a.1' }]
  assert.deepEqual(accuracy(questionResults(account, 'tibo'), 'm', 'low'),
    { correct: 1, total: 2, label: '50%' })
  assert.deepEqual(accuracy(questionResults(account, 'candy'), 'm', 'low'),
    { correct: 1, total: 1, label: '100%' })
  assert.equal(accuracy(account.tibo_results, 'm', 'medium').label, '—')
})
