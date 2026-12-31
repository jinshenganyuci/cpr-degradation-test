<script setup lang="ts">
withDefaults(defineProps<{name:string}>(),{name:'clock'})
const paths:Record<string,string[]>={
 'candy':['m9.5 7.5 7 7','m7.5 9.5 7 7','M16.5 9.4 19 7l2 1V3h-5l1 2-2.5 2.4','M7.5 14.6 5 17l-2-1v5h5l-1-2 2.5-2.4','M6.6 10.6a3 3 0 0 1 0-4l0 0a3 3 0 0 1 4 0l6.8 6.8a3 3 0 0 1 0 4l0 0a3 3 0 0 1-4 0z'],
 'chevron-right':['m9 18 6-6-6-6'],
 'check-circle':['M22 11.1V12a10 10 0 1 1-5.9-9.1','m22 4-10 10-3-3'],
 'x-circle':['M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0','m15 9-6 6','m9 9 6 6'],
 'alert':['M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0','M12 8v4','M12 16h.01'],
 'ban':['M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0','m4.9 4.9 14.2 14.2'],
 'refresh':['M3 11a9 9 0 0 1 15.5-6.4L21 7','M21 2v5h-5','M21 13a9 9 0 0 1-15.5 6.4L3 17','M8 17H3v5'],
 'loader':['M12 2v4','m16.2 7.8 2.9-2.9','M18 12h4','m16.2 16.2 2.9 2.9','M12 18v4','m4.9 19.1 2.9-2.9','M2 12h4','m4.9 4.9 2.9 2.9'],
 'clock':['M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0','M12 6v6l4 2'],
 'play':['m8 5 11 7-11 7z'],
 'square':['M5 3h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2'],
 'eye':['M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7S2 12 2 12','M15 12a3 3 0 1 1-6 0 3 3 0 0 1 6 0'],
 'eye-off':['m3 3 18 18','M10.6 10.6a2 2 0 0 0 2.8 2.8','M9.9 5.2A11 11 0 0 1 12 5c6.4 0 10 7 10 7a18 18 0 0 1-3 3.5','M6.5 6.5A20 20 0 0 0 2 12s3.6 7 10 7a12 12 0 0 0 5.5-1.5'],
 'arrow-down':['M12 5v14','m5 12 7 7 7-7'],
 'arrow-up':['M12 19V5','m5 12 7-7 7 7'],
 'calendar':['M8 2v4','M16 2v4','M3 10h18','M5 4h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2'],
 'save':['M19 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h11l5 5v11a2 2 0 0 1-2 2','M17 21v-8H7v8','M7 3v5h8'],
 'x':['M18 6 6 18','m6 6 12 12'],
 'trash':['M3 6h18','M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6','M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2'],
}
</script>
<template><svg class="icon" width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path v-for="(path,i) in paths[name] || paths.clock" :key="i" :d="path" /></svg></template>
