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

// CPR 给出当前排班结果，不提供复班时间。休班时不能把间隔到期时间当成下次执行时间。
export function inspectionSchedule(
  a: Account, settings: Settings | undefined, time: (ms: number) => string,
): { pause?: string; detail: string } {
  if (!settings || !a.enabled) return { detail: '' }
  const inactive = inactiveReason(a, settings)
  if (a.schedule_duty === 'offDuty' || a.schedule_duty === 'quotaReached') {
    const early = a.schedule_duty === 'quotaReached'
    const reason = early ? '已达到排班额度，提前下班。' : '当前处于号池排班休息时段。'
    const resume = a.first_inspection_pending ? '复班后在开放时段自动首检。' : '复班后在开放时段按原计划自动巡检。'
    return { pause: early ? '额度下班' : '排班休息', detail: reason + (inactive || resume) }
  }
  if (inactive) return { detail: '' }
  if (a.schedule_duty === 'unknown') {
    return { pause: '等待排班同步', detail: '暂时无法读取 CPR 排班状态，已暂停自动巡检。同步恢复后按排班继续。' }
  }
  if (a.first_inspection_pending) {
    return { detail: a.next_inspection_at_ms ? '首检待开放 · ' + time(a.next_inspection_at_ms) : '等待自动首检' }
  }
  return { detail: a.next_inspection_at_ms ? '下次巡检 ' + time(a.next_inspection_at_ms) : '' }
}
