<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import type { Account, Settings } from './api'
import { defaultRule, inactiveReason, parseMinutes, presets } from './inspectionInterval'
import UiIcon from './UiIcon.vue'

const props = defineProps<{
  account: Account
  settings: Settings
  label: string
  anchor: HTMLElement
  save: (minutes: number | null) => Promise<void>
}>()
const emit = defineEmits<{ close: [] }>()
const dialog = ref<HTMLDialogElement>()
const current = computed(() => props.account.state.custom_interval_minutes)
const draft = ref(String(current.value ?? 20))
const minutes = computed(() => parseMinutes(draft.value))
const warning = computed(() => inactiveReason(props.account, props.settings))
const saving = ref(false)
const failure = ref('')

function close() {
  if (!saving.value) dialog.value?.close()
}
async function submit(value: number | null | undefined) {
  if (saving.value || value === undefined) return
  failure.value = ''
  saving.value = true
  try {
    await props.save(value)
    dialog.value?.close()
  } catch (e) {
    failure.value = (e as Error).message
  } finally {
    saving.value = false
  }
}

// 使用浏览器可见高度，兼容 CPR 内嵌滚动容器和手机键盘占用的空间。
const mobile = matchMedia('(max-width: 768px)')
const viewport = window.visualViewport
function position() {
  const el = dialog.value
  if (!el || !props.anchor.isConnected) return close()
  const top = viewport?.offsetTop ?? 0
  const height = Math.min(viewport?.height ?? innerHeight, document.querySelector('main')?.clientHeight || innerHeight)
  el.style.maxHeight = Math.max(0, height - 24) + 'px'
  if (mobile.matches) {
    el.style.left = ''
    el.style.top = top + height - el.offsetHeight - 12 + 'px'
    el.style.transformOrigin = ''
    return
  }
  const a = props.anchor.getBoundingClientRect()
  const above = a.bottom + 8 + el.offsetHeight > top + height - 12 && a.top - top > top + height - a.bottom
  const y = above ? a.top - el.offsetHeight - 8 : a.bottom + 8
  el.style.left = Math.max(12, Math.min(a.right - el.offsetWidth, innerWidth - el.offsetWidth - 12)) + 'px'
  el.style.top = Math.max(top + 12, Math.min(y, top + height - el.offsetHeight - 12)) + 'px'
  el.style.transformOrigin = above ? 'bottom right' : 'top right'
}
const observer = new ResizeObserver(position)
onMounted(() => {
  const el = dialog.value!
  el.showModal()
  position()
  observer.observe(el)
  observer.observe(props.anchor)
  window.addEventListener('resize', position)
  document.addEventListener('scroll', position, true)
  viewport?.addEventListener('resize', position)
  viewport?.addEventListener('scroll', position)
})
onUnmounted(() => {
  observer.disconnect()
  window.removeEventListener('resize', position)
  document.removeEventListener('scroll', position, true)
  viewport?.removeEventListener('resize', position)
  viewport?.removeEventListener('scroll', position)
  dialog.value?.close()
})
</script>

<template>
  <Teleport to="body">
    <dialog ref="dialog" class="freq-popover" id="frequency-panel" aria-labelledby="freq-heading" aria-describedby="freq-account freq-rule"
            @click.self="close" @cancel.prevent="close" @close="emit('close')">
      <form class="freq-form" @submit.prevent="submit(minutes)">
        <div class="sheet-handle" />
        <header>
          <div>
            <h2 id="freq-heading">独立巡检频率
              <span v-if="current" class="pill ok">已独立设置</span>
              <span v-else>跟随默认</span>
            </h2>
            <div id="freq-account" class="ellipsis" :title="label">{{ label }}</div>
          </div>
          <button type="button" class="freq-close" aria-label="关闭巡检频率面板" :disabled="saving" @click="close"><UiIcon name="x" /></button>
        </header>
        <div id="freq-rule">
          默认规则为{{ defaultRule(account.plan_type, settings.plus_interval_minutes) }}
          <div v-if="warning" class="freq-warning"><UiIcon name="alert" />{{ warning }}</div>
        </div>
        <div class="freq-label">快捷选择</div>
        <div class="preset-grid">
          <button v-for="m in presets" :key="m" type="button" :aria-pressed="minutes === m" :disabled="saving"
                  @click="draft=String(m)">{{ m }}m</button>
        </div>
        <label class="custom-input-row">
          固定每
          <input v-model="draft" type="text" inputmode="numeric" enterkeyhint="done" autocomplete="off"
                 aria-label="独立巡检间隔（分钟）" aria-describedby="freq-help" :aria-invalid="minutes === undefined"
                 :disabled="saving" placeholder="1～1440" />
          分钟一次
        </label>
        <p id="freq-help" :class="{invalid: minutes === undefined}">
          {{ minutes === undefined ? '请输入 1～1440 之间的整数分钟。' : '保存后从上轮结束时间重算下次巡检，夜间仍遵守暂停时段。' }}
        </p>
        <p v-if="failure" role="alert" class="invalid">{{ failure }}</p>
        <footer>
          <button type="button" class="freq-reset" :disabled="saving || !current" @click="submit(null)">恢复默认</button>
          <button type="button" class="btn ghost" :disabled="saving" @click="close">取消</button>
          <button type="submit" class="btn" :disabled="saving || minutes === undefined">{{ saving ? '保存中' : '保存' }}</button>
        </footer>
      </form>
    </dialog>
  </Teleport>
</template>
