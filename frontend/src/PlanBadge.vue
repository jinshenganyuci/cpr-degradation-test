<script setup lang="ts">
import { computed } from 'vue'
import { displayPlan } from './accountOrder'

const props = defineProps<{ name?: string | null }>()
const plan = computed(() => displayPlan(props.name))
</script>

<template>
  <span class="plan-badge" :class="plan.badge" :title="plan.label">
    <span class="ellipsis">{{ plan.label }}</span>
  </span>
</template>
