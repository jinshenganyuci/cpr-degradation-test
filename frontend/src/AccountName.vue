<script setup lang="ts">
import type { accountIdentity } from './accountIdentity'
import UiIcon from './UiIcon.vue'

defineProps<{ identity: ReturnType<typeof accountIdentity> }>()
</script>

<template>
  <button class="toggle" type="button" :title="identity.label" :aria-label="identity.label">
    <UiIcon name="chevron-right" class="chev" />
    <span class="account-title">{{ identity.title }}</span>
  </button>
</template>
