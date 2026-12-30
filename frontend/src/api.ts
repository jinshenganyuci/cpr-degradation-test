export interface Result {
  run_id: string; time: string; model: string; effort: string; status: string; ok: boolean
  admission_error?: string; answer?: string; error?: string; skipped?: boolean; duration_ms?: number; input_tokens?: number
  output_tokens?: number; reasoning_tokens?: number; inspection?: boolean; manual_inspection?: boolean
}
export type InspectionMode = 'candy' | 'pelican' | 'audio'
export interface AudioResult {
  run_id: string; time: string; model: string; effort: string; sample_id?: string
  status: string; ok: boolean; audio_result: 'accepted' | 'unsupported' | 'inconclusive'
  message?: string; error?: string; duration_ms?: number
  input_tokens?: number; output_tokens?: number; reasoning_tokens?: number
  inspection?: boolean; manual_inspection?: boolean; request_id?: string
}
export interface DisableRecord {
  sign_out_requested_at?: string
  ended_at?: string
  time: string; mode: 'candy' | 'audio'
  outcome: 'disabled' | 'skipped' | 'rejected' | 'unconfirmed'
  skip_reason?: 'read_failed' | 'settings_changed' | 'inspection_off' | 'account_missing' | 'enabled_changed' | 'identity_changed' | 'revision_unverified' | 'outside_group'
  sign_out?: 'pending' | 'requested' | 'skipped' | 'unsupported' | 'list_failed' | 'reauthorize' | 'rejected' | 'unconfirmed'
}
export interface Account {
  account_id: string; name: string; email?: string | null; enabled: boolean; plan_type?: string
  updated_at_ms: number; scheduling: boolean; next_inspection_at_ms?: number; first_inspection_pending?: boolean
  group_ids: string[]; running: boolean; version: number | null
  state: { results?: Result[]; verdict?: string; last_disable?: DisableRecord; inspection_enabled?: boolean; next_at_ms?: number }
  pelicans: PelicanResult[]; pelican_running: boolean
  audios: AudioResult[]; audio_running: boolean
}
export interface PelicanResult {
  id: string; time: string; model: string; effort: string; variant: string; status: string
  error?: string; duration_ms?: number; input_tokens?: number; output_tokens?: number; reasoning_tokens?: number
  inspection?: boolean; manual_inspection?: boolean
}
export interface Settings {
  enabled: boolean; disable_on_degraded: boolean; sign_out_on_degraded: boolean; inspection_mode: InspectionMode; pelican_variant: string
  client_key_id: string; group_id: string; model: string; effort: string
  inspection_start: string; inspection_end: string
  plus_interval_minutes: number; min_wait_minutes: number; max_wait_minutes: number; max_tests_per_account: number
}
export interface Snapshot {
  server_time_ms?: number
  accounts: Account[]; keys: { id: string; name: string; enabled: boolean }[]
  settings: Settings; settings_version: number | null; prompt: string
  pelican_variants: { id: string; label: string; prompt: string }[]
  audio_model?: string; audio_sample_id?: string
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
