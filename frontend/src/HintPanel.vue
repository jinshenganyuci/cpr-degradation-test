<script setup lang="ts">
import { onMounted, onUnmounted, ref } from 'vue'
const props = defineProps<{ anchor: HTMLElement }>()
const emit = defineEmits<{ close: [] }>()
const panel = ref<HTMLElement>()
const close = () => emit('close')
function outside(e: Event) {
  if (!e.composedPath().includes(props.anchor) && !e.composedPath().includes(panel.value!)) close()
}
function scrolled(e: Event) {
  if (e.target === document || e.target === props.anchor.closest('main')) close()
}
function escape(e: KeyboardEvent) {
  if (e.key === 'Escape') close()
}
function position() {
  if (!panel.value || !props.anchor.isConnected) return close()
  const a = props.anchor.getBoundingClientRect()
  const p = panel.value
  const x = Math.min(innerWidth - p.offsetWidth - 10, Math.max(10, a.left + (a.width - p.offsetWidth) / 2))
  const y = a.top >= p.offsetHeight + 16 ? a.top - p.offsetHeight - 6 : a.bottom + 6
  p.style.left = x + 'px'
  p.style.top = Math.max(8, Math.min(y, innerHeight - p.offsetHeight - 8)) + 'px'
}
let observer: ResizeObserver
onMounted(() => {
  position()
  observer = new ResizeObserver(position)
  observer.observe(panel.value!)
  window.addEventListener('resize', position)
  document.addEventListener('scroll', scrolled, true)
  document.addEventListener('pointerdown', outside, true)
  document.addEventListener('keydown', escape)
})
onUnmounted(() => {
  observer?.disconnect()
  window.removeEventListener('resize', position)
  document.removeEventListener('scroll', scrolled, true)
  document.removeEventListener('pointerdown', outside, true)
  document.removeEventListener('keydown', escape)
})
</script>
<template>
  <Teleport to="body">
    <aside ref="panel" class="hint" role="tooltip" @click.stop>
      <button type="button" class="hint-close" aria-label="关闭提示" @click="close">×</button>
      <slot />
    </aside>
  </Teleport>
</template>
