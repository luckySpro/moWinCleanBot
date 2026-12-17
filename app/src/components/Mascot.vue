<script setup lang="ts">
import { computed } from 'vue'
import raw from '../assets/mascot.svg?raw'

export type MascotState = 'idle' | 'scan' | 'fix' | 'done' | 'alert'
const props = defineProps<{ state: MascotState; mini?: boolean; label?: string }>()

let seq = 0
const uid = `m${Date.now().toString(36)}${(seq++).toString(36)}${Math.random().toString(36).slice(2, 6)}`

// 每个实例的渐变/滤镜 id 独立，否则多个形象同屏会互相串色
const svg = computed(() => {
  let s = raw
    .replace(/id="([\w-]+)"/g, `id="$1-${uid}"`)
    .replace(/url\(#([\w-]+)\)/g, `url(#$1-${uid})`)
    .replace('class="bot"', `class="bot ${props.state}${props.mini ? ' mini' : ''}"`)
  // 悬浮窗只露头部：布冠 + 镜眼
  if (props.mini) s = s.replace('viewBox="0 0 220 240"', 'viewBox="58 16 104 108"')
  return s
})
</script>

<template>
  <div class="mascot" role="img" :aria-label="label ?? '墨小净'" v-html="svg" />
</template>

<style>
.mascot { display: grid; place-items: center; }
.bot.mini { overflow: hidden; border-radius: 50%; }
</style>
