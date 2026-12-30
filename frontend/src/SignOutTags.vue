<script setup lang="ts">
import { computed, ref, useId } from 'vue'
import { ZPopover } from '@codex-proxy/ui'
import type { DisableRecord } from './api'
import { degradationDuration, degradationStart } from './degradationTime'
import UiIcon from './UiIcon.vue'

const props = defineProps<{
  record: DisableRecord
  clock: { now: number }
  label: string
  summary: string
}>()
const start = computed(() => degradationStart(props.record))
const duration = computed(() => start.value && degradationDuration(start.value.ms, props.clock.now))
const anchor = ref<HTMLElement>()
const tipId = useId()
const show = ref(false)
</script>

<template>
  <span class="sign-out-tags">
    <span class="tag sign-out-status" :class="{ warn: record.sign_out !== 'requested' }" :title="summary">{{ label }}</span>
    <span v-if="duration" ref="anchor" class="tag degradation-time" tabindex="0"
          :aria-describedby="show ? tipId : undefined"
          @mouseenter="show = true" @mouseleave="show = false"
          @focus="show = true" @blur="show = false" @keydown.esc="show = false">
      <UiIcon name="clock" />{{ duration.label }}
    </span>
    <ZPopover v-if="show && anchor && start && duration" :model-value="true"
              :reference-element="anchor" role="tooltip" placement="top"
              class="result-popover-host" transition="instant" @update:model-value="show = $event">
      <template #reference></template>
      <div :id="tipId" class="result-preview duration-tip">
        <strong>已持续 {{ duration.full }}</strong>
        <div>开始计时 {{ start.date }}（北京时间）</div>
        <div v-if="start.legacy">旧记录按停用时间计算</div>
      </div>
    </ZPopover>
  </span>
</template>
