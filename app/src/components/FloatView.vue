<script setup lang="ts">
// 悬浮窗：胶囊 / 球两种形态。Tauri 下是独立的无边框置顶透明窗口，靠 data-tauri-drag-region 拖动。
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { api } from '../api'
import { t } from '../i18n'
import type { RunState } from '../types'
import Mascot, { type MascotState } from './Mascot.vue'

const q = new URLSearchParams(location.search)
const orb = ref(q.get('shape') === 'orb')
const run = ref<RunState>({
  phase: (q.get('phase') as RunState['phase']) ?? 'idle',
  title: q.get('title') ?? '',
  detail: q.get('detail') ?? '',
  percent: Number(q.get('pct') ?? 0),
})
const ms = computed<MascotState>(() => (run.value.phase === 'boost' ? 'fix' : run.value.phase === 'idle' ? 'idle' : run.value.phase))
const dash = computed(() => 245 - (245 * run.value.percent) / 100)
let off: (() => void) | undefined
onMounted(async () => { off = await (await api()).onRunState((s) => (run.value = s)) })
onUnmounted(() => off?.())
async function expand() { await (await api()).focusMain() }
</script>

<template>
  <div class="float-root">
    <div v-if="!orb" class="capsule" data-tauri-drag-region @dblclick="orb = true">
      <div class="av" data-tauri-drag-region><Mascot :state="ms" mini /></div>
      <div class="txt" data-tauri-drag-region>
        <div class="t1">{{ run.title || t('float.idle') }}</div>
        <div class="t2">{{ run.title ? run.detail : t('float.idleHint') }}</div>
        <div class="bar"><b :style="{ width: run.percent + '%' }" /></div>
      </div>
      <div class="btns">
        <button class="ibtn" :title="t('btn.float')" :aria-label="t('btn.float')" @click="orb = true">◉</button>
        <button class="ibtn" :title="t('float.expand')" :aria-label="t('float.expand')" @click="expand">⤢</button>
      </div>
    </div>
    <div v-else class="orb" data-tauri-drag-region :title="run.title" @click="expand" @contextmenu.prevent="orb = false">
      <svg class="prog" viewBox="0 0 84 84" aria-hidden="true"><circle cx="42" cy="42" r="39" fill="none" stroke="var(--line)" stroke-width="3" /><circle cx="42" cy="42" r="39" fill="none" stroke="var(--accent)" stroke-width="3" stroke-linecap="round" stroke-dasharray="245" :stroke-dashoffset="dash" /></svg>
      <Mascot :state="ms" mini />
      <span v-if="run.title" class="tag">{{ run.percent }}%</span>
    </div>
  </div>
</template>

<style>
html.float, html.float body { background: transparent; }
</style>
<style scoped>
.float-root { padding: 6px; display: flex; justify-content: flex-end; }
.capsule { width: 340px; max-width: 100%; display: grid; grid-template-columns: 56px minmax(0, 1fr) auto; gap: 10px; align-items: center;
  padding: 8px 10px 8px 8px; border-radius: 22px; background: var(--float-bg); border: 1px solid var(--float-line);
  backdrop-filter: blur(18px) saturate(1.4); box-shadow: 0 8px 24px rgba(0, 0, 0, .28); user-select: none; }
.av { width: 56px; height: 56px; border-radius: 16px; background: var(--inset); display: grid; place-items: center; overflow: hidden; }
.av :deep(.bot) { width: 50px; }
.txt { min-width: 0; }
.t1 { font-weight: 600; font-size: 14px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.t2 { font-size: 12px; color: var(--text-3); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.bar { height: 4px; border-radius: 2px; background: var(--line); margin-top: 6px; overflow: hidden; }
.bar b { display: block; height: 100%; background: var(--accent); transition: width .3s; }
.btns { display: flex; gap: 6px; }
.ibtn { width: 30px; height: 30px; padding: 0; border-radius: 10px; display: inline-grid; place-items: center; font-size: 13px; background: transparent; border-color: var(--float-line); }
.orb { position: relative; width: 84px; height: 84px; border-radius: 50%; background: var(--float-bg); border: 1px solid var(--float-line);
  backdrop-filter: blur(18px); box-shadow: 0 8px 22px rgba(0, 0, 0, .3); display: grid; place-items: center; cursor: pointer; margin: 0 10px 0 0; }
.orb .prog { position: absolute; inset: 0; transform: rotate(-90deg); }
.orb :deep(.bot) { width: 60px; }
.tag { position: absolute; bottom: 0; left: 50%; transform: translateX(-50%); font-size: 11px; padding: 1px 8px; border-radius: 999px; background: var(--accent); color: var(--on-accent); white-space: nowrap; }
</style>
