import test from 'node:test'
import assert from 'node:assert/strict'
import { displayPlan, orderForDisplay } from '../src/accountOrder.ts'

test('Pro precedes Plus even when disabled, with enabled accounts first in each tier', () => {
  const accounts = [
    { id: 'plus-off', plan_type: 'plus', enabled: false },
    { id: 'plus-on', plan_type: 'Plus', enabled: true },
    { id: 'pro-off', plan_type: 'pro', enabled: false },
    { id: 'pro-1', plan_type: 'Pro', enabled: true, state: { inspection_enabled: false } },
    { id: 'pro-2', plan_type: 'pro', enabled: true, state: { inspection_enabled: true } },
  ]
  const ids = () => orderForDisplay(accounts).map(a => a.id)
  assert.deepEqual(ids(), ['pro-1', 'pro-2', 'pro-off', 'plus-on', 'plus-off'])
  assert.equal(accounts[0].id, 'plus-off')
  accounts[3].enabled = false
  assert.deepEqual(ids(), ['pro-2', 'pro-off', 'pro-1', 'plus-on', 'plus-off'])
})

test('Pro variants, missing plan names and other plans keep a stable order', () => {
  const accounts = [
    { plan_type: null, enabled: false }, { plan_type: 'free', enabled: true },
    { plan_type: 'plus', enabled: true }, { plan_type: 'ProMax', enabled: false },
    { enabled: true }, { plan_type: ' ProLite ', enabled: true },
  ]
  assert.deepEqual(orderForDisplay(accounts).map(a => a.plan_type),
    ['ProMax', ' ProLite ', 'plus', 'free', undefined, null])
})

test('Dash aliases share a display name, a metallic badge and a rank', () => {
  for (const [aliases, label, rank, badge] of [
    [['promax', 'pro500', ' Pro-500 ', 'PRO MAX'], 'Pro 500', -1, 'plan-promax'],
    [['pro', 'pro200', 'PRO_200'], 'Pro 200', 0, 'plan-pro'],
    [['prolite', 'pro100', 'Pro Lite'], 'Pro 100', 1, 'plan-prolite'],
    [['businesspremium', 'selfservebusinessprolite', 'Self_Serve-Business Pro Lite'], 'Business Premium', 2, 'plan-biz'],
    [['business'], 'Business', 3, 'plan-biz-std'],
    [['team'], 'Team', 3, 'plan-biz-std'],
    [['plus', 'PLUS'], 'Plus', 4, 'plan-plus'],
  ]) {
    for (const alias of [...aliases, label]) {
      const plan = displayPlan(alias)
      assert.deepEqual([plan.label, plan.rank, plan.badge], [label, rank, badge], alias)
    }
  }
})

test('unknown labels stay literal, missing ones use a neutral fallback', () => {
  for (const name of [null, undefined, '', '   ', 'Enterprise-X', '__proto__', 'constructor', '<b>Other</b>']) {
    const plan = displayPlan(name)
    assert.equal(plan.label, name?.trim() ? name : '未知套餐')
    assert.equal(plan.rank, 5)
    assert.equal(plan.badge, 'plan-other')
  }
})

test('rank beats enabled state and ties preserve host order, including Business and Team', () => {
  const tiers = [
    ['ProMax', 'Pro 500'], ['Pro 200', 'pro'], ['ProLite', 'pro100'],
    ['selfservebusinessprolite', 'businesspremium'], ['team', 'business'], ['plus', 'PLUS'], ['free', 'student'],
  ]
  const input = [false, true].flatMap(enabled => [...tiers].reverse().flatMap(plans =>
    plans.map(plan_type => ({ plan_type, enabled }))))
  const snapshot = structuredClone(input)
  const sorted = orderForDisplay(input)
  assert.deepEqual(sorted, tiers.flatMap(plans =>
    [true, false].flatMap(enabled => plans.map(plan_type => ({ plan_type, enabled })))))
  assert.deepEqual(input, snapshot)
})
