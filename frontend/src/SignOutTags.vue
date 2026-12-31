<script setup lang="ts">
import { computed } from 'vue'
import type { DisableRecord } from './api'
import { degradationDuration, degradationStart } from './degradationTime'
import UiIcon from './UiIcon.vue'
import HintPanel from './HintPanel.vue'
import { useHint } from './useHint'

const props = defineProps<{
  record: DisableRecord
  clock: { now: number }
  label: string
  summary: string
}>()
const start = computed(() => degradationStart(props.record))
const duration = computed(() => start.value && degradationDuration(start.value.ms, props.clock.now))
const { anchor, peek, leave, pin, close } = useHint()
</script>
<template>
  <div class="sign-out-tags" @click.stop>
    <button type="button" class="degraded-strip" :class="{ 'degradation-time': duration }"
      @mouseenter="peek" @mouseleave="leave" @focus="peek" @blur="leave" @click="pin">
      <span>{{ record.sign_out === 'requested' ? '已提交全部设备登出' : label }}</span>
      <span v-if="duration" class="elapsed"><UiIcon name="clock" />{{ duration.label }}</span>
    </button>
    <HintPanel v-if="anchor" :anchor="anchor" @close="close">
      <template v-if="duration && start">
        <strong>已持续 {{ duration.full }}</strong>
        <div class="hint-meta">开始计时 {{ start.date }}（北京时间）</div>
        <div v-if="start.legacy" class="hint-meta">旧记录按停用时间计算</div>
      </template>
      <div v-else>{{ summary }}</div>
    </HintPanel>
  </div>
</template>
