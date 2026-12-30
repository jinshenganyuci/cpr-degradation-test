<script setup lang="ts">
import type { accountIdentity } from './accountIdentity'
import UiIcon from './UiIcon.vue'

defineProps<{ identity: ReturnType<typeof accountIdentity> }>()
</script>

<template>
  <button class="toggle" type="button" :title="identity.label" :aria-label="identity.label">
    <UiIcon name="chevron-right" class="chev" />
    <span class="name">
      <span class="account-title">{{ identity.title }}</span>
      <span v-if="identity.email" class="account-email">{{ identity.email }}</span>
    </span>
  </button>
</template>

<style scoped>
.toggle { align-items: flex-start; }
.chev { margin-top: 0.2em; }
.account-title, .account-email { display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.account-email { margin-top: 2px; font: 400 12px/1.4 ui-monospace, monospace; color: var(--muted); }
</style>
