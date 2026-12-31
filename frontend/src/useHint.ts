import { ref, shallowRef } from 'vue'

// Touch clicks pin the card. Generated mouse events after a tap never toggle it.
export function useHint() {
  const anchor = shallowRef<HTMLElement>()
  const pinned = ref(false)
  function close() {
    pinned.value = false
    anchor.value = undefined
  }
  function peek(event: Event) {
    if (pinned.value) return
    const el = event.currentTarget as HTMLElement
    if (event.type === 'focus' ? el.matches(':focus-visible') : matchMedia('(hover: hover) and (pointer: fine)').matches)
      anchor.value = el
  }
  function leave(event: Event) {
    if (!pinned.value && event.currentTarget === anchor.value) close()
  }
  function pin(event: Event) {
    if (pinned.value && anchor.value === event.currentTarget) return close()
    anchor.value = event.currentTarget as HTMLElement
    pinned.value = true
  }
  return { anchor, peek, leave, pin, close }
}
