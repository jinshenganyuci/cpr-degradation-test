import type { Account } from './api'

// Dash resolves aliases before ranking. In particular the self-serve Business
// subscription has "prolite" in its raw name but is not a Pro 100 subscription.
const plans = [
  { aliases: ['promax', 'pro500'], label: 'Pro 500', rank: -1, badge: 'plan-promax', group: 'pro' },
  { aliases: ['pro', 'pro200'], label: 'Pro 200', rank: 0, badge: 'plan-pro', group: 'pro' },
  { aliases: ['prolite', 'pro100'], label: 'Pro 100', rank: 1, badge: 'plan-prolite', group: 'pro' },
  { aliases: ['businesspremium', 'selfservebusinessprolite'], label: 'Business Premium', rank: 2, badge: 'plan-biz', group: 'other' },
  { aliases: ['business'], label: 'Business', rank: 3, badge: 'plan-biz-std', group: 'other' },
  { aliases: ['team'], label: 'Team', rank: 3, badge: 'plan-biz-std', group: 'other' },
  { aliases: ['plus'], label: 'Plus', rank: 4, badge: 'plan-plus', group: 'plus' },
] as const

const byAlias = new Map<string, typeof plans[number]>()
for (const plan of plans) {
  for (const alias of plan.aliases) byAlias.set(alias, plan)
}

export function displayPlan(name?: string | null) {
  const key = name?.toLowerCase().replace(/[\s_-]+/g, '') ?? ''
  return byAlias.get(key) ?? {
    label: name?.trim() ? name : '未知套餐', rank: 5, badge: 'plan-other', group: 'other',
  } as const
}

// Keep the host order for ties and never reorder the underlying batch targets.
export function orderForDisplay(accounts: readonly Account[]): Account[] {
  return accounts
    .map(account => ({ account, rank: displayPlan(account.plan_type).rank }))
    .sort((a, b) => a.rank - b.rank || Number(b.account.enabled) - Number(a.account.enabled))
    .map(item => item.account)
}
