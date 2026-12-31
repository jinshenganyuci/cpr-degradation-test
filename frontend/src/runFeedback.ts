import type { Account, QuestionMode, Result } from './api'

export function questionResults(account: Account, mode: QuestionMode): Result[] {
  return (mode === 'tibo' ? account.tibo_results : account.state.results) ?? []
}

// 仅通过本轮完整 ID 关联两份历史。旧记录和普通测试没有阶段信息。
export function reviewLabel(account: Account, result: Result): string {
  const { round_id, inspection_stage, stage_attempt, inspection_step } = result
  if (!result.inspection || !round_id || !inspection_stage || !stage_attempt || !inspection_step) return ''
  const review = inspection_stage === 'candy_review'
  const phase = review ? '糖果复核' : 'Tibo 初检'
  let detail: string
  switch (inspection_step) {
    case 'review': {
      const end = account.state.results?.find(r => r.inspection && r.round_id === round_id
        && r.inspection_stage === 'candy_review' && r.inspection_step !== 'retry')
      detail = end?.inspection_step === 'normal' ? '糖果复核通过'
        : end?.inspection_step === 'degraded' ? '糖果也全错，确认降级'
        : end?.inspection_step === 'inconclusive' ? '糖果复核无结论' : '转糖果复核'
      break
    }
    case 'retry': detail = '答错重试'; break
    case 'normal': detail = '本轮正常'; break
    case 'inconclusive': detail = '中止，未判降级'; break
    case 'degraded': detail = '两阶段全错，确认降级'; break
  }
  return phase + ' ' + stage_attempt + '/3 · ' + detail + ' · #' + round_id.slice(0, 8)
}

export function accuracy(records: Result[], model: string, effort: string) {
  const graded = records.filter(r => r.model === model && r.effort === effort
    && r.status === 'completed' && !r.error && !r.skipped)
  const correct = graded.filter(r => r.ok).length
  const total = graded.length
  return { correct, total, label: total ? Math.round(correct / total * 100) + '%' : '—' }
}

// A remote HTTP dashboard or an older WebView may lack randomUUID even when
// getRandomValues is available. Never reuse an ID: the host deduplicates runs.
export function newRunId(source = globalThis.crypto): string {
  if (typeof source?.randomUUID === 'function') return source.randomUUID()
  if (typeof source?.getRandomValues !== 'function') {
    throw new Error('无法生成测试编号，请使用 HTTPS 或更新浏览器。')
  }
  const bytes = source.getRandomValues(new Uint8Array(16))
  bytes[6] = (bytes[6] & 0x0f) | 0x40
  bytes[8] = (bytes[8] & 0x3f) | 0x80
  const hex = Array.from(bytes, b => b.toString(16).padStart(2, '0')).join('')
  return [hex.slice(0, 8), hex.slice(8, 12), hex.slice(12, 16), hex.slice(16, 20), hex.slice(20)].join('-')
}

export type Outcome = {
  kind: 'done' | 'queued' | 'failed' | 'skipped' | 'unknown'
  reason?: string
}
type RecordStatus = { status: string; error?: string; skipped?: boolean }

export function recordOutcome(record?: RecordStatus): Outcome {
  if (!record) return { kind: 'unknown', reason: '尚未读到本次结果，请刷新历史确认。' }
  if (record.skipped) return { kind: 'skipped', reason: '本次测试已跳过。' }
  if (record.error || record.status !== 'completed') {
    return { kind: 'failed', reason: record.error || '模型未返回完整结果。' }
  }
  // A wrong answer is still a completed test, not a transport failure.
  return { kind: 'done' }
}

// Each text question returns completed:true even if the model request failed.
// Its per-attempt records are persisted under <run_id>.<zero-based index>.
export function questionOutcome(history: (RecordStatus & { run_id: string })[] | undefined, id: string, runs: number): Outcome {
  const results = Array.from({ length: runs }, (_, i) =>
    recordOutcome(history?.find(r => r.run_id === id + '.' + i)))
  return results.find(r => r.kind === 'failed')
    ?? results.find(r => r.kind !== 'done')
    ?? { kind: 'done' }
}

export function batchSummary(label: string, results: Outcome[], remaining: number) {
  const count = (kind: Outcome['kind']) => results.filter(r => r.kind === kind).length
  const done = count('done'), queued = count('queued'), failed = count('failed')
  const skipped = count('skipped'), unknown = count('unknown')
  const detail = [
    done && '已取得结果 ' + done,
    queued && '已加入后台队列 ' + queued,
    failed && '请求失败 ' + failed,
    skipped && '已跳过 ' + skipped,
    unknown && '待确认 ' + unknown,
    remaining && '未执行 ' + remaining,
  ].filter(Boolean).join('，')
  const reason = results.find(r => r.kind === 'failed')?.reason ?? results.find(r => r.kind === 'unknown')?.reason
  const ok = results.length > 0 && done + queued === results.length && remaining === 0
  const title = label + (remaining ? '已停止' : '') + '（按账号）：'
  return { ok, text: title + (detail || '没有可测试的账号') + (reason ? '。' + reason : '') }
}
