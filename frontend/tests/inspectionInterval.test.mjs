import test from 'node:test'
import assert from 'node:assert/strict'
import { defaultRule, inactiveReason, intervalTitle, parseMinutes, presets } from '../src/inspectionInterval.ts'

test('fixed minutes accept each preset, both boundaries and trimmed decimal digits', () => {
  assert.deepEqual(presets, [10, 15, 20, 30, 60])
  for (const n of [1, ...presets, 137, 1440]) assert.equal(parseMinutes(' ' + n + ' '), n)
  assert.equal(parseMinutes('020'), 20)
})

test('invalid inputs are never truncated, rounded or interpreted as restore', () => {
  for (const s of ['', '0', '1441', '-20', '+2', '1.1', '1e2', '30m', '0x10', '1 0', '1'.repeat(40)]) {
    assert.equal(parseMinutes(s), undefined)
  }
})

test('tooltip uses the saved Plus default unless this account has an override', () => {
  const plus = {plan_type:' Plus ', state:{}}
  assert.match(intervalTitle(plus, 43), /Plus 每 43 分钟/)
  for (const plan of ['pro', 'ProMax', 'pro100', 'businesspremium', 'Team', undefined]) {
    assert.equal(defaultRule(plan, 43), '随机 30～60 分钟，跨整点')
    assert.match(intervalTitle({plan_type:plan,state:{custom_interval_minutes:20}}, 43), /每 20 分钟/)
  }
  plus.state.custom_interval_minutes = 1440
  assert.match(intervalTitle(plus, 1), /每 1440 分钟/)
})

test('inactive warnings reflect account and inspection eligibility without enabling either', () => {
  const a = {state:{inspection_enabled:false}, enabled:false, group_ids:['x']}
  const settings = {enabled:false, group_id:'y'}
  assert.match(inactiveReason(a,settings), /未开启「巡检」/)
  a.state.inspection_enabled = true
  assert.match(inactiveReason(a,settings), /已停用/)
  a.enabled = true
  assert.match(inactiveReason(a,settings), /自动巡检已关闭/)
  settings.enabled = true
  assert.match(inactiveReason(a,settings), /分组/)
  settings.group_id = 'x'
  assert.equal(inactiveReason(a,settings), '')
})
