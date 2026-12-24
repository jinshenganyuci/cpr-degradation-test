import type { Account } from './api'

function planRank(plan?: string) {
  switch (plan?.trim().toLowerCase()) {
    case 'pro':
    case 'prolite':
    case 'promax':
      return 0
    case 'plus':
      return 1
    default:
      return 2
  }
}

// 只给列表排序。保留原数组供批量测试使用，同档同状态沿用宿主顺序。
export function orderForDisplay(accounts: readonly Account[]): Account[] {
  return [...accounts].sort((a, b) =>
    planRank(a.plan_type) - planRank(b.plan_type) || Number(b.enabled) - Number(a.enabled)
  )
}
