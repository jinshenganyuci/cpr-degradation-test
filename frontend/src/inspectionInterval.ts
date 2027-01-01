import type { Account, Settings } from './api'

export const presets = [10, 15, 20, 30, 60] as const

export function parseMinutes(input: string): number | undefined {
  const text = input.trim()
  if (!/^[0-9]+$/.test(text)) return
  const n = Number(text)
  return n >= 1 && n <= 1440 ? n : undefined
}

export function defaultRule(plan: Account['plan_type'], plusMinutes: number) {
  return plan?.trim().toLowerCase() === 'plus'
    ? 'Plus 每 ' + plusMinutes + ' 分钟一次'
    : '随机 30～60 分钟，跨整点'
}

export function intervalTitle(account: Account, plusMinutes: number) {
  const n = account.state.custom_interval_minutes
  return n ? '独立频率，每 ' + n + ' 分钟一次，点击修改或恢复默认'
    : '跟随默认（' + defaultRule(account.plan_type, plusMinutes) + '），点击设置独立频率'
}

export function inactiveReason(account: Account, settings: Settings) {
  if (account.state.inspection_enabled === false) return '该账号未开启「巡检」，开启后生效。'
  if (!account.enabled) return '该账号已停用，启用后生效。'
  if (!settings.enabled) return '自动巡检已关闭，开启后生效。'
  if (settings.group_id && !account.group_ids.includes(settings.group_id)) return '该账号不在当前巡检分组内。'
  return ''
}
