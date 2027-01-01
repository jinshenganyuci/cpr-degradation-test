<script setup lang="ts">
import { computed, watch } from 'vue'
import type { Account, Result } from './api'
import { barKind, barText, slots } from './overview'
import { reviewLabel } from './runFeedback'
import { useHint } from './useHint'
import HintPanel from './HintPanel.vue'
import InspectionOriginTag from './InspectionOriginTag.vue'
import { inspectionOrigin } from './logTrigger'

const props = defineProps<{ rows: Result[], account: Account, model: string, effort: string, time: (value?: string) => string }>()
const bars = computed(() => slots(props.rows))
const { anchor, peek, leave, pin, close } = useHint()
const active = computed(() => anchor.value && bars.value[Number(anchor.value.dataset.index)])
watch(() => active.value?.run_id, (next, prev) => { if (prev && prev !== next) close() })
</script>
<template>
  <div class="spark" @click.stop>
    <div class="spark-label"><span>最近 20 次</span><span>{{ Math.min(20, rows.length) }} 条</span></div>
    <div class="bars">
      <template v-for="(r,i) in bars" :key="i">
        <button v-if="r" type="button" class="mark-hit" :class="[barKind(r), { dim:r.model !== model || r.effort !== effort }]"
          :data-index="i" :aria-label="time(r.time) + ' ' + r.model + ' ' + barText[barKind(r)] + ' ' + inspectionOrigin(r)"
          @mouseenter="peek" @mouseleave="leave" @focus="peek" @blur="leave" @click="pin"><i /></button>
        <span v-else class="blank-bar" aria-hidden="true" />
      </template>
    </div>
    <HintPanel v-if="anchor && active" :anchor="anchor" :key="active.run_id" @close="close">
      <div class="hint-title"><span class="pill" :class="barKind(active)">{{ barText[barKind(active)] }}</span>{{ time(active.time) }} 北京时间</div>
      <div class="hint-meta">{{ active.model }} · {{ active.effort }} · {{ ((active.duration_ms || 0)/1000).toFixed(1) }}s</div>
      <div class="hint-meta">输入 {{ active.input_tokens ?? '—' }} · 输出 {{ active.output_tokens ?? '—' }}</div>
      <div v-if="active.inspection" class="hint-meta"><InspectionOriginTag :record="active" /> {{ reviewLabel(account,active) }}</div>
      <p class="hint-text">{{ active.error || active.answer || '暂无回答' }}</p>
    </HintPanel>
  </div>
</template>
