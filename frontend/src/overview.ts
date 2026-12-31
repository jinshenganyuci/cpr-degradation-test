import type { Account, InspectionMode, Result } from './api'

export type StateFilter = 'all' | 'normal' | 'disabled' | 'pending'
export type Plan = 'all' | 'pro' | 'plus'
export interface Filters {
  group: string; search: string; plan: Plan; enabledOnly: boolean; state: StateFilter
}

export function planOf(account: Account) {
  const plan = account.plan_type?.trim().toLowerCase()
  if (plan === 'pro' || plan === 'promax' || plan === 'prolite') return 'pro'
  return plan === 'plus' ? 'plus' : 'other'
}

// A page-specific missing history never overrides an actual inspection or disable.
export function stateOf(a: Account, mode: InspectionMode) {
  const disposition = a.state.last_disable
  if (!a.enabled && (a.state.verdict === 'degraded' ||
      (disposition?.outcome === 'disabled' && !disposition.ended_at))) return 'disabled'
  if (a.first_inspection_pending) return 'pending'
  if (a.state.verdict === 'normal' && a.enabled) return 'normal'
  if (a.state.verdict || !a.enabled) return 'other'
  const records = mode === 'pelican' ? a.pelicans : mode === 'tibo' ? a.tibo_results : a.state.results
  return records?.length ? 'other' : 'pending'
}

export function matches(a: Account, mode: InspectionMode, f: Filters) {
  if (f.group && !a.group_ids.includes(f.group)) return false
  if (f.enabledOnly && !a.enabled) return false
  if (f.plan !== 'all' && planOf(a) !== f.plan) return false
  if (f.state !== 'all' && stateOf(a, mode) !== f.state) return false
  const text = [a.name, a.email].join(' ').trim() || a.account_id
  return text.toLowerCase().includes(f.search.trim().toLowerCase())
}

export function totals(accounts: Account[], mode: InspectionMode) {
  const counts = { all: accounts.length, pro: 0, plus: 0, normal: 0, disabled: 0,
    pending: 0, enabled: 0, timed: 0, first: 0 }
  for (const a of accounts) {
    const plan = planOf(a)
    if (plan !== 'other') counts[plan]++
    const state = stateOf(a, mode)
    if (state !== 'other') counts[state]++
    if (a.enabled) counts.enabled++
    if (state === 'pending' && a.first_inspection_pending) counts.first++
    const d = a.state.last_disable
    if (state === 'disabled' && d?.outcome === 'disabled' && !d.ended_at && d.sign_out === 'requested') counts.timed++
  }
  return counts
}

export function barKind(r?: Result) {
  return !r ? 'idle' : r.skipped ? 'skip' : r.error || r.status !== 'completed' ? 'err' : r.ok ? 'ok' : 'bad'
}
export const barText = { idle: '尚未测试', skip: '已跳过', err: '请求出错', ok: '答对', bad: '答错' }

export function slots(records: Result[]): (Result | undefined)[] {
  const recent = records.slice(-20)
  return [...Array(20 - recent.length).fill(undefined), ...recent]
}

// A hidden selection must never turn a filtered action into a test of every row.
export function batchTargets(accounts: Account[], selected: string[]) {
  const ids = new Set(selected)
  return accounts.filter(a => a.enabled && (!ids.size || ids.has(a.account_id)))
}
