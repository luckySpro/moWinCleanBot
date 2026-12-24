<script setup lang="ts">
import { computed } from 'vue'
import { api } from '../api'
import { t } from '../i18n'
import { settings } from '../settings'
import { conflicts, doFix, errText, groups, mascot, problems, score, scoreAfter, setGroup, state, toFix, type Group } from '../store'
import Icon from './Icon.vue'
import Mascot from './Mascot.vue'

const conflict = computed(() => (state.conflictDismissed ? null : conflicts.value[0] ?? null))
const ring = computed(() => 565 - (565 * score.value) / 100)
const ringColor = computed(() => (score.value >= 85 ? 'var(--accent)' : score.value >= 60 ? 'var(--warn)' : 'var(--danger)'))
function summary(g: (typeof groups.value)[number]) {
  if (g.id === 'optimize') return t('gd.optimize')
  if (g.id === 'unknown') return t('gd.unknown')
  return g.items.slice(0, 2).map((i) => i.name).join('、') + (g.items.length > 2 ? ' …' : '')
}
function chips(g: (typeof groups.value)[number]) {
  const out: string[] = []
  const rec = g.items.filter((i) => i.tags.includes('recommended')).length
  const opt = g.items.filter((i) => i.tags.includes('optional')).length
  if (rec) out.push(`${t('tag.recommended')} ${rec}`)
  if (opt) out.push(`${t('tag.optional')} ${opt}`)
  if (!rec && !opt && g.id !== 'unknown') out.push(t('dr.sel', { n: g.selected.length, m: g.items.length }))
  return out
}
async function uninstallConflict() {
  const c = conflict.value
  if (!c) return
  state.busy = true
  state.error = ''
  try {
    const s = await (await api()).execute(c.actions[0]?.text ?? c.name, [c.id], false)
    const bad = s.entries.find((e) => e.status !== 'done')
    if (bad) throw new Error(bad.reason ?? bad.text)
    state.conflictDismissed = true
    state.notice = t('conflict.opened')
  } catch (e) { state.error = errText(e) } finally { state.busy = false }
}
const open = (g: Group) => (state.openGroup = g)
</script>

<template>
  <div class="results">
    <div class="overview">
      <div class="ring">
        <svg class="r" viewBox="0 0 200 200" aria-hidden="true"><circle cx="100" cy="100" r="90" fill="none" stroke="var(--line)" stroke-width="10" /><circle cx="100" cy="100" r="90" fill="none" :stroke="ringColor" stroke-width="10" stroke-linecap="round" stroke-dasharray="565" :stroke-dashoffset="ring" /></svg>
        <Mascot :state="mascot" class="rb" />
      </div>
      <div class="score">
        <div class="muted">{{ t('res.score') }}</div>
        <div class="num">{{ score }}<small>/ 100</small></div>
        <div class="lvl">{{ problems.length ? t('res.found', { n: problems.length }) + ' · ' + t('res.after', { s: scoreAfter }) : t('res.clean') }}</div>
        <div v-if="state.before && state.after" class="kpis">
          <div class="kpi"><b>{{ state.suspended.length }}</b><span>{{ t('tile.suspended') }}</span></div>
          <div class="kpi"><b>{{ Math.round(state.after.cpu) }}%</b><span>{{ t('m.cpu') }}（{{ Math.round(state.before.cpu) }}%）</span></div>
          <div class="kpi"><b>{{ Math.round(state.after.mem) }}%</b><span>{{ t('m.mem') }}（{{ Math.round(state.before.mem) }}%）</span></div>
        </div>
      </div>
      <div class="cta">
        <button class="primary" :disabled="state.busy || !toFix.length" @click="doFix">{{ t('res.fix', { n: toFix.length }) }}</button>
        <div class="hint">{{ settings.restorePoint ? t('res.safe') : t('note.fix') }}</div>
      </div>
    </div>

    <p v-if="state.notice" class="noticebar" role="status">{{ state.notice }}</p>
    <div v-if="conflict" class="alertbar" role="alert">
      <div class="ic">!</div>
      <div><b>{{ t('conflict.title', { name: conflict.name }) }}</b>：{{ conflict.reason }}</div>
      <div class="act">
        <button class="danger" :disabled="state.busy || !conflict.actions.length" @click="uninstallConflict">{{ t('conflict.uninstall') }}</button>
        <button class="ghost" @click="state.conflictDismissed = true">{{ t('conflict.keep') }}</button>
      </div>
    </div>

    <div class="sec-h"><h3>{{ t('res.need') }}</h3><span class="muted">{{ t('res.switchHint') }}</span></div>
    <div class="cards">
      <div v-for="g in groups" :key="g.id" class="card" :class="[`sev-${g.sev}`, { off: !g.on }]" role="button" tabindex="0" @click="open(g.id)" @keydown.enter.self="open(g.id)" @keydown.space.self.prevent="open(g.id)">
        <div class="ic"><Icon :name="g.icon" /></div>
        <div class="t">{{ t(`g.${g.id}`) }}<em>{{ g.items.length }}</em></div>
        <button v-if="g.id !== 'unknown'" class="sw" role="switch" :aria-checked="g.on" :aria-label="t(`g.${g.id}`)" @click.stop="setGroup(g.id, !g.on)" />
        <span v-else />
        <div class="d">{{ summary(g) }}</div>
        <div class="f"><span v-for="c in chips(g)" :key="c" class="chip">{{ c }}</span></div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.overview { display: grid; grid-template-columns: 200px minmax(0, 1fr) 250px; gap: 18px; align-items: center;
  background: var(--glass); border: 1px solid var(--line); border-radius: 20px; padding: 14px 20px; box-shadow: var(--shadow); }
.ring { position: relative; width: 180px; height: 180px; margin: 0 auto; }
.ring .r { position: absolute; inset: 0; transform: rotate(-90deg); }
.ring .rb { position: absolute; left: 50%; top: 50%; width: 118px; transform: translate(-50%, -54%); }
.num { font: 700 52px/1 "Noto Serif SC", serif; font-variant-numeric: tabular-nums; }
.num small { font-size: 17px; color: var(--text-3); margin-left: 4px; }
.lvl { color: var(--warn); font-weight: 600; margin-top: 4px; }
.kpis { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 10px; margin-top: 12px; }
.kpi { background: var(--inset); border-radius: 12px; padding: 8px 10px; min-width: 0; }
.kpi b { display: block; font-size: 18px; font-variant-numeric: tabular-nums; }
.kpi span { font-size: 12px; color: var(--text-3); }
.cta { display: grid; gap: 8px; }
.cta .primary { padding: 14px 16px; font-size: 16px; border-radius: 14px; }
.hint { font-size: 12px; color: var(--text-3); text-align: center; }
.alertbar { margin-top: 14px; display: grid; grid-template-columns: 40px minmax(0, 1fr) auto; gap: 12px; align-items: center;
  border-radius: 16px; padding: 12px 14px; background: linear-gradient(90deg, var(--danger-bg), transparent 140%); border: 1px solid color-mix(in srgb, var(--danger) 35%, transparent); }
.noticebar { margin: 14px 0 0; padding: 10px 14px; border-radius: 12px; background: var(--ok-bg); color: var(--ok); }
.alertbar .ic { width: 40px; height: 40px; border-radius: 12px; background: var(--danger); color: var(--bg); display: grid; place-items: center; font-weight: 800; font-size: 20px; }
.alertbar b { color: var(--danger); }
.alertbar .act { display: flex; gap: 8px; flex-wrap: wrap; justify-content: flex-end; }
.sec-h { display: flex; justify-content: space-between; align-items: center; margin: 18px 2px 10px; gap: 10px; flex-wrap: wrap; }
.sec-h h3 { font-size: 15px; } .sec-h span { font-size: 12px; }
.cards { display: grid; grid-template-columns: repeat(auto-fill, minmax(250px, 1fr)); gap: 12px; }
.card { position: relative; background: var(--surface); border: 1px solid var(--line); border-radius: 16px; padding: 14px 14px 12px 16px; box-shadow: var(--shadow);
  display: grid; grid-template-columns: 38px minmax(0, 1fr) auto; gap: 4px 12px; align-items: start; cursor: pointer; transition: transform .15s, border-color .15s; min-width: 0; }
.card:hover { transform: translateY(-1px); border-color: var(--line-strong); }
.card::before { content: ""; position: absolute; left: 0; top: 14px; bottom: 14px; width: 3px; border-radius: 0 3px 3px 0; background: var(--sev); }
.card.off { opacity: .55; }
.card .ic { width: 38px; height: 38px; border-radius: 11px; background: var(--inset); display: grid; place-items: center; color: var(--sev); }
.card .t { font-weight: 700; font-size: 15px; display: flex; gap: 6px; align-items: baseline; }
.card .t em { font-style: normal; font-variant-numeric: tabular-nums; color: var(--sev); }
.card .d { grid-column: 2 / 4; font-size: 12.5px; color: var(--text-3); min-width: 0; overflow-wrap: anywhere; }
.card .f { grid-column: 2 / 4; display: flex; gap: 6px; flex-wrap: wrap; margin-top: 6px; }
@media (max-width: 900px) { .overview { grid-template-columns: 1fr; text-align: center; } .alertbar { grid-template-columns: 40px minmax(0, 1fr); } .alertbar .act { grid-column: 1 / -1; } }
</style>
