import test from 'node:test'
import assert from 'node:assert/strict'
import { orderForDisplay } from '../src/accountOrder.ts'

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
    [' ProLite ', 'ProMax', 'plus', 'free', undefined, null])
})
