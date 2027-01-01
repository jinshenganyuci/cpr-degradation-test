export interface InspectionOrigin {
  inspection?: boolean; manual_inspection?: boolean
  inspection_trigger?: 'log' | 'first' | 'scheduled' | 'manual'
  log_trigger_code?: string
}
export interface Result extends InspectionOrigin {
  run_id: string; time: string; model: string; effort: string; status: string; ok: boolean
  round_id?: string; inspection_stage?: 'tibo' | 'candy_review'; stage_attempt?: number
  inspection_step?: 'retry' | 'review' | 'normal' | 'degraded' | 'inconclusive'
  admission_error?: string; answer?: string; error?: string; skipped?: boolean; duration_ms?: number; input_tokens?: number
  output_tokens?: number; reasoning_tokens?: number
}
export type QuestionMode = 'tibo' | 'candy'
export type InspectionMode = QuestionMode | 'pelican'
export interface DisableRecord {
  sign_out_requested_at?: string
  ended_at?: string
  time: string; mode: QuestionMode | 'audio' // 兼容历史停用记录
  outcome: 'disabled' | 'skipped' | 'rejected' | 'unconfirmed'
  skip_reason?: 'read_failed' | 'settings_changed' | 'inspection_off' | 'account_missing' | 'enabled_changed' | 'identity_changed' | 'revision_unverified' | 'outside_group'
  sign_out?: 'pending' | 'requested' | 'skipped' | 'unsupported' | 'list_failed' | 'reauthorize' | 'rejected' | 'unconfirmed'
}
export interface Account {
  account_id: string; name: string; email?: string | null; enabled: boolean; plan_type?: string
  schedule_duty?: 'onDuty' | 'offDuty' | 'quotaReached' | 'unknown'
  updated_at_ms: number; scheduling: boolean; next_inspection_at_ms?: number; first_inspection_pending?: boolean
  group_ids: string[]; running: boolean; version: number | null
  state: { results?: Result[]; verdict?: string; last_disable?: DisableRecord; inspection_enabled?: boolean; custom_interval_minutes?: number; last_inspection_at_ms?: number; next_at_ms?: number }
  pelicans: PelicanResult[]; pelican_running: boolean
  tibo_results: Result[]; tibo_running: boolean
}
export interface PelicanResult extends InspectionOrigin {
  id: string; time: string; model: string; effort: string; variant: string; status: string
  error?: string; duration_ms?: number; input_tokens?: number; output_tokens?: number; reasoning_tokens?: number
}
export interface Settings {
  log_trigger_enabled: boolean; log_trigger_codes: string[]; log_trigger_cooldown_minutes: number
  enabled: boolean; disable_on_degraded: boolean; sign_out_on_degraded: boolean; inspection_mode: InspectionMode; pelican_variant: string
  client_key_id: string; group_id: string; model: string; effort: string
  inspection_start: string; inspection_end: string
  plus_interval_minutes: number; min_wait_minutes: number; max_wait_minutes: number; max_tests_per_account: number
}
export interface Snapshot {
  log_trigger_status?: 'watching' | 'unavailable' | 'paused'
  server_time_ms?: number
  accounts: Account[]; keys: { id: string; name: string; enabled: boolean }[]
  settings: Settings; settings_version: number | null; prompt: string
  pelican_variants: { id: string; label: string; prompt: string }[]
  tibo_prompt: string
}
declare global {
  interface Window {
    codexProxyPlugin: { request(input: {method: string; path: string; contentType?: string; body?: string}): Promise<{status: number; contentType: string; body: ArrayBuffer}> }
  }
}
export async function request<T>(path: string, data?: unknown): Promise<T> {
  const reply = await window.codexProxyPlugin.request({ path, method: data === undefined ? 'GET' : 'POST', ...(data === undefined ? {} : {contentType: 'application/json', body: JSON.stringify(data)}) })
  const value = JSON.parse(new TextDecoder().decode(reply.body))
  if (reply.status < 200 || reply.status >= 300) throw new Error(value?.error?.message || `加载失败（${reply.status}）`)
  return value as T
}
