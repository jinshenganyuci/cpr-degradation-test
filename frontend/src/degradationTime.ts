import type { Account, DisableRecord } from './api'

export function activeSignOut(account: Pick<Account, 'enabled' | 'state'>) {
  const record = account.state.last_disable
  return account.enabled === false && record?.sign_out && !record.ended_at ? record : null
}

const beijing = new Intl.DateTimeFormat('zh-CN', {
  timeZone: 'Asia/Shanghai', year: 'numeric', month: '2-digit', day: '2-digit',
  hour: '2-digit', minute: '2-digit', second: '2-digit', hourCycle: 'h23',
})

export function degradationStart(record: DisableRecord) {
  if (record.outcome !== 'disabled' || record.sign_out !== 'requested' || record.ended_at) return null
  // v1.1.14 及更早的记录只有停用时间。新记录必须使用宿主确认受理的时间。
  const legacy = record.sign_out_requested_at == null
  const raw = record.sign_out_requested_at ?? record.time
  if (typeof raw !== 'string' || !/^\d{4}-\d\d-\d\dT.*(?:Z|[+-]\d\d:\d\d)$/.test(raw)) return null
  const ms = Date.parse(raw)
  return Number.isFinite(ms) ? { ms, date: beijing.format(ms), legacy } : null
}

export function degradationDuration(start: number, now: number) {
  if (!Number.isFinite(start) || !Number.isFinite(now) || now < start) return null
  const elapsed = Math.floor((now - start) / 1000)
  const hours = Math.floor(elapsed / 3600)
  const minutes = Math.floor(elapsed / 60) % 60
  const seconds = elapsed % 60
  const short = hours ? hours + 'h' + (minutes ? ' ' + minutes + 'm' : '')
    : minutes ? minutes + 'm' : '<1m'
  return {
    label: '已降智 ' + short,
    full: hours + ' 小时 ' + minutes + ' 分 ' + seconds + ' 秒',
  }
}
