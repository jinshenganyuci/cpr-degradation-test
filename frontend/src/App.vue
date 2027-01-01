<script setup lang="ts">
import { computed, onMounted, onUnmounted, reactive, ref, shallowRef, watch } from 'vue'
import { accuracy, reviewLabel, batchSummary, questionOutcome, questionResults, newRunId, recordOutcome, type Outcome } from './runFeedback'
import { orderForDisplay } from './accountOrder'
import { accountIdentity } from './accountIdentity'
import HealthBars from './HealthBars.vue'
import LogTriggerCard from './LogTriggerCard.vue'
import InspectionOriginTag from './InspectionOriginTag.vue'
import { defaultLogTrigger, inspectionOrigin } from './logTrigger'
import { barKind, barText, batchTargets, matches, stateOf, totals, type Plan, type StateFilter } from './overview'
import PlanBadge from './PlanBadge.vue'
import AccountName from './AccountName.vue'
import IntervalPanel from './IntervalPanel.vue'
import { inspectionSchedule, intervalTitle } from './inspectionInterval'
import SignOutTags from './SignOutTags.vue'
import { activeSignOut } from './degradationTime'
import ModelPicker from './ModelPicker.vue'
import RelayHours from './RelayHours.vue'
import { ZConfigProvider, ZMarkdown } from '@codex-proxy/ui'
import UiIcon from './UiIcon.vue'
import PelicanPreview from './PelicanPreview.vue'
import { zhHans } from '@codex-proxy/ui/locale'
import { request, type Account, type QuestionMode, type DisableRecord, type InspectionMode, type PelicanResult, type Result, type Settings, type Snapshot } from './api'

const snapshot = ref<Snapshot>()
const tab = ref('')
let tabTouched = false
function selectTab(name: string) {
  tabTouched = true
  tab.value = name
  toTop()
}
const loading = ref(false)
const saving = ref(false)
const inspectionDialog = ref<HTMLDialogElement>()
const chosen = shallowRef<{account: Account; settings: Settings; revision: number}>()
const inspecting = reactive(new Set<string>())
const signOutDialog = ref<HTMLDialogElement>()
const error = ref('')
const refreshError = ref('')
const notice = ref('')
const model = ref('gpt-6.1-sol')
const effort = ref('low')
const key = ref('')
const runs = ref('1')
const search = ref('')
const relay = ref<InstanceType<typeof RelayHours>>()
const relayMounted = ref(false)
const modelLists = reactive<Record<string, string[]>>({})
const pending = reactive(new Set<string>())
const modelErrors = reactive<Record<string, string>>({})
const questionMode = computed<QuestionMode>(() => tab.value === 'tibo' ? 'tibo' : 'candy')
const plSelected = ref<string[]>([])
const selectedByMode = reactive<Record<QuestionMode, string[]>>({ tibo: [], candy: [] })
const selected = computed({
  get: () => selectedByMode[questionMode.value],
  set: (ids: string[]) => { selectedByMode[questionMode.value] = ids },
})
const group = ref('')
const busy = ref<string[]>([])
const batch = ref(false)
const stopBatch = ref(false)
const expanded = ref<string[]>([])
const logEditor = ref<InstanceType<typeof LogTriggerCard>>()
const draft = reactive<Settings>({ ...defaultLogTrigger(), enabled:false, disable_on_degraded:true, sign_out_on_degraded:false, inspection_mode:'candy', pelican_variant:'original', client_key_id:'', group_id:'', model:'gpt-6.1-sol',effort:'low',plus_interval_minutes:30,min_wait_minutes:30,max_wait_minutes:60,max_tests_per_account:3,inspection_start:'07:00',inspection_end:'01:00' })
const draftRevision = ref<number|null>(null)
const inspectionModeOptions: { value: InspectionMode; label: string }[] = [
  { value: 'tibo', label: 'Tibo 检测' },
  { value: 'candy', label: '糖果题' },
  { value: 'pelican', label: '鹈鹕' },
]
const inspectionModeLabel = (mode?: string) => inspectionModeOptions.find(o => o.value === mode)?.label || '旧版检测'
const reviewRule = 'Tibo 巡检连续答错 3 次后，立即用糖果题复核。糖果也连续答错 3 次才确认降级，按设置停用账号并请求登出全部设备。'
const reviewStop = 'Tibo 答 True 或糖果答 21 即判正常。报错、超时或空回复会中止本轮，不停用、不登出。'
const inspectionStatus = computed(() => {
  const settings = snapshot.value?.settings
  if (!settings?.enabled) return '自动巡检已关闭'
  const action = settings.inspection_mode === 'pelican' ? '仅归档'
    : settings.sign_out_on_degraded && settings.disable_on_degraded ? '停用并登出'
    : settings.disable_on_degraded ? '降级时停用账号' : '仅记录结果'
  return '自动巡检 · ' + (settings.inspection_mode === 'tibo' ? 'Tibo 双保险' : inspectionModeLabel(settings.inspection_mode)) + ' · ' + action
})
const disableLabels: Record<DisableRecord['outcome'], string> = {
  disabled: '已自动停用', skipped: '复核未通过', rejected: '宿主拒绝停用', unconfirmed: '停用结果未确认',
}
const signOutLabels: Record<NonNullable<DisableRecord['sign_out']>, string> = {
  pending: '登出待确认', requested: '已提交全部设备登出请求', skipped: '已跳过登出',
  unsupported: '不支持设备登出', list_failed: '设备查询失败，未登出',
  reauthorize: '凭据失效，请重新授权', rejected: '登出请求被拒绝', unconfirmed: '登出结果未确认',
}
const skipLabels: Record<NonNullable<DisableRecord['skip_reason']>, string> = {
  read_failed: '复核信息读取失败', settings_changed: '巡检设置已更改',
  inspection_off: '账号已退出巡检', account_missing: '未找到账号',
  enabled_changed: '启用状态已变化', identity_changed: '账号身份已变化',
  revision_unverified: '凭据已变，无法确认身份', outside_group: '账号已移出巡检分组',
}
function disableLabel(record: DisableRecord) {
  if (record.outcome === 'skipped' && record.skip_reason) return '跳过停用 · ' + skipLabels[record.skip_reason]
  return disableLabels[record.outcome]
}
function signOutLabel(record: DisableRecord) {
  if (record.sign_out === 'skipped' && record.outcome === 'disabled' && record.skip_reason) return '跳过登出 · ' + skipLabels[record.skip_reason]
  return record.sign_out ? signOutLabels[record.sign_out] : ''
}
function disableSummary(record: DisableRecord) {
  const devices = record.sign_out ? ' · ' + signOutLabel(record) : ''
  return '上次处理 · ' + time(record.time) + ' · ' + inspectionModeLabel(record.mode) + ' · ' + disableLabel(record) + devices
}
const keyOptions = computed(() => (snapshot.value?.keys || []).filter(k => k.enabled).map(k => ({ value:k.id,label:k.name })))
const effortOptions = ['none','minimal','low','medium','high','xhigh','max'].map(value => ({value,label:value}))
const mode = computed<InspectionMode>(() => tab.value === 'pelican' ? 'pelican' : questionMode.value)
const plans: { id: Plan, label: string }[] = [{id:'all',label:'全部'},{id:'pro',label:'Pro'},{id:'plus',label:'Plus'}]
const plan = ref<Plan>('all')
const filter = ref<StateFilter>('all')
const counts = computed(() => totals(snapshot.value?.accounts || [], mode.value))
const overview = computed<{ id: StateFilter; label: string; hint: string; icon: string }[]>(() => {
  const c = counts.value
  return [
    { id:'all', label:'全部账号', hint:'启用 ' + c.enabled, icon:'users' },
    { id:'normal', label:'巡检正常', hint:'已启用', icon:'check-circle' },
    { id:'disabled', label:'降级已停用', hint:c.timed + ' 个计时中', icon:'shield' },
    { id:'pending', label:'待首检 / 未测', hint:'待首检 ' + c.first, icon:'clock' },
  ]
})
const filterActive = computed(() => !!(search.value || group.value || plan.value !== 'all' || filter.value !== 'all' || enabledOnly.value))
function resetFilters() {
  search.value = group.value = ''
  plan.value = filter.value = 'all'
  enabledOnly.value = false
}
function filterBy(id: StateFilter) {
  filter.value = id === filter.value ? 'all' : id
  if (id === 'disabled') enabledOnly.value = false
}
const summary = computed(() => [model.value, effort.value, keyOptions.value.find(o => o.value === key.value)?.label || '未选 Key'].join(' · '))
const drawer = ref(false)
const back = ref(false)
const viewport = ref<HTMLElement>()
let noticeTimeout: ReturnType<typeof setTimeout>
watch(notice, value => {
  clearTimeout(noticeTimeout)
  if (value) noticeTimeout = setTimeout(() => { notice.value = '' }, 3500)
})
function trackScroll() { back.value = Math.max(window.scrollY, viewport.value?.scrollTop || 0) > 440 }
function toTop() { viewport.value?.scrollTo(0,0); window.scrollTo(0,0) }
const visibleAccounts = computed(() => {
  const query = { search:search.value, group:group.value, plan:plan.value, state:filter.value, enabledOnly:enabledOnly.value }
  return (snapshot.value?.accounts || []).filter(a => matches(a, mode.value, query))
})
const groupOptions = computed(() => [{value:'',label:'全部 OpenAI 分组'}, ...[...new Set(snapshot.value?.accounts.flatMap(a=>a.group_ids) || [])].map(id=>({value:id,label:id===snapshot.value?.settings.group_id?'OpenAI':id}))])
const switching = reactive(new Set<string>())
const changing = (a:Account) => switching.has(a.account_id) || a.scheduling
const testing = (a:Account) => inspecting.has(a.account_id) || a.running || a.pelican_running || a.tibo_running || busy.value.includes(a.account_id)
const busyAccount = (a:Account) => changing(a) || testing(a)
const results = (a: Account) => questionResults(a, questionMode.value)
const history = (a:Account) => [...results(a)].reverse()
const last = (a:Account) => results(a).at(-1)
const beijingTime = new Intl.DateTimeFormat('zh-CN', {
  timeZone: 'Asia/Shanghai', year: 'numeric', month: '2-digit', day: '2-digit',
  hour: '2-digit', minute: '2-digit', second: '2-digit', hour12: false,
})
function time(value?:string|number) {
  const ms = value == null ? NaN : new Date(value).getTime()
  return Number.isFinite(ms) ? beijingTime.format(ms) : '—'
}
const toggle = (ids:string[],id:string) => ids.includes(id)?ids.filter(v=>v!==id):[...ids,id]

function toggleHistory(id: string) {
  if (window.getSelection()?.toString()) return
  expanded.value = toggle(expanded.value,id)
}

let pendingRefresh: Promise<Snapshot | undefined> | undefined
async function refresh(initial = false, fresh = false) {
  // 页面恢复可见或操作完成时，先前的轮询可能仍持有旧排班和测试结果。
  if (fresh && pendingRefresh) await pendingRefresh
  return pendingRefresh ??= fetchSnapshot(initial).finally(() => { pendingRefresh = undefined })
}
async function fetchSnapshot(initial: boolean) {
  loading.value=true
  try {
    const next=await request<Snapshot>('snapshot')
    next.settings = { ...defaultLogTrigger(), ...next.settings }
    if (next.server_time_ms != null) {
      serverOffset = next.server_time_ms - Date.now()
      tick()
    }
    const previous = snapshot.value
    if (initial || !previous || (!logEditor.value?.pending &&
      JSON.stringify(draft, Object.keys(draft).sort()) === JSON.stringify(previous.settings, Object.keys(draft).sort()))) {
      Object.assign(draft, next.settings)
      draftRevision.value = next.settings_version
    }
    snapshot.value=next
    if(initial || !previous){
      if (!tabTouched) {
        const mode = next.settings.inspection_mode
        tab.value = mode
      }
      key.value=keyOptions.value.find(k => k.value === next.settings.client_key_id)?.value || keyOptions.value[0]?.value || ''
      group.value=next.settings.group_id
      model.value=next.settings.model
      effort.value=next.settings.effort
      if (next.settings.pelican_variant) variant.value = next.settings.pelican_variant
    }
    refreshError.value = ''
    return next
  } catch (e) { refreshError.value = (e as Error).message }
  finally { loading.value = false }
}
async function loadModels(id: string) {
  if (!id || pending.has(id)) return
  pending.add(id)
  delete modelErrors[id]
  try {
    const { models } = await request<{models:string[]}>('models', {client_key_id:id})
    modelLists[id] = models
    if (!models.length) modelErrors[id] = '当前 Key 未返回模型，可在搜索框输入自定义模型。'
  } catch (e) {
    modelErrors[id] = '模型列表读取失败，请点击刷新。' + (e as Error).message
  } finally { pending.delete(id) }
}
const activeKey = computed(() => tab.value === 'settings' ? draft.client_key_id : key.value)
watch(activeKey, id => void loadModels(id))
watch(tab, value => {
  expanded.value = []
  answerExpanded.value = []
  drawer.value = false
  if (value !== 'settings') return
  relayMounted.value = true
  relay.value?.refresh()
})
function reload() {
  error.value = notice.value = ''
  void refresh()
  void loadModels(activeKey.value)
  if (tab.value === 'settings') relay.value?.refresh()
}
async function save(confirmed = false) {
  if (!snapshot.value || saving.value || !logEditor.value?.valid) return
  logEditor.value.addCodes()
  if (!draft.disable_on_degraded) draft.sign_out_on_degraded = false
  if (draft.sign_out_on_degraded && !snapshot.value.settings.sign_out_on_degraded && !confirmed) {
    signOutDialog.value?.showModal()
    return
  }
  signOutDialog.value?.close()
  saving.value = true
  error.value = notice.value = ''
  try {
    const value = { ...draft }
    const result = await request<{version:number}>('settings',{expected_version:draftRevision.value,value,confirm_sign_out_all:confirmed})
    draftRevision.value = result.version
    snapshot.value.settings = value
    snapshot.value.settings_version = result.version
    notice.value = '巡检设置已保存'
    await refresh()
  } catch (e) { error.value = (e as Error).message }
  finally { saving.value = false }
}
async function setScheduling(a: Account, event: Event) {
  // 先保留原值，等 CPR 回读确认。失败或超时时不重复提交。
  const input = event.target as HTMLInputElement
  const enabled = input.checked
  input.checked = a.enabled
  if (busyAccount(a) || enabled === a.enabled) return
  switching.add(a.account_id)
  error.value = notice.value = ''
  try {
    const result = await request<{timer_update_failed?: boolean}>('scheduling', {
      account_id: a.account_id, expected_updated_at_ms: a.updated_at_ms, enabled,
    })
    const next = await refresh(false, true)
    const account = next?.accounts.find(item => item.account_id === a.account_id)
    if (!account || account.enabled !== enabled) {
      error.value = '启停结果未确认，请刷新核对账号状态'
      return
    }
    if (result.timer_update_failed) {
      error.value = '账号启停已生效，但未能保存旧计时的结束时间'
    } else {
      notice.value = enabled ? '账号已启用' : '账号已停用'
    }
  } catch (e) {
    error.value = (e as Error).message
    await refresh(false, true)
  } finally {
    switching.delete(a.account_id)
  }
}
const intervalTarget = shallowRef<{id: string; anchor: HTMLElement; original?: number}>()
const intervalAccount = computed(() => {
  const target = intervalTarget.value
  return target && snapshot.value?.accounts.find(a => a.account_id === target.id)
})
function openInterval(a: Account, event: MouseEvent) {
  intervalTarget.value = { id: a.account_id, anchor: event.currentTarget as HTMLElement, original: a.state.custom_interval_minutes }
}
async function saveInterval(minutes: number | null) {
  const account = intervalAccount.value
  if (!account || account.state.custom_interval_minutes !== intervalTarget.value?.original) {
    throw new Error('频率已在其他页面更改，请关闭面板后重新打开。')
  }
  error.value = notice.value = ''
  try {
    await request('inspection-interval', {account_id: account.account_id, expected_version: account.version, minutes})
  } catch (e) {
    await refresh(false, true)
    throw e
  }
  const updated = await refresh(false, true)
  const saved = updated?.accounts.find(a => a.account_id === account.account_id)
  if (!saved || (saved.state.custom_interval_minutes ?? null) !== minutes) {
    error.value = '频率已提交，请刷新核对最新计划。'
    return
  }
  notice.value = minutes === null ? '已恢复默认巡检频率' : '已设置为每 ' + minutes + ' 分钟巡检一次'
}
async function inspect(a:Account){error.value = notice.value = '';try{await request('account',{account_id:a.account_id,expected_version:a.version,enabled:a.state.inspection_enabled===false});await refresh()}catch(e){error.value=(e as Error).message}}
// 所有计时标签共享一个时钟，跟随宿主校时，不增加快照请求频率。
const clock = reactive({ now: Date.now() })
let serverOffset = 0
function tick() {
  if (!document.hidden) clock.now = Date.now() + serverOffset
}
function resumePage() {
  if (document.hidden) return
  tick()
  void refresh(false, true)
}
let timer: ReturnType<typeof setInterval>
let ticker: ReturnType<typeof setInterval>
onMounted(() => {
  window.addEventListener('scroll',trackScroll,{passive:true})
  void refresh(true)
  timer = setInterval(() => { if (!document.hidden) void refresh() }, 5000)
  ticker = setInterval(tick, 1000)
  document.addEventListener('visibilitychange', resumePage)
})
onUnmounted(() => {
  window.removeEventListener('scroll',trackScroll)
  clearTimeout(noticeTimeout)
  clearInterval(timer)
  clearInterval(ticker)
  document.removeEventListener('visibilitychange', resumePage)
})

// Account list and history display state.
const enabledOnly = ref(false)
const masked = ref(false)
watch(masked, value => { if (value) search.value = '' })
const answerExpanded = ref<string[]>([])

const displayAccounts = computed(() => orderForDisplay(visibleAccounts.value).map(account => ({
  account,
  state: stateOf(account,mode.value),
  recent: mode.value === 'pelican' ? lastPelican(account) : last(account),
  schedule: inspectionSchedule(account, snapshot.value?.settings, time),
  identity: accountIdentity(account, masked.value),
  signOut: activeSignOut(account),
  score: accuracy(results(account), model.value, effort.value),
})))
const selectableAccounts = computed(() => visibleAccounts.value.filter(a => a.enabled))
const allSelected = computed(() => selectableAccounts.value.length > 0 && selectableAccounts.value.every(a => activeSelection.value.includes(a.account_id)))
const someSelected = computed(() => !allSelected.value && selectableAccounts.value.some(a => activeSelection.value.includes(a.account_id)))
function selectAll(checked:boolean) {
  const ids = selectableAccounts.value.map(a => a.account_id)
  activeSelection.value = checked ? [...new Set([...activeSelection.value,...ids])] : activeSelection.value.filter(id => !ids.includes(id))
}
const resultKind = barKind
const resultLabel = (r?: Result) => barText[barKind(r)]
const resultIcon = (r: Result) => ({err:'alert',skip:'ban',ok:'check-circle',bad:'x-circle',idle:'clock'})[barKind(r)]
function statusText(a: Account, state: string) {
  if (state === 'disabled') return '降级已停用'
  if (!a.enabled) return '已停用'
  if (state === 'normal') return '巡检正常'
  if (a.first_inspection_pending) return '待首检'
  if (a.state.verdict === 'degraded') return '巡检降级'
  if (a.state.verdict === 'inconclusive') return '巡检无结论'
  return state === 'pending' ? '未测' : '暂无巡检结论'
}
const answerId = (a:Account,r:Result) => a.account_id + '.' + r.run_id + '.' + r.time
const variant = ref('original')

const plBatch = ref(false)
const plStop = ref(false)
const clearing = ref(false)
const pages = new Map<string, Promise<string>>()
const detail = ref<HTMLDialogElement>()
const clearDialog = ref<HTMLDialogElement>()
const activePage = shallowRef<{ account: Account; result: PelicanResult }>()
const lastPelican = (a: Account) => a.pelicans?.at(-1)
const pelicanHistory = (a: Account) => [...(a.pelicans || [])].reverse()
const variantLabel = (id: string) => snapshot.value?.pelican_variants.find(v => v.id === id)?.label || id
const activeSelection = computed({
  get: () => mode.value === 'pelican' ? plSelected.value : selected.value,
  set: (ids: string[]) => { if (mode.value === 'pelican') plSelected.value = ids; else selected.value = ids },
})
const targets = computed(() => batchTargets(visibleAccounts.value, activeSelection.value))
const batched = computed(() => mode.value === 'pelican' ? plBatch.value : batch.value)
const anyBatch = computed(() => batch.value || plBatch.value)
const validRuns = computed(() => mode.value === 'pelican' || (Number.isInteger(+runs.value) && +runs.value >= 1 && +runs.value <= 10))
function stopTests() { if(mode.value === 'pelican') plStop.value = true; else stopBatch.value = true }
const pelicanKind = (r?: PelicanResult) => !r ? 'idle' : r.status === 'completed' ? 'ok' : 'err'
const pelicanLabel = (r?: PelicanResult) => !r ? '尚未测试' : r.status === 'completed' ? '已生成' : '请求出错'
const pelicanIcon = (r?: PelicanResult) => !r ? 'clock' : r.status === 'completed' ? 'check-circle' : 'alert'

function loadPage(account: Account, result: PelicanResult) {
  const id = JSON.stringify([account.account_id, result.id])
  const cached = pages.get(id)
  if (cached) return cached
  const pending = request<{html:string}>('pelican-page', {account_id:account.account_id, record_id:result.id})
    .then(page => page.html)
    .catch(error => { pages.delete(id); throw error })
  pages.set(id, pending)
  return pending
}

function openPelican(anchor: HTMLElement, account: Account, result: PelicanResult) {
  const dialog = detail.value!
  const box = anchor.getBoundingClientRect()
  activePage.value = { account, result }
  dialog.style.setProperty('--pelican-anchor-x', `${box.left + box.width / 2}px`)
  dialog.style.setProperty('--pelican-anchor-y', `${box.top}px`)
  dialog.showModal()
}

async function testAccount(mode: InspectionMode, a: Account): Promise<Outcome> {
  if (busyAccount(a) || !a.enabled || (mode === 'pelican' && clearing.value)) {
    return { kind: 'skipped', reason: '账号正忙或已停用。' }
  }
  busy.value.push(a.account_id)
  try {
    const run_id = newRunId()
    const common = { account_id: a.account_id, client_key_id: key.value, run_id }
    if (mode !== 'pelican') {
      const count = Number(runs.value)
      await request(mode === 'tibo' ? 'tibo-run' : 'run', { ...common, model: model.value, effort: effort.value, runs: count })
      const latest = await refresh(false, true)
      const account = latest?.accounts.find(item => item.account_id === a.account_id)
      return questionOutcome(account && questionResults(account, mode), run_id, count)
    }
    const reply = await request<{ queued?: boolean; record?: PelicanResult }>('pelican-run', {
      ...common, model: model.value.trim(), effort: effort.value, variant: variant.value, async: true,
    })
    if (reply.queued) a.pelican_running = true
    await refresh(false, true)
    return reply.queued ? { kind: 'queued' } : recordOutcome(reply.record)
  } catch (e) {
    return { kind: 'failed', reason: e instanceof Error ? e.message : '测试请求失败，请检查宿主日志。' }
  } finally {
    busy.value = busy.value.filter(id => id !== a.account_id)
  }
}

function chooseInspection(a: Account) {
  const view = snapshot.value
  error.value = notice.value = ''
  if (!a.enabled || busyAccount(a) || !view) return
  if (view.settings_version == null || !view.settings.client_key_id) {
    error.value = '请先在设置中保存巡检方式和客户端 Key'
    return
  }
  chosen.value = {account:a, settings:{...view.settings}, revision:view.settings_version}
  inspectionDialog.value?.showModal()
}

async function inspectNow() {
  const choice = chosen.value
  if (!choice) return
  const a = choice.account
  if (busyAccount(a)) return
  inspecting.add(a.account_id)
  inspectionDialog.value?.close()
  error.value = notice.value = ''
  try {
    const reply = await request<{
      mode: InspectionMode; candy_review?: boolean; generated: boolean; verdict: 'normal' | 'degraded' | null; action?: DisableRecord
    }>('inspect-now', {
      account_id:a.account_id, expected_version:a.version, expected_updated_at_ms:a.updated_at_ms,
      expected_settings_version:choice.revision, confirmed:true,
    })
    const label = inspectionModeLabel(reply.mode) + (reply.candy_review ? ' → 糖果复核' : '')
    const outcome = reply.verdict === 'normal' ? '巡检正常' : reply.verdict === 'degraded' ? '巡检降级'
      : reply.generated ? '已生成并归档' : '本轮无结论，请展开账号查看记录'
    const action = reply.action
    const summary = [label, outcome, action && disableLabel(action), action && signOutLabel(action)].filter(Boolean).join(' · ')
    if (reply.verdict === 'normal' || reply.generated) notice.value = summary
    else error.value = summary
  } catch(e) {
    error.value = e instanceof Error ? e.message : '巡检结果未确认，请刷新查看记录'
  } finally {
    await refresh(false,true)
    inspecting.delete(a.account_id)
  }
}

async function runSingle(mode: InspectionMode, a: Account) {
  error.value = notice.value = ''
  const outcome = await testAccount(mode, a)
  if (outcome.reason) error.value = outcome.reason
}

async function runBatch(mode: InspectionMode) {
  const { active, stop, targets, label } = mode === 'pelican'
    ? { active: plBatch, stop: plStop, targets: batchTargets(visibleAccounts.value, plSelected.value), label: '批量鹈鹕测试' }
    : { active: batch, stop: stopBatch, targets: batchTargets(visibleAccounts.value, selected.value),
        label: mode === 'tibo' ? '批量 Tibo 检测' : '批量糖果测试' }
  if (active.value) return
  active.value = true
  stop.value = false
  error.value = notice.value = ''
  const outcomes: Outcome[] = []
  try {
    for (const target of targets) {
      if (stop.value) break
      const account = snapshot.value?.accounts.find(a => a.account_id === target.account_id)
      outcomes.push(account ? await testAccount(mode, account) : { kind: 'skipped' })
    }
    const summary = batchSummary(label, outcomes, targets.length - outcomes.length)
    if (summary.ok) notice.value = summary.text
    else error.value = summary.text
  } finally {
    active.value = false
  }
}

async function clearPelicans() {
  clearDialog.value?.close()
  error.value = notice.value = ''
  clearing.value = true
  try {
    await request('pelican-clear', {})
    pages.clear()
    await refresh()
    notice.value = '鹈鹕历史已清空'
  } catch (e) { error.value = (e as Error).message }
  finally { clearing.value = false }
}
</script>

<template>
  <ZConfigProvider :locale="zhHans">
    <main ref="viewport" :class="{ masked }" @scroll.passive="trackScroll">
      <header class="topbar">
        <div class="wrap nav">
          <div class="brand">
            <span class="logo"><UiIcon name="loader" /></span>
            <h1>Codex 降智测试</h1>
            <button class="live" :class="{online:snapshot?.settings.enabled}" @click="selectTab('settings')" :title="inspectionStatus">
              <i /> <span>{{ snapshot ? inspectionStatus : '正在同步' }}</span>
            </button>
          </div>
          <nav class="nav-row">
            <div class="segment tabs" role="tablist" aria-label="检测与设置">
              <button v-for="opt in [...inspectionModeOptions,{value:'settings',label:'设置'}]" :key="opt.value"
                :id="'tab-'+opt.value" role="tab" :aria-selected="tab===opt.value" :aria-controls="opt.value+'-panel'"
                @click="selectTab(opt.value)">{{ opt.label }}</button>
            </div>
            <button class="icon-button" :title="masked ? '取消脱敏' : '脱敏'" :aria-label="masked ? '取消脱敏' : '脱敏'" :aria-pressed="masked" @click="masked=!masked">
              <UiIcon :name="masked ? 'eye-off' : 'eye'" />
            </button>
            <button id="refresh" class="icon-button" aria-label="刷新账户和模型" title="刷新" :aria-busy="loading" @click="reload"><UiIcon name="refresh" /></button>
          </nav>
        </div>
      </header>
      <div class="wrap body-wrap">
        <div class="flashes">
          <div v-if="refreshError" class="global-flash" role="alert">读取账号和历史失败 · {{ refreshError }}</div>
          <div v-if="error" class="global-flash" role="alert"><UiIcon name="alert" /><span>{{ error }}</span><button aria-label="隐藏错误提示" @click="error=''">×</button></div>
          <div v-if="notice" class="global-flash success" role="status"><UiIcon name="check-circle" /><span>{{ notice }}</span><button aria-label="隐藏提示" @click="notice=''">×</button></div>
        </div>
        <div v-if="modelErrors[activeKey]" class="model-warning" role="alert">{{ modelErrors[activeKey] }}</div>
        <div v-if="!snapshot" class="card empty">{{ loading ? '正在读取账号和历史…' : '暂无数据，请刷新重试' }}</div>
        <section v-if="snapshot && tab!=='settings'" :id="mode+'-panel'" role="tabpanel" :aria-labelledby="'tab-'+mode">
          <div class="kpis" aria-label="账号概览">
            <button v-for="o in overview" :key="o.id" class="kpi card" :data-state="o.id"
              :aria-pressed="filter===o.id" @click="filterBy(o.id)">
              <span class="kpi-label">{{ o.label }}<UiIcon :name="o.icon" /></span>
              <span class="kpi-value"><b>{{ counts[o.id] }}</b>{{ o.hint }}
                <span v-if="o.id==='all'" class="breakdown">{{ counts.pro }} Pro · {{ counts.plus }} Plus</span>
              </span>
            </button>
          </div>
          <form id="toolbar" class="command card" @submit.prevent="runBatch(mode)">
            <div class="command-top">
              <label class="search"><UiIcon name="search" /><input v-model="search" type="search" placeholder="搜索账号名或邮箱" aria-label="搜索账号" @keydown.enter.prevent /></label>
              <div class="segment plans" aria-label="套餐">
                <button type="button" v-for="o in plans" :key="o.id" :aria-pressed="plan===o.id" @click="plan=o.id">{{ o.label }}</button>
              </div>
              <label class="switch only"><input v-model="enabledOnly" type="checkbox" role="switch" aria-label="仅启用" /><span>仅启用</span></label>
              <button class="chip" type="button" aria-controls="parameters" :aria-expanded="drawer" @click="drawer=!drawer" :title="summary">
                <UiIcon name="sliders" /><span class="chip-text">{{ summary }}</span><b>参数/题目</b><UiIcon name="chevron-right" class="chev" />
              </button>
              <button v-if="batched" type="button" class="btn danger bulk" @click="stopTests"><UiIcon name="square" />停止后续</button>
              <button v-else class="btn bulk" type="submit" :disabled="anyBatch || !key || !model.trim() || !validRuns || !!busy.length || !targets.length || clearing">
                <UiIcon name="play" />{{ activeSelection.length ? '测试所选' : '测试全部' }}<span>{{ targets.length }}</span>
              </button>
            </div>
            <div v-show="drawer" class="drawer" id="parameters">
              <label class="field">账号分组<select v-model="group" aria-label="账户分组" :disabled="anyBatch"><option v-for="g in groupOptions" :key="g.value" :value="g.value">{{ g.label }}</option></select></label>
              <ModelPicker v-model="model" :label="mode==='pelican' ? '鹈鹕测试模型' : '测试模型'" :disabled="anyBatch || !key" :models="modelLists[key] || []" :loading="pending.has(key)" />
              <label class="field">推理强度<select v-model="effort" aria-label="推理强度" :disabled="anyBatch"><option v-for="v in effortOptions" :key="v.value" :value="v.value">{{ v.label }}</option></select></label>
              <label v-if="mode==='pelican'" class="field">画面版本<select v-model="variant" aria-label="鹈鹕测试版本" :disabled="anyBatch"><option v-for="v in snapshot.pelican_variants" :key="v.id" :value="v.id">{{ v.label }}</option></select></label>
              <label v-else class="field">每账户次数<input v-model="runs" type="number" min="1" max="10" step="1" :disabled="anyBatch" aria-label="每账户次数" required /></label>
              <label class="field">客户端 Key<select v-model="key" :disabled="anyBatch" aria-label="客户端 Key"><option v-if="!keyOptions.length" value="">暂无可用 Key</option><option v-for="k in keyOptions" :key="k.value" :value="k.value">{{ k.label }}</option></select></label>
              <div class="prompt">
                <b v-if="mode==='tibo'">明确回答 True 即通过。{{ reviewRule }}</b>
                <b v-else-if="mode==='candy'">糖果题 · 答出 21 即通过</b>
                <b v-else>鹈鹕骑自行车 · 仅生成和归档画面，点击缩略图可放大</b>
                <pre>{{ mode==='pelican' ? snapshot.pelican_variants.find(v=>v.id===variant)?.prompt : mode==='tibo' ? snapshot.tibo_prompt : snapshot.prompt }}</pre>
              </div>
              <div v-if="mode!=='pelican'" class="legend">
                <span class="ok">答对</span><span class="bad">答错</span><span class="err">请求出错</span><span class="skip">已跳过</span><span class="ok dim">其他模型或强度</span>
                <small>正确率只统计当前模型与推理强度的有效回答。</small>
              </div>
              <p class="settings-note">普通测试只测当前题目，使用账号绑定的代理并消耗所选 Key 的用量。不会停用或登出账号。</p>
            </div>
            <p v-if="!validRuns" class="detail-warning">请在参数中填写 1～10 之间的整数。</p>
          </form>

          <div class="list-head">
            <label><input type="checkbox" aria-label="选择全部可测试账户" :checked="allSelected" :indeterminate="someSelected"
              :disabled="anyBatch || !selectableAccounts.length" @change="selectAll(($event.target as HTMLInputElement).checked)" />
              <span>匹配 <b>{{ visibleAccounts.length }}</b> / {{ counts.all }}</span></label>
            <span v-if="group" class="group-name">{{ groupOptions.find(o=>o.value===group)?.label || group }}</span>
            <button v-if="filterActive" @click="resetFilters">清除筛选</button>
            <button v-if="activeSelection.length" :disabled="anyBatch" @click="activeSelection=[]">取消已选 {{ activeSelection.length }}</button>
            <span class="spacer" />
            <span class="list-note">北京时间 · 点击账号查看历史</span>
            <button v-if="mode==='pelican'" class="clear" :disabled="plBatch || clearing || !!busy.length || snapshot.accounts.some(a => a.pelican_running) || !snapshot.accounts.some(lastPelican)" @click="clearDialog?.showModal()"><UiIcon name="trash" />清空鹈鹕历史</button>
          </div>
          <div v-if="!visibleAccounts.length" class="card empty">没有符合条件的账号 <button v-if="filterActive" @click="resetFilters">清除筛选</button></div>
          <div class="account-list" :key="mode" aria-label="账号测试结果">
            <article v-for="{account:a,identity,signOut,score,state,recent,schedule} in displayAccounts" :key="a.account_id"
              class="row card" :class="{open:expanded.includes(a.account_id),picture:mode==='pelican'}" :data-state="state">
              <div class="row-main" @click="toggleHistory(a.account_id)">
                <div class="identity">
                  <div class="name-line">
                    <div class="account-heading">
                      <label class="select-cell" @click.stop><input type="checkbox" :checked="activeSelection.includes(a.account_id)" :aria-label="'选择 '+identity.label" :disabled="!a.enabled || anyBatch" @change="activeSelection=toggle(activeSelection,a.account_id)" /></label>
                      <AccountName :identity="identity" :aria-expanded="expanded.includes(a.account_id)" :aria-controls="'history-'+a.account_id" />
                    </div>
                    <PlanBadge :name="a.plan_type" />
                  </div>
                  <span v-if="identity.email" class="account-email" :title="identity.email">{{ identity.email }}</span>
                  <div class="meta-line">
                    <span class="pill status" :class="state">{{ statusText(a,state) }}</span>
                    <time v-if="recent" :title="'最近检测 '+time(recent.time)+' 北京时间'">最近 {{ time(recent.time).slice(11,16) }}</time>
                    <span v-if="schedule.pause" class="pill duty-pause" :title="schedule.detail">
                      <UiIcon :name="a.schedule_duty === 'unknown' ? 'refresh' : 'moon'" />{{ schedule.pause }}
                    </span>
                    <span v-else-if="schedule.detail && a.next_inspection_at_ms" :title="schedule.detail" :class="{'next-custom':a.state.custom_interval_minutes}">
                      下次 {{ time(a.next_inspection_at_ms).slice(11,16) }}<span v-if="a.state.custom_interval_minutes" class="interval-note"> · 每{{ a.state.custom_interval_minutes }}m</span>
                    </span>
                    <span v-if="a.enabled && a.state.verdict==='degraded' && a.state.last_disable && a.state.last_disable.outcome!=='disabled'" class="detail-warning" :title="disableSummary(a.state.last_disable)">{{ disableLabel(a.state.last_disable) }}</span>
                  </div>
                  <SignOutTags v-if="signOut" :record="signOut" :clock="clock" :label="signOutLabel(signOut)" :summary="disableSummary(signOut)" />
                </div>
                <div class="latest">
                  <template v-if="recent">
                    <div class="latest-head">
                      <span v-if="mode==='pelican'" class="pill" :class="pelicanKind(lastPelican(a))"><UiIcon :name="pelicanIcon(lastPelican(a))" />{{ pelicanLabel(lastPelican(a)) }}</span>
                      <span v-else class="pill" :class="resultKind(last(a))"><UiIcon :name="resultIcon(last(a)!)" />{{ resultLabel(last(a)) }}</span>
                      <span class="mono ellipsis" :title="recent.model+' / '+recent.effort">{{ recent.model }} · {{ recent.effort }}</span>
                    </div>
                    <div class="metrics">
                      <span><UiIcon name="clock" />{{ ((recent.duration_ms || 0)/1000).toFixed(1) }}s</span>
                      <span title="输入 Token"><UiIcon name="arrow-down" />{{ recent.input_tokens ?? '—' }}</span>
                      <span title="输出 Token"><UiIcon name="arrow-up" />{{ recent.output_tokens ?? '—' }}</span>
                    </div>
                  </template>
                  <span v-else>{{ testing(a) ? '正在测试…' : a.first_inspection_pending && !schedule.pause ? '等待自动首检' : '暂无测试记录' }}</span>
                </div>
                <template v-if="mode!=='pelican'">
                  <div class="rate" :class="{poor:score.total && score.correct*2 < score.total}" :title="model+' · '+effort+' 正确率'">
                    <b>{{ score.label }}</b><small>{{ score.total ? score.correct+'/'+score.total : '暂无' }}</small>
                  </div>
                  <HealthBars :rows="results(a)" :account="a" :model="model" :effort="effort" :time="time" />
                </template>
                <div v-else class="thumb" :title="recent && inspectionOrigin(recent)">
                  <PelicanPreview v-if="lastPelican(a)?.status==='completed'" :key="lastPelican(a)!.id" :load="() => loadPage(a,lastPelican(a)!)" @open="openPelican($event,a,lastPelican(a)!)" />
                  <span v-else>{{ lastPelican(a)?.error || '暂无画面' }}</span>
                </div>
                <div class="controls" @click.stop>
                  <div class="switches">
                    <label class="switch" :title="a.enabled ? '停用此账号，停止分配请求' : '启用此账号，恢复分配请求'"><input type="checkbox" role="switch" :checked="a.enabled" :aria-label="identity.label+' 账号启用'" :disabled="busyAccount(a)" @change="setScheduling(a, $event)" />启用</label>
                    <label class="switch" title="所有检测方式共用该账号的巡检开关"><input type="checkbox" role="switch" :checked="a.state.inspection_enabled!==false" :disabled="busyAccount(a)" :aria-label="identity.label+' 自动巡检'" @change="inspect(a)" />巡检</label>
                  </div>
                  <div class="row-actions">
                    <button class="btn soft" :disabled="busyAccount(a) || !a.enabled || !key || !model.trim() || !validRuns || anyBatch || clearing" @click="runSingle(mode,a)">
                      <UiIcon :name="busyAccount(a) && !inspecting.has(a.account_id) ? 'loader' : 'play'" :class="{spin:busyAccount(a) && !inspecting.has(a.account_id)}" />{{ changing(a) ? '更新中' : testing(a) && !inspecting.has(a.account_id) ? '测试中' : '测试' }}
                    </button>
                    <button class="btn ghost" :disabled="busyAccount(a) || !a.enabled || clearing" :aria-label="identity.label+' 立即巡检'" :title="'按已保存的'+inspectionModeLabel(snapshot.settings.inspection_mode)+'设置巡检一次'" @click="chooseInspection(a)">
                      <UiIcon v-if="inspecting.has(a.account_id)" name="loader" class="spin" />{{ inspecting.has(a.account_id) ? '巡检中' : '立即巡检' }}
                    </button>
                    <div class="freq-slot">
                      <button class="freq-btn" type="button" :class="{'is-custom':a.state.custom_interval_minutes}"
                              :title="intervalTitle(a,snapshot.settings.plus_interval_minutes)" aria-haspopup="dialog"
                              :aria-label="identity.label+' 独立巡检频率，'+intervalTitle(a,snapshot.settings.plus_interval_minutes)"
                              :aria-expanded="intervalTarget?.id===a.account_id" @click="openInterval(a,$event)">
                        <UiIcon name="clock" /><span v-if="a.state.custom_interval_minutes">{{ a.state.custom_interval_minutes }}m</span>
                      </button>
                    </div>
                  </div>
                </div>
              </div>


              <section v-if="expanded.includes(a.account_id)" :id="'history-'+a.account_id" class="history-panel">
                <div class="history-title">
                  <b>{{ inspectionModeLabel(mode) }}历史记录</b>
                  <PlanBadge :name="a.plan_type" />
                  <span>{{ schedule.detail }}</span>
                  <span v-if="a.state.last_disable">{{ disableSummary(a.state.last_disable) }}</span>
                </div>
                <div v-if="mode!=='pelican'" class="result-history">
                  <div class="none" v-if="!results(a).length">暂无测试记录</div>
                  <article v-for="r in history(a)" :key="answerId(a,r)" class="history-card">
                    <div class="result-meta">
                      <time>{{ time(r.time) }}</time>
                      <InspectionOriginTag :record="r" />
                      <span v-if="r.inspection && r.inspection_stage && r.round_id" class="tag review-step" :title="reviewRule + ' 同轮编号 ' + r.round_id">{{ reviewLabel(a,r) }}</span>
                      <span v-if="r.admission_error" class="tag" :title="r.admission_error">已补测 1 次</span>
                    </div>
                    <div class="record-meta">
                      <span class="pill" :class="resultKind(r)">{{ resultLabel(r) }}</span>
                      <span>{{ r.model }} · {{ r.effort }}</span>
                      <span>{{ ((r.duration_ms || 0)/1000).toFixed(1) }}s</span>
                      <span>输入 {{ r.input_tokens ?? '—' }} · 输出 {{ r.output_tokens ?? '—' }} · 推理 {{ r.reasoning_tokens ?? '—' }}</span>
                      <button class="answer-toggle" type="button" :aria-expanded="answerExpanded.includes(answerId(a,r))" @click="answerExpanded=toggle(answerExpanded,answerId(a,r))">
                        {{ answerExpanded.includes(answerId(a,r)) ? '收起' : '展开详情' }}<UiIcon name="chevron-right" class="chev" />
                      </button>
                    </div>
                    <div class="answer-content" :class="{error:r.error}">
                      <template v-if="r.error">{{ r.error }}</template>
                      <ZMarkdown v-else-if="answerExpanded.includes(answerId(a,r))" :source="r.answer || ''" />
                      <span v-else class="answer-blurb">{{ r.answer }}</span>
                    </div>
                  </article>
                </div>
                <div v-else class="result-history">
                <div v-if="!a.pelicans?.length" class="none">暂无测试记录</div>
                <article v-for="r in pelicanHistory(a)" :key="r.id" class="history-card">
                  <div class="history-card-head record-meta">
                    <div class="result-meta"><span class="metric"><UiIcon name="calendar" />{{ time(r.time) }}</span><span class="tag">{{ variantLabel(r.variant) }}</span><span class="metric mono">{{ r.model }} / {{ r.effort }}</span><InspectionOriginTag :record="r" /></div>
                    <span class="metrics"><span class="metric" title="耗时"><UiIcon name="clock" />{{ ((r.duration_ms || 0)/1000).toFixed(1) }}s</span><span v-if="r.input_tokens != null" class="metric">输入 {{ r.input_tokens }}</span><span v-if="r.output_tokens != null" class="metric">输出 {{ r.output_tokens }}</span><span v-if="r.reasoning_tokens != null" class="metric">推理 {{ r.reasoning_tokens }}</span></span>
                  </div>
                  <div class="history-card-body"><PelicanPreview v-if="r.status==='completed'" :load="() => loadPage(a,r)" @open="openPelican($event,a,r)" /><span v-else class="detail-warning">{{ r.error || '未生成画面' }}</span></div>
                </article>
              </div>
            </section>
            </article>
          </div>
        <dialog ref="detail" class="result-dialog pelican-dialog" aria-labelledby="pelican-detail-title" @close="activePage=undefined" @click.self="detail?.close()">
          <div class="section-head result-dialog-head"><h2 id="pelican-detail-title">鹈鹕画面</h2><button class="btn ghost icon-button" type="button" aria-label="关闭画面" @click="detail?.close()"><UiIcon name="x" /></button></div>
          <div v-if="activePage" class="result-dialog-body">
            <div class="result-dialog-meta"><InspectionOriginTag :record="activePage.result" /> {{ variantLabel(activePage.result.variant) }} · {{ time(activePage.result.time) }} · {{ activePage.result.model }} / {{ activePage.result.effort }}<template v-if="activePage.result.duration_ms != null"> · {{ (activePage.result.duration_ms / 1000).toFixed(1) }}s</template></div>
            <PelicanPreview :key="activePage.account.account_id + ':' + activePage.result.id" full :load="() => loadPage(activePage!.account,activePage!.result)" />
          </div>
        </dialog>
        <dialog ref="clearDialog" class="confirm" aria-labelledby="pelican-clear-title" @click.self="clearDialog?.close()">
          <h2 id="pelican-clear-title">清空鹈鹕历史？</h2>
          <p>所有账户的鹈鹕记录和画面将被删除。</p>
          <div class="dialog-actions"><button class="btn ghost" type="button" autofocus @click="clearDialog?.close()">取消</button><button class="btn danger" type="button" @click="clearPelicans">确认清空</button></div>
        </dialog>
      </section>
      <section v-if="snapshot" v-show="tab==='settings'" id="settings-panel" role="tabpanel" aria-labelledby="tab-settings">
        <div class="panel-intro"><p>中转网关为可选服务，手动测试无需接入。以下时间均为北京时间。</p></div>
        <form class="settings-form" @submit.prevent="save()">
          <section class="card settings-card"><div class="settings-card-header"><h2>自动巡检策略</h2><label class="switch"><input v-model="draft.enabled" type="checkbox" role="switch" aria-label="自动巡检" /><span>{{ draft.enabled ? '已开启' : '已关闭' }}</span></label></div><div class="settings-card-body settings-grid">
            <div class="field settings-span">
              <span>巡检方式</span>
              <p class="settings-note">三个页面共用巡检设置。切换页面不会改变巡检方式，修改后请保存。</p>
              <div class="mode-selector" role="radiogroup" aria-label="巡检检测方式">
                <button v-for="opt in inspectionModeOptions" :key="opt.value" type="button" class="mode-option" :class="{active: draft.inspection_mode === opt.value}" role="radio" :aria-checked="draft.inspection_mode === opt.value" @click="draft.inspection_mode = opt.value">{{ opt.label }}</button>
              </div>

              <ol v-if="draft.inspection_mode==='tibo'" class="flow">
                <li><b>1</b><div>Tibo 测 3 次<small>答对 True 即通过</small></div></li>
                <li><b>2</b><div>糖果复核 3 次<small>答对 21 即通过</small></div></li>
                <li><b>3</b><div>{{ !draft.disable_on_degraded ? '仅记录降级' : draft.sign_out_on_degraded ? '停用 + 登出 + 计时' : '停用账号' }}<small>仅两阶段全部答错</small></div></li>
              </ol>
              <p class="settings-note" aria-live="polite">
                <template v-if="draft.inspection_mode === 'tibo'">每阶段最多 3 次，答错立即重试。{{ reviewStop }}</template>
                <template v-else-if="draft.inspection_mode === 'candy'">使用糖果题自动巡检：首次答对（输出 21）即结束本轮并标记正常，连续达到测试次数仍答错则标记降级，请求失败不判降级。</template>
                <template v-else>使用鹈鹕绘图自动巡检：每轮按所选版本和模型生成 1 次鹈鹕 SVG/HTML 画面并归档至「鹈鹕」页面，供人工检查。鹈鹕不自动评分，也不会停用账号。</template>
              </p>
            </div>
            <div v-if="draft.inspection_mode === 'tibo'" class="field">
              <span>每账号每轮上限（固定）</span>
              <strong>最多 6 次，按同轮编号关联</strong>
              <p class="settings-note">两阶段共用模型、推理强度和客户端 Key。历史分开记录，可按同轮编号核对。</p>
            </div>
            <label v-else-if="draft.inspection_mode === 'candy'" class="field">
              <span>每账号每轮最多测试次数</span>
              <input v-model.number="draft.max_tests_per_account" type="number" min="1" max="10" required aria-label="每账号每轮最多测试次数" />
            </label>
            <label v-else class="field"><span>鹈鹕测试版本</span><span class="native-select"><select v-model="draft.pelican_variant" aria-label="巡检鹈鹕版本"><option v-for="v in snapshot.pelican_variants" :key="v.id" :value="v.id">{{ v.label }}</option></select></span></label>
            <label class="field"><span>账户分组</span><span class="native-select"><select v-model="draft.group_id" aria-label="巡检账户分组"><option v-for="g in groupOptions" :key="g.value" :value="g.value">{{ g.label }}</option></select></span></label>
          </div></section>

          <LogTriggerCard ref="logEditor" v-model:enabled="draft.log_trigger_enabled" v-model:codes="draft.log_trigger_codes"
            v-model:minutes="draft.log_trigger_cooldown_minutes" :auto="draft.enabled" :saved="snapshot.settings"
            :status="snapshot.log_trigger_status" :saving="saving" />
          <section v-if="draft.inspection_mode !== 'pelican'" class="card settings-card">
            <div class="settings-card-header"><h2>风险处置</h2><span class="meta">停用与登出</span></div>
            <div class="settings-card-body settings-grid">
            <div class="settings-span disable-option">
              <label class="switch"><input v-model="draft.disable_on_degraded" type="checkbox" role="switch" @change="!draft.disable_on_degraded && (draft.sign_out_on_degraded = false)" /><span>降级时停用账号</span></label>
              <p class="settings-note" aria-live="polite">
                <template v-if="draft.disable_on_degraded">自动巡检或「立即巡检」判定降级后，CPR 会停止向该账号分配请求。账号记录保留，可在列表中手动启用。即使是最后一个可用账号也会停用。</template>
                <template v-else>只记录巡检结果，账号保持启用。</template>
                手动测试、超时和无结论的请求都不会停用账号。
              </p>
            </div>
            <div class="settings-span disable-option device-risk" :class="{ 'sign-out-active': draft.sign_out_on_degraded }">
              <label class="switch">
                <input v-model="draft.sign_out_on_degraded" type="checkbox" role="switch" :disabled="!draft.disable_on_degraded" aria-describedby="sign-out-note" />
                <span>降级时登出全部设备</span>
              </label>
              <p id="sign-out-note" class="settings-note">
                <template v-if="!draft.disable_on_degraded">请先开启「降级时停用账号」。</template>
                仅限 OpenAI OAuth 账号。自动巡检或「立即巡检」确认降级并停用成功后，立即请求登出该账号的全部设备，包括当前设备。最多需 30 分钟生效，CPR 可能需要重新授权。手动测试和手动停用不会触发。
              </p>
            </div>
          </div></section>
          <section class="card settings-card">
            <div class="settings-card-header"><h2>调度频率与时段</h2><span class="meta">北京时间</span></div>
            <div class="settings-card-body settings-grid">
            <p class="settings-note settings-span">在账号行最右侧点击时钟，可设独立间隔（1～1440 分钟），优先于以下套餐规则。自动巡检优先使用中转网关的开放时段。无法读取网关时，使用插件的备用巡检时段。</p>
            <label class="field">
              <span>Plus 巡检间隔（分钟）</span>
              <input v-model.number="draft.plus_interval_minutes" type="number" min="1" step="1" required
                     aria-label="Plus 巡检间隔（分钟）" aria-describedby="plus-interval-note" />
              <span id="plus-interval-note" class="settings-note">默认 30 分钟。保存后，跟随默认的 Plus 账号从各自上轮结束时重新计算。</span>
            </label>
            <div class="field">
              <span>Pro 和其他套餐</span>
              <input value="随机 30～60 分钟" readonly aria-label="Pro 和其他套餐巡检间隔" />
              <p class="settings-note">下轮最早从下一个北京时间整点开始。</p>
            </div>
            <div class="field settings-span">
              <span>号池排班 · 自动跟随 CPR</span>
              <p class="settings-note">休班或达到排班额度提前下班时，自动巡检暂停，不新增测试记录。复班后在开放时段按原计划继续。排班变更自动同步，无需重启插件。</p>
            </div>
            <div class="field settings-span">
              <span>新号自动首检</span>
              <p class="settings-note">网页和管理员 API 导入的新号都能自动首检。开放时段内约每 5 秒检查一次，符合排班条件后，目标在 15 秒内开始。</p>
              <p v-if="draft.inspection_mode !== 'pelican'" class="settings-note">同一轮答错会立即重试，答对即结束。手动测试不影响巡检计时。</p>
            </div>
          </div></section>
          <section class="card settings-card"><div class="settings-card-header"><h2>模型与 Key</h2></div><div class="settings-card-body settings-grid"><label class="field"><span>客户端 Key</span><span class="native-select"><select v-model="draft.client_key_id" aria-label="巡检客户端 Key"><option v-if="!keyOptions.length" value="">暂无可用 Key</option><option v-for="k in keyOptions" :key="k.value" :value="k.value">{{ k.label }}</option></select></span></label>
              <label class="field"><span>推理强度</span><span class="native-select"><select v-model="draft.effort" aria-label="巡检推理强度"><option v-for="v in effortOptions" :key="v.value" :value="v.value">{{ v.label }}</option></select></span></label>
              <ModelPicker v-model="draft.model" class="settings-span" label="巡检模型" :models="modelLists[draft.client_key_id] || []" :loading="pending.has(draft.client_key_id)" :disabled="!draft.client_key_id || saving" />
              <p class="settings-note settings-span">每个账号使用账号管理中绑定的代理。已停用的账号不参与测试，可在列表中直接重新启用。</p>
          </div></section>
          <div class="settings-save"><span role="status" class="meta">{{ saving ? '正在保存…' : '' }}</span><button class="btn" type="submit" :disabled="saving || !logEditor?.valid || !draft.client_key_id || !draft.model.trim()"><UiIcon :name="saving ? 'loader' : 'save'" :class="{spin:saving}" />保存巡检设置</button></div>
        </form>
        <RelayHours v-if="relayMounted" ref="relay" class="relay-card" :fallback="snapshot.settings" @updated="refresh()" />
        <dialog ref="signOutDialog" class="confirm" aria-labelledby="sign-out-title" aria-describedby="sign-out-impact" @click.self="signOutDialog?.close()">
          <h2 id="sign-out-title">开启自动登出全部设备？</h2>
          <p id="sign-out-impact">自动巡检和「立即巡检」确认降级并停用 OpenAI OAuth 账号后，会请求登出该账号的全部设备，包括当前设备。自动巡检不会另行询问。设备可能需要重新登录，CPR 也可能需要重新授权。</p>
          <div class="dialog-actions">
            <button class="btn ghost" type="button" autofocus @click="signOutDialog?.close()">取消</button>
            <button class="btn danger" type="button" @click="save(true)">确认开启并保存</button>
          </div>
        </dialog>
      </section>
      <IntervalPanel v-if="snapshot && intervalTarget && intervalAccount" :anchor="intervalTarget.anchor"
        :account="intervalAccount" :label="accountIdentity(intervalAccount,masked).label" :settings="snapshot.settings"
        :save="saveInterval" @close="intervalTarget=undefined" />
      <dialog ref="inspectionDialog" class="confirm inspect-confirm" aria-labelledby="inspect-heading"
              @close="chosen=undefined" @click.self="inspectionDialog?.close()">
        <template v-if="chosen">
          <h2 id="inspect-heading">立即巡检 · {{ inspectionModeLabel(chosen.settings.inspection_mode) }}</h2>
          <strong>{{ accountIdentity(chosen.account,masked).label }}</strong>
          <p>按已保存的设置执行一轮，跳过时间和参与限制。结束后重新计算下次巡检时间，不更改自动巡检开关。</p>
          <p v-if="chosen.settings.inspection_mode === 'tibo'">{{ reviewRule }}{{ reviewStop }}</p>
          <p v-if="chosen.settings.inspection_mode === 'pelican'">本轮只生成并归档图像，不会停用账号。</p>
          <p v-else-if="chosen.settings.disable_on_degraded" class="detail-warning">确认降级后将停用此账号，即使它是最后一个可用账号。<template v-if="chosen.settings.sign_out_on_degraded">停用成功后还会请求登出该 OAuth 账号的全部设备，包括当前设备，可能需要重新授权。</template></p>
          <p v-else>本轮只记录结果，不会停用账号。</p>
          <div class="dialog-actions">
            <button class="btn ghost" type="button" autofocus @click="inspectionDialog?.close()">取消</button>
            <button class="btn" type="button" :disabled="busyAccount(chosen.account)" @click="inspectNow">开始巡检</button>
          </div>
        </template>
      </dialog>

      </div>
      <button v-if="back" class="icon-button back-top" aria-label="回到顶部" title="回到顶部" @click="toTop"><UiIcon name="arrow-up" /></button>
    </main>
  </ZConfigProvider>
</template>
