import type { InspectionOrigin } from './api'

export function defaultLogTrigger() {
  return {
    log_trigger_enabled: true,
    log_trigger_codes: ['server_is_overloaded', '503'],
    log_trigger_cooldown_minutes: 15,
  }
}

export function parseCodes(existing: readonly string[], entry: string) {
  const codes = new Set<string>()
  for (const raw of [...existing, ...entry.split(/[\s,，、;；]+/)]) {
    const code = raw.trim()
    if (!code) continue
    if (!/^[a-zA-Z0-9_.:-]{1,64}$/.test(code)) {
      return { error: '每项限 1～64 个英文字符、数字或 . _ : - 符号。' }
    }
    if (/^\d+$/.test(code) && !/^[1-5]\d\d$/.test(code)) {
      return { error: 'HTTP 状态码应为 100～599 的三位数字。' }
    }
    codes.add(code.toLowerCase())
    if (codes.size > 32) return { error: '最多可设置 32 项。' }
  }
  if (!codes.size) return { error: '请至少保留一个错误码或状态码。' }
  return { codes: [...codes] }
}

export function validCooldown(minutes: number) {
  return Number.isInteger(minutes) && minutes >= 1 && minutes <= 1440
}

// Older records identify only manual vs automatic, so never infer a specific trigger.
export function inspectionOrigin(record: InspectionOrigin) {
  if (!record.inspection) return ''
  switch (record.inspection_trigger) {
    case 'log': return record.log_trigger_code ? '日志触发 · ' + record.log_trigger_code : '日志触发'
    case 'first': return '新号首检'
    case 'scheduled': return '定时巡检'
    case 'manual': return '手动巡检'
    default: return record.manual_inspection ? '手动巡检' : '自动巡检'
  }
}
