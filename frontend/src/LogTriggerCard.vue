<script setup lang="ts">
import { computed, ref } from 'vue'
import { parseCodes, validCooldown } from './logTrigger'
import type { Settings, Snapshot } from './api'
import UiIcon from './UiIcon.vue'

const props = defineProps<{
  auto: boolean; saved: Settings; saving: boolean; status?: Snapshot['log_trigger_status']
}>()
const enabled = defineModel<boolean>('enabled', { required: true })
const codes = defineModel<string[]>('codes', { required: true })
const minutes = defineModel<number>('minutes', { required: true })
const entry = ref('')
const pending = computed(() => !!entry.value.trim())
const parsed = computed(() => parseCodes(codes.value, entry.value))
const valid = computed(() => !!parsed.value.codes && validCooldown(minutes.value))
const inactive = computed(() => !enabled.value || props.saving)

// Replace the list instead of mutating the saved snapshot through a shared array.
function addCodes() {
  if (!parsed.value.codes || !pending.value) return
  codes.value = parsed.value.codes
  entry.value = ''
}

function toggle(event: Event) {
  const checked = (event.target as HTMLInputElement).checked
  // A partial edit must not prevent an operator from switching the trigger off.
  if (!checked) {
    if (parsed.value.codes) codes.value = parsed.value.codes
    else if (!codes.value.length) codes.value = [...props.saved.log_trigger_codes]
    entry.value = ''
    if (!validCooldown(minutes.value)) minutes.value = props.saved.log_trigger_cooldown_minutes
  }
  enabled.value = checked
}

function enter(event: KeyboardEvent) {
  if (event.isComposing) return
  event.preventDefault()
  addCodes()
}

defineExpose({ valid, pending, addCodes })
</script>

<template>
  <section class="card settings-card log-trigger-card" aria-labelledby="log-heading">
    <div class="settings-card-header">
      <h2 id="log-heading">请求日志触发</h2>
      <label class="switch">
        <input type="checkbox" role="switch" aria-label="请求日志触发" :checked="enabled" :disabled="saving" @change="toggle" />
        <span>{{ enabled ? '已开启' : '已关闭' }}</span>
      </label>
    </div>
    <div class="settings-card-body settings-grid">
      <div class="settings-span">
        <p class="settings-note">业务请求命中任一规则时，优先按巡检策略检测对应账号。仅看新增日志，忽略插件自己的请求。休班、夜间暂停或正在检测的账号会跳过。</p>
        <p v-if="enabled && !auto" class="settings-note log-inactive">开启自动巡检后生效。</p>
        <p v-else-if="enabled && status === 'unavailable'" role="status" class="settings-note log-status-warning">暂时无法读取 CPR 错误日志，定时巡检仍按原计划执行。</p>
      </div>
      <div class="field">
        <label for="log-code-input">错误码或 HTTP 状态码</label>
        <div class="log-code-row">
          <input id="log-code-input" v-model="entry" type="text" autocapitalize="off" autocomplete="off" spellcheck="false"
            :disabled="inactive" :aria-invalid="!!parsed.error" aria-describedby="log-code-note" placeholder="输入后按回车添加" @keydown.enter="enter" />
          <button class="btn soft log-code-add" type="button" :disabled="inactive || !pending || !!parsed.error" @click="addCodes">添加</button>
        </div>
        <div v-if="codes.length" class="log-code-list">
          <span v-for="code in codes" :key="code" class="log-code-chip">
            <code>{{ code }}</code>
            <button type="button" :disabled="inactive" :aria-label="'移除 '+code" @click="codes = codes.filter(c => c !== code)">
              <UiIcon name="x" />
            </button>
          </span>
        </div>
        <p id="log-code-note" class="settings-note" aria-live="polite">
          <span v-if="parsed.error" class="log-code-error">{{ parsed.error }}</span>
          <template v-else>逗号或空格分隔，最多 32 项。完整匹配，忽略大小写。</template>
        </p>
      </div>
      <label class="field" for="log-cooldown">
        <span>单账号冷却时间（分钟）</span>
        <input id="log-cooldown" type="number" :value="Number.isFinite(minutes) ? minutes : ''" @input="minutes = ($event.target as HTMLInputElement).valueAsNumber" inputmode="numeric" min="1" max="1440" step="1" required
          :disabled="inactive" :aria-invalid="!validCooldown(minutes)" aria-describedby="log-cooldown-note" />
        <span id="log-cooldown-note" class="settings-note" aria-live="polite">
          <span v-if="!validCooldown(minutes)" class="log-cooldown-error">请输入 1～1440 的整数分钟。</span>
          <template v-else>默认 15 分钟。冷却期间，同一账号不会因其他错误再次插队。巡检结束后按原频率重新计时。</template>
        </span>
      </label>
    </div>
  </section>
</template>

<style scoped>
.log-status-warning { margin-top:6px; padding:7px 10px; border-radius:8px; color:var(--warn-ink); background:var(--warn-soft) }
.log-inactive { margin-top:4px; color:var(--rest-ink) }
.log-code-row,.log-code-list,.log-code-chip { display:flex; align-items:center; gap:7px }
.log-code-row .btn { min-height:40px }
.log-code-list { flex-wrap:wrap; gap:6px; margin-top:4px }
.log-code-chip { gap:2px; max-width:100%; padding-left:9px; border-radius:8px; background:var(--accent-soft); color:var(--ok-ink) }
.log-code-chip code { min-width:0; overflow-wrap:anywhere; font:500 12px/1.45 ui-monospace,monospace; user-select:text }
.log-code-chip button { display:grid; place-items:center; flex:none; width:30px; height:30px; border-radius:8px }
.log-code-chip .icon { width:14px; height:14px }
.log-code-error,.log-cooldown-error { color:var(--bad-ink) }
@media (hover: hover) and (pointer: fine) {
  .log-code-chip button:not(:disabled):hover { background:var(--accent-soft) }
}
@media (pointer: coarse) {
  .log-code-chip button { width:38px; height:38px }
  .log-code-row .btn { min-height:42px }
}
</style>
