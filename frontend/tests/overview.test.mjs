import test from 'node:test'
import assert from 'node:assert/strict'
import { matches, planOf, stateOf, totals, slots, batchTargets, barKind } from '../src/overview.ts'

const account = (account_id, changes = {}) => ({
  account_id, name:'', email:'', group_ids:['default'], enabled:true, state:{}, tibo_results:[], pelicans:[], ...changes,
})
const query = { group:'', plan:'all', enabledOnly:false, search:'', state:'all' }
const stopped = (sign_out, extra={}) => account('stop', { enabled:false,
  state:{verdict:'degraded',last_disable:{outcome:'disabled',sign_out,...extra}} })

test('overview reads the actual account disposition, independently of the page', () => {
  const list = [account('normal',{state:{verdict:'normal'},plan_type:'pro'}), stopped('requested'),
    stopped('rejected'),account('new',{first_inspection_pending:true,plan_type:'plus'}),
    account('manual',{enabled:false,state:{verdict:'normal'}}),account('record',{state:{verdict:'degraded'}})]
  for (const mode of ['tibo','candy','pelican']) {
    assert.deepEqual(totals(list,mode),{all:6,enabled:3,normal:1,disabled:2,timed:1,first:1,pending:1,pro:1,plus:1})
    assert.equal(list.filter(a=>matches(a,mode,{...query,state:'disabled'})).length,2)
    assert.equal(stateOf(account('a',{...stopped('requested'),enabled:true}),mode),'other')
    assert.equal(totals([stopped('requested',{ended_at:'2026-12-20'})],mode).timed,0)
  }
})

test('pending and untested are distinct from failed or ungraded inspection', () => {
  const a = account('a',{tibo_results:[{status:'failed'}]})
  assert.equal(stateOf(a,'candy'),'pending')
  assert.equal(stateOf(a,'tibo'),'other')
  assert.equal(stateOf({...a,first_inspection_pending:true},'tibo'),'pending')
  assert.equal(stateOf({...a,state:{verdict:'inconclusive'}},'candy'),'other')
})

test('plan, group, email and enabled filters compose and tolerate blank names', () => {
  const a = account('one',{email:'Alpha@Example.org',name:'示例',plan_type:' ProMax '})
  for (const text of [' alpha@','示例','EXAMPLE']) assert.equal(matches(a,'candy',{...query,plan:'pro',search:text,group:'default'}),true)
  for (const filter of [{plan:'plus'},{group:'missing'},{search:'missing'}]) assert.equal(matches(a,'tibo',{...query,...filter}),false)
  assert.equal(matches(account('abc'),'tibo',{...query,search:'ABC'}),true)
  assert.equal(matches(stopped('requested'),'tibo',{...query,enabledOnly:true}),false)
  assert.equal(planOf({plan_type:'proLite'}),'pro')
  assert.equal(planOf({plan_type:'Professional'}),'other')
})

test('hidden selections never expand a batch, including 100+ mixed accounts', () => {
  const list = Array.from({length:120},(_,i)=>account(String(i),{enabled:i%2===0,plan_type:i<20?'pro':'plus'}))
  const subset = list.filter(a=>matches(a,'tibo',{...query,plan:'plus'}))
  assert.equal(batchTargets(subset,[]).length,50)
  assert.deepEqual(batchTargets(subset,['0','1','41']),[])
  assert.deepEqual(batchTargets(subset,['0','2','30']).map(a=>a.account_id),['30'])
})

test('20 bar slots are left padded and sorted in original time order, never mutated', () => {
  const list = Array.from({length:26},(_,i)=>({run_id:i}))
  assert.equal(slots([]).length,20)
  assert.equal(slots(list)[0].run_id,6)
  assert.equal(slots(list.slice(0,1))[18],undefined)
  assert.equal(slots(list.slice(0,1))[19].run_id,0)
  assert.equal(list.length,26)
})

test('bar colors distinguish incomplete or skipped requests from wrong answers', () => {
  assert.deepEqual([undefined,{skipped:true,error:'skip'},{status:'failed'},{status:'completed',ok:true},{status:'completed',ok:false}].map(barKind),
    ['idle','skip','err','ok','bad'])
})

test('overview and quick filters agree on all Dash Pro aliases and exclude Business Premium', () => {
  const list = ['pro500', 'ProMax', 'PRO', 'Pro 200', 'Pro-Lite', 'Pro_100', 'team',
    'SelfServeBusinessProLite', 'businesspremium', 'Business', 'PLUS', 'Free']
    .map((plan_type, i) => account(String(i), { plan_type, enabled: i % 2 === 0 }))
  for (const mode of ['tibo', 'candy', 'pelican']) {
    const counts = totals(list, mode)
    assert.equal(counts.pro, 6)
    assert.equal(counts.plus, 1)
    assert.equal(counts.all, list.length)
    for (const plan of ['pro', 'plus']) {
      const found = list.filter(a => matches(a, mode, { ...query, plan }))
      assert.equal(found.length, counts[plan])
      assert.deepEqual(found, plan === 'pro' ? list.slice(0, 6) : list.slice(10, 11))
    }
    assert.equal(list.filter(a => matches(a, mode, { ...query, plan: 'pro', enabledOnly: true })).length, 3)
  }
})
