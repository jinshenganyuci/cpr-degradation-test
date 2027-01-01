import test from 'node:test'
import assert from 'node:assert/strict'
import { defaultLogTrigger, parseCodes, validCooldown, inspectionOrigin } from '../src/logTrigger.ts'

test('old settings gain independent defaults and explicit overrides survive', () => {
  const settings = defaultLogTrigger()
  assert.deepEqual(settings, {
    log_trigger_enabled: true,
    log_trigger_codes: ['server_is_overloaded', '503'],
    log_trigger_cooldown_minutes: 15,
  })
  settings.log_trigger_codes.pop()
  assert.equal(defaultLogTrigger().log_trigger_codes.length, 2)
  const saved = {log_trigger_enabled:false, log_trigger_codes:['502'], log_trigger_cooldown_minutes:1}
  assert.deepEqual({...defaultLogTrigger(), ...saved}, saved)
})

test('a pasted list normalizes whitespace and case and never mutates the saved rules', () => {
  const existing = Object.freeze(['server_is_overloaded','503'])
  const added = parseCodes(existing, ' SERVER_IS_OVERLOADED, 503， 502  Acct_4.A-b:C、429；timeout\n502 ')
  assert.deepEqual(added.codes, ['server_is_overloaded','503','502','acct_4.a-b:c','429','timeout'])
  assert.deepEqual(parseCodes(existing,'').codes,existing)
})

test('invalid or partial entries block saving the entire edit', () => {
  for(const raw of ['', ', ， ;', '503 !', '5xx*', '9!x', '99', '600', '00200', 'abc/def', '拥塞','A'.repeat(65)]) {
    assert.ok(parseCodes([],raw).error, raw)
  }
  assert.equal(parseCodes([], '100 599 '+'A'.repeat(64)).codes.length,3)
  const full = Array.from({ length:32 }, (_,i)=>'code_'+i)
  assert.ok(parseCodes(full,'another').error)
  assert.deepEqual(parseCodes(full,'CODE_1').codes,full)
})

test('cooldown accepts whole minutes from 1 through 1440', () => {
  for(const n of [1,15,1440]) assert.equal(validCooldown(n),true)
  for(const n of [0,-1,1.2,1441,'',null,Infinity,NaN]) assert.equal(validCooldown(n),false)
})

test('trigger badges show the same cause across Tibo, candy review and Pelican', () => {
  for(const row of [{inspection_stage:'tibo'}, {inspection_stage:'candy_review'}, {variant:'original'}]) {
    const r={...row,inspection:true,inspection_trigger:'log'}
    assert.equal(inspectionOrigin({...r,log_trigger_code:'503'}),'日志触发 · 503')
    assert.equal(inspectionOrigin({...r,log_trigger_code:'server_is_overloaded'}),'日志触发 · server_is_overloaded')
    assert.equal(inspectionOrigin(r),'日志触发')
  }
})

test('old histories keep their original meaning with no inferred trigger', () => {
  for(const [key,label] of [['first','新号首检'],['scheduled','定时巡检'],['manual','手动巡检']]) {
    assert.equal(inspectionOrigin({inspection:true,inspection_trigger:key}),label)
  }
  assert.equal(inspectionOrigin({inspection:true}),'自动巡检')
  assert.equal(inspectionOrigin({inspection:true,manual_inspection:true}),'手动巡检')
  assert.equal(inspectionOrigin({inspection:false}),'')
})
