<script setup lang="ts">
import { computed, ref } from 'vue'
import { t } from '../i18n'
import { askable, mascot, problems, quickBoost, resumeOne, startScan, state, suspendOne } from '../store'
import Mascot from './Mascot.vue'

const emit = defineEmits<{ results: [] }>()
const showAll = ref(false)
const showAsk = ref(false)
const shown = computed(() => (showAll.value ? state.suspended : state.suspended.slice(0, 4)))
const meters = computed(() => {
  const b = state.before, a = state.after
  if (!b || !a) return []
  return [
    { k: t('m.cpu'), was: b.cpu, now: a.cpu, unit: '%' },
    { k: t('m.mem'), was: b.mem, now: a.mem, unit: '%' },
    { k: t('m.procs'), was: b.procs, now: a.procs, unit: '', max: Math.max(b.procs, 1) },
  ]
})
const pct = (v: number, max?: number) => `${Math.min(100, max ? (v / max) * 100 : v)}%`
</script>

<template>
  <div class="boostview">
    <!-- 尚未提速（关闭了自动提速时） -->
    <div v-if="state.phase === 'start'" class="boost start">
      <div class="bb"><Mascot :state="mascot" /></div>
      <div>
        <h2 class="big">{{ t('boost.title') }}</h2>
        <p class="muted">{{ t('boost.intro') }}</p>
        <button class="primary huge" :disabled="state.busy" @click="quickBoost">{{ t('boost.start') }}</button>
      </div>
    </div>

    <!-- 没拿到权限等：说明没有改动，给重试 -->
    <div v-else-if="state.phase === 'boosted' && state.boostFailed" class="boost">
      <div class="bb"><Mascot state="alert" /></div>
      <div>
        <h2 class="big">{{ t('boost.fail') }}</h2>
        <p class="muted">{{ t('boost.failHint') }}</p>
        <button class="primary huge" :disabled="state.busy" @click="quickBoost">{{ t('btn.retry') }}</button>
      </div>
    </div>

    <div v-else class="boost">
      <div class="bb"><Mascot :state="state.phase === 'boosting' ? 'fix' : 'done'" /></div>
      <div class="bm">
        <div v-if="state.phase === 'boosted'" class="muted">{{ state.suspended.length ? t('boost.done') : t('boost.nothing') }}</div>
        <div v-if="state.phase === 'boosting'" class="big">{{ t('boost.doing') }}</div>
        <div v-else-if="state.suspended.length" class="big" v-html="t('boost.big', { n: `<em>${state.suspended.length}</em>` })" />
        <div v-else class="big small">{{ t('boost.none') }}</div>
        <div v-if="meters.length" class="meters">
          <div v-for="m in meters" :key="m.k" class="meter">
            <span class="lb">{{ m.k }}</span>
            <div class="mv"><s>{{ Math.round(m.was) }}{{ m.unit }}</s><b>{{ Math.round(m.now) }}{{ m.unit }}</b></div>
            <div class="mb"><i class="was" :style="{ width: pct(m.was, m.max) }" /><i :style="{ width: pct(m.now, m.max) }" /></div>
          </div>
        </div>
        <div v-if="state.suspended.length" class="plist">
          <span v-for="p in shown" :key="p.pid" class="chip">{{ p.name }}<button v-if="showAll" class="x" :disabled="state.resuming" :aria-label="`${t('btn.resume')} ${p.name}`" @click="resumeOne(p.pid)">↺</button></span>
          <span v-if="!showAll && state.suspended.length > 4" class="chip">{{ t('boost.more', { n: state.suspended.length - 4 }) }}</span>
          <button class="ghost mini" @click="showAll = !showAll">{{ t('boost.view') }}</button>
        </div>
        <div v-if="state.resuming" class="note" role="status">{{ t('boost.resumeWait') }}</div>
        <div v-else-if="state.phase === 'boosted' && state.suspended.length" class="muted note">{{ t('boost.note') }}</div>
        <div v-if="state.phase === 'boosted' && askable.length" class="ask">
          <button class="ghost mini" :aria-expanded="showAsk" @click="showAsk = !showAsk">{{ showAsk ? '▾' : '▸' }} {{ t('boost.ask', { n: askable.length }) }}</button>
          <ul v-if="showAsk"><li v-for="b in askable" :key="b.pid"><span><b>{{ b.name }}</b> <small class="muted">{{ b.reason }}</small></span><button class="mini" :disabled="state.busy" @click="suspendOne(b)">{{ t('boost.pause') }}</button></li></ul>
        </div>
      </div>
    </div>

    <div v-if="state.phase !== 'start' && !state.boostFailed && state.scanFailed && !state.scanning" class="next failed" role="alert">
      <span class="ok bad">!</span>
      <div><b>{{ t('scan.failed') }}</b><div class="muted hint">{{ state.error }}</div></div>
      <button class="primary" :disabled="state.busy" @click="startScan(false)">{{ t('btn.retry') }}</button>
    </div>
    <div v-else-if="state.phase !== 'start' && !state.boostFailed" class="next" :class="{ done: !state.scanning && state.scannedAt }">
      <span v-if="state.scanning || !state.scannedAt" class="spin" />
      <span v-else class="ok">✓</span>
      <div>
        <b>{{ state.scanning || !state.scannedAt ? t('scan.bg') : t('scan.done') }}</b>
        <div class="muted hint">{{ state.scanning || !state.scannedAt ? (state.scanStage ? `${state.scanStage} · ${state.scanPercent}%` : t('scan.bgHint')) : problems.length ? t('scan.doneHint', { n: problems.length }) : t('scan.clean') }}</div>
      </div>
      <button v-if="!state.scanning && state.scannedAt" class="primary" @click="emit('results')">{{ t('btn.results') }}</button>
      <div v-else class="bar"><b :style="{ width: state.scanPercent + '%' }" /></div>
    </div>
  </div>
</template>

<style scoped>
.boost { display: grid; grid-template-columns: 300px minmax(0, 1fr); gap: 26px; align-items: center; padding: 18px 22px; border-radius: 22px;
  background: radial-gradient(500px 300px at 15% 40%, var(--accent-glow), transparent 70%), var(--glass); border: 1px solid var(--line); box-shadow: var(--shadow); }
.bb :deep(.bot) { max-width: 260px; }
.bm { min-width: 0; }
.big { font: 700 32px/1.25 "Noto Serif SC", serif; margin: 2px 0 14px; }
.big.small { font-size: 24px; }
.big :deep(em) { font-style: normal; color: var(--accent); font-size: 50px; font-variant-numeric: tabular-nums; }
.huge { margin-top: 10px; padding: 14px 30px; font-size: 18px; border-radius: 14px; }
.meters { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 12px; margin-bottom: 14px; }
.meter { background: var(--inset); border-radius: 14px; padding: 10px 12px; min-width: 0; }
.lb { font-size: 12px; color: var(--text-3); }
.mv { display: flex; gap: 8px; align-items: baseline; }
.mv s { color: var(--text-3); font-size: 15px; }
.mv b { font-size: 26px; color: var(--accent); font-variant-numeric: tabular-nums; }
.mb { position: relative; height: 6px; border-radius: 3px; background: var(--line); margin-top: 6px; overflow: hidden; }
.mb i { position: absolute; left: 0; top: 0; bottom: 0; border-radius: 3px; background: var(--accent); transition: width .6s; }
.mb i.was { background: color-mix(in srgb, var(--danger) 45%, transparent); }
.plist { display: flex; gap: 6px; flex-wrap: wrap; align-items: center; margin-bottom: 8px; }
.x { border: 0; background: transparent; padding: 0 0 0 2px; color: var(--accent); }
.mini { padding: 2px 8px; font-size: 12px; }
.note { font-size: 12.5px; }
.ask { margin-top: 8px; }
.ask ul { list-style: none; margin: 6px 0 0; padding: 0; display: grid; gap: 4px; max-height: 150px; overflow: auto; }
.ask li { display: flex; justify-content: space-between; align-items: center; gap: 8px; }
.ask li span { min-width: 0; overflow-wrap: anywhere; }
.ok.bad { background: var(--danger); color: var(--bg); }
.next.failed { border-color: var(--danger); }
.next { margin-top: 14px; display: grid; grid-template-columns: 28px minmax(0, 1fr) auto; gap: 4px 12px; align-items: center; background: var(--surface); border: 1px solid var(--line); border-radius: 16px; padding: 12px 14px; }
.next .bar { grid-column: 2 / 4; }
.next.done { border-color: var(--accent); }
.hint { font-size: 12.5px; }
.spin { width: 22px; height: 22px; border-radius: 50%; border: 3px solid var(--line); border-top-color: var(--accent); animation: sp 1s linear infinite; }
.ok { width: 24px; height: 24px; border-radius: 50%; background: var(--accent); color: var(--on-accent); display: grid; place-items: center; font-weight: 700; }
@keyframes sp { to { transform: rotate(360deg); } }
@media (prefers-reduced-motion: reduce) { .spin { animation: none; } }
@media (max-width: 760px) { .boost { grid-template-columns: 1fr; } .bb :deep(.bot) { max-width: 180px; } .meters { grid-template-columns: 1fr; } .big { font-size: 24px; } }
</style>
