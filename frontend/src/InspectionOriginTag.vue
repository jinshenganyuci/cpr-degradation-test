<script setup lang="ts">
import type { InspectionOrigin } from './api'
import { inspectionOrigin } from './logTrigger'

defineProps<{ record: InspectionOrigin }>()
</script>

<template>
  <span v-if="record.inspection" class="tag inspection-origin" :class="{ 'from-log': record.inspection_trigger === 'log' }">{{ inspectionOrigin(record) }}</span>
</template>

<style scoped>
.inspection-origin { overflow-wrap:anywhere; vertical-align:middle }
.inspection-origin.from-log { color:var(--rest-ink); background:var(--rest-soft); user-select:text; -webkit-user-select:text }
</style>
