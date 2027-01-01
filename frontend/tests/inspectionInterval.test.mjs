import test from 'node:test'
import assert from 'node:assert/strict'
import { defaultRule, inactiveReason, inspectionSchedule, intervalTitle, parseMinutes, presets } from '../src/inspectionInterval.ts'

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

const active = { enabled:true, group_id:'pool' }
const due = {
  enabled:true, group_ids:['pool'], next_inspection_at_ms:1234,
  state:{ verdict:'normal', custom_interval_minutes:20 },
}
const stamp = ms => '北京时间 ' + ms

test('a roster update replaces the old due time and clearing the shift restores the real plan', () => {
  const a = { ...due }
  for (const duty of [undefined, 'offDuty', 'onDuty', 'quotaReached', 'unknown', undefined]) {
    a.schedule_duty = duty
    const view = inspectionSchedule(a, active, stamp)
    if (!duty || duty === 'onDuty') {
      assert.deepEqual(view, { detail:'下次巡检 北京时间 1234' })
    } else {
      assert.equal(view.pause, { offDuty:'排班休息', quotaReached:'额度下班', unknown:'等待排班同步' }[duty])
      assert.doesNotMatch(view.detail, /下次|1234/)
      assert.match(view.detail, duty === 'unknown' ? /同步恢复/ : /复班后在开放时段按原计划/)
    }
  }
  assert.equal(a.state.custom_interval_minutes, 20)
  assert.equal(a.state.verdict, 'normal')
})

test('off shift before first inspection hides the night opening estimate without losing first priority', () => {
  const a = { ...due, first_inspection_pending:true, schedule_duty:'offDuty' }
  assert.match(inspectionSchedule(a, active, stamp).detail, /复班后在开放时段自动首检/)
  assert.equal(a.first_inspection_pending, true)
  a.schedule_duty = 'onDuty'
  assert.equal(inspectionSchedule(a, active, stamp).detail, '首检待开放 · 北京时间 1234')
  delete a.next_inspection_at_ms
  assert.equal(inspectionSchedule(a, active, stamp).detail, '等待自动首检')
})

test('the rest label never promises automatic recovery for a paused or excluded inspection', () => {
  const rest = { ...due, schedule_duty:'quotaReached' }
  assert.equal(inspectionSchedule({ ...rest, enabled:false }, active, stamp).detail, '')
  for (const [account, settings, reason] of [
    [rest, { ...active, enabled:false }, /自动巡检已关闭/],
    [rest, { ...active, group_id:'other' }, /不在当前巡检分组/],
    [{ ...rest, state:{ inspection_enabled:false } }, active, /未开启「巡检」/],
  ]) {
    const view = inspectionSchedule(account, settings, stamp)
    assert.match(view.detail, reason)
    assert.doesNotMatch(view.detail, /复班后|1234/)
    assert.equal(inspectionSchedule({ ...account, schedule_duty:'unknown' }, settings, stamp).detail, '')
  }
})
