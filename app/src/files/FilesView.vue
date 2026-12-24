<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { lang } from '../i18n'
import Mascot from '../components/Mascot.vue'
import Icon from '../components/Icon.vue'
import { filesApi, type FileItem, type FileSession } from './api'
import { ft, size } from './i18n'
import { addRoot, apply, bulk, byKind, current, dropRoot, extra, fs, KINDS, loadRoots, search, selection, setKeep, stop, toggle, toggleRoot, type UiGroup } from './store'
import SessionActions from './SessionActions.vue'

const PAGE = 50
const limit = ref(PAGE)
watch(() => [fs.tab, fs.phase], () => { limit.value = PAGE })
onMounted(loadRoots)

const shown = computed(() => current.value.slice(0, limit.value))
const freeable = (k: 'same' | 'version' | 'name') => byKind.value[k].reduce((a, g) => a + extra(g), 0)
const date = (ms: number) => new Date(ms).toLocaleString(lang.value, { year: 'numeric', month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit' })
const rootName = (r: (typeof fs.roots)[number]) => (r.kind === 'drive' || r.kind === 'custom' ? r.path : ft(`k_${r.kind}`))
const pct = computed(() => { const p = fs.progress; return !p ? 0 : p.stage === 'walk' ? 5 : p.stage === 'hash' ? 5 + p.percent * 0.8 : 85 + p.percent * 0.15 })
const last = computed(() => {
  const s = fs.last
  if (!s) return null
  const ok = s.entries.filter((e) => e.status === 'done')
  const bad = s.entries.filter((e) => e.status === 'failed')
  return { ok: ok.length, bytes: size(ok.reduce((a, e) => a + e.size, 0)), bad: bad.length, why: [...new Set(bad.map((e) => ft(`r_${e.reason ?? 'io'}`)))].join('、'), other: s.entries.find((e) => e.status === 'undone' || e.status === 'purged')?.status, moved: s.entries.length - bad.length }
})
function tags(g: UiGroup, f: FileItem) { return g.kind === 'name' ? [] : f.marks }
async function reveal(p: string) { try { await (await filesApi()).reveal(p) } catch (e) { fs.error = String(e) } }
function changed(s: FileSession) { fs.last = s }
</script>

<template>
  <div class="files">
    <p v-if="fs.error" class="err" role="alert">{{ fs.error }}</p>

    <section v-if="fs.phase === 'start'" class="hero">
      <div class="bb"><Mascot state="idle" /></div>
      <div class="hm">
        <h2>{{ ft('nav') }}</h2>
        <p class="muted">{{ ft('intro') }}</p>
        <ul class="kinds"><li v-for="k in KINDS" :key="k"><b>{{ ft(k) }}</b><span class="muted">{{ ft(`${k}D`) }}</span></li></ul>
        <h3>{{ ft('where') }}</h3>
        <div class="roots">
          <span v-for="r in fs.roots" :key="r.path" class="root">
            <button :aria-pressed="r.on" :title="r.path" @click="toggleRoot(r)">{{ rootName(r) }}</button>
            <button v-if="r.kind === 'custom'" class="ghost x" :aria-label="ft('removeFolder', { p: r.path })" @click="dropRoot(r.path)">✕</button>
          </span>
          <button class="ghost" :disabled="fs.busy" @click="addRoot">+ {{ ft('addFolder') }}</button>
        </div>
        <button class="primary go" :disabled="fs.busy || !fs.roots.some((r) => r.on)" @click="search">{{ ft('start') }}</button>
        <p class="muted small">{{ ft('local') }}</p>
      </div>
    </section>

    <section v-else-if="fs.phase === 'scanning'" class="hero">
      <div class="bb"><Mascot state="scan" /></div>
      <div class="hm" aria-live="polite">
        <h2>{{ ft(fs.progress?.stage ?? 'walk') }}</h2>
        <p class="muted">{{ ft('counted', { n: (fs.progress?.files ?? 0).toLocaleString() }) }}</p>
        <div class="bar big"><b :style="{ width: pct + '%' }" /></div>
        <button class="go" @click="stop">{{ ft('cancel') }}</button>
      </div>
    </section>

    <template v-else>
      <div v-if="last" class="notice" role="status">
        <div>
          <template v-if="last.other">{{ ft(`s_${last.other}`) }} · {{ last.moved }}</template>
          <template v-else-if="last.ok">{{ ft(fs.last!.mode === 'hold' ? 'doneHold' : 'doneArchive', { n: last.ok, s: last.bytes }) }}</template>
          <div v-if="last.bad" class="warn">{{ ft('someFailed', { n: last.bad, r: last.why }) }}</div>
        </div>
        <SessionActions :session="fs.last!" @change="changed" @error="fs.error = $event" />
      </div>

      <div class="tabs" role="tablist">
        <button v-for="k in KINDS" :key="k" role="tab" :aria-selected="fs.tab === k" :class="{ on: fs.tab === k }" @click="fs.tab = k">
          <span class="tt">{{ ft(k) }}<em>{{ ft('groups', { n: byKind[k].length }) }}</em></span>
          <span class="muted small">{{ k === 'same' && byKind.same.length ? ft('canFree', { s: size(freeable('same')) }) : ft(`${k}D`) }}</span>
        </button>
      </div>

      <div class="tools">
        <div v-if="fs.tab !== 'name' && current.length" class="pickers">
          <button v-if="fs.tab === 'same'" @click="bulk('suggested')">{{ ft('pickRec') }}</button>
          <button @click="bulk('all')">{{ ft(fs.tab === 'same' ? 'pickAll' : 'pickOld') }}</button>
          <button @click="bulk('none')">{{ ft('pickNone') }}</button>
          <span class="muted small">{{ ft(fs.tab === 'same' ? 'recHint' : 'oldHint') }}</span>
        </div>
        <span v-else />
        <div class="pickers"><button class="ghost" @click="fs.phase = 'start'">{{ ft('change') }}</button><button class="ghost" @click="search">{{ ft('again') }}</button></div>
      </div>

      <p v-if="!current.length" class="empty muted">{{ ft('none') }}</p>
      <article v-for="g in shown" :key="g.id" class="grp">
        <header>
          <b>{{ g.title }}</b>
          <span class="muted small">{{ g.files.length }} · {{ size(extra(g)) }}</span>
        </header>
        <p v-for="h in g.hints" :key="h" class="hint">{{ ft(`h_${h}`) }}</p>
        <div v-for="(f, i) in g.files" :key="f.path" class="row" :class="{ out: g.picked.has(f.path) }">
          <span v-if="g.kind === 'name'" class="k muted">·</span>
          <span v-else-if="f.path === g.keep" class="k" :title="ft('keep')">✓</span>
          <input v-else type="checkbox" :checked="g.picked.has(f.path)" :aria-label="ft('select', { f: f.path })" @change="toggle(g, f.path)">
          <div class="info">
            <div class="n">{{ f.name }}
              <span v-if="g.kind !== 'name' && f.path === g.keep" class="tag t-lo">{{ ft('keep') }}</span>
              <span v-if="g.kind === 'version' && i === 0" class="tag t-info">{{ ft('newest') }}</span>
              <span v-for="m in tags(g, f)" :key="m" class="tag plain">{{ m }}</span>
              <span v-if="f.origin !== 'folder'" class="tag" :class="f.origin === 'chat' ? 't-mid' : 'plain'" :title="f.origin === 'chat' ? ft('chatTip') : undefined">{{ ft(`o_${f.origin}`) }}</span>
            </div>
            <div class="muted small">{{ f.dir }}</div>
            <div class="muted small">{{ size(f.size) }} · {{ date(f.modified) }}<template v-if="f.similarity !== null"> · {{ ft('similar', { n: Math.round(f.similarity * 100) }) }}</template></div>
            <div v-if="f.origin === 'chat' && g.picked.has(f.path)" class="small warn">{{ ft('chatTip') }}</div>
          </div>
          <div class="ra">
            <button v-if="g.kind !== 'name' && f.path !== g.keep" class="ghost mini" @click="setKeep(g, f.path)">{{ ft('keepThis') }}</button>
            <button class="ghost mini" @click="reveal(f.path)">{{ ft('open') }}</button>
          </div>
        </div>
      </article>
      <button v-if="current.length > limit" class="more" @click="limit += PAGE">{{ ft('more', { n: Math.min(PAGE, current.length - limit) }) }}</button>

      <p v-if="fs.info" class="muted small foot">
        <Icon name="shield" /> {{ ft('stats', { n: fs.info.files.toLocaleString(), t: (fs.info.ms / 1000).toFixed(1) }) }}
        <template v-if="fs.info.cloudOnly"> · {{ ft('cloud', { n: fs.info.cloudOnly }) }}</template>
        <template v-if="fs.info.unreadable"> · {{ ft('unreadable', { n: fs.info.unreadable }) }}</template>
        <span v-if="fs.info.cancelled" class="warn"> · {{ ft('stopped') }}</span>
      </p>

      <div v-if="selection.n" class="act">
        <div><b>{{ ft('sel', { n: selection.n, s: size(selection.bytes) }) }}</b><div class="muted small">{{ fs.busy ? ft('working') : ft('safe') }}</div></div>
        <div class="pickers">
          <button :class="{ primary: fs.tab !== 'version' }" :disabled="fs.busy" @click="apply('hold')">{{ ft('hold') }}</button>
          <button v-if="fs.tab === 'version'" class="primary" :disabled="fs.busy" @click="apply('archive')">{{ ft('archive') }}</button>
        </div>
      </div>
    </template>
  </div>
</template>

<style scoped>
.small { font-size: 12.5px; } .warn { color: var(--warn); }
.err { background: var(--danger-bg); color: var(--danger); border-radius: 10px; padding: 8px 12px; margin: 0 0 12px; }
.hero { display: grid; grid-template-columns: 260px minmax(0, 1fr); gap: 26px; align-items: center; padding: 22px; border-radius: 22px; background: var(--glass); border: 1px solid var(--line); box-shadow: var(--shadow); }
.bb :deep(.bot) { max-width: 230px; }
.hm { min-width: 0; } .hm h2 { font-size: 28px; } .hm h3 { font: 600 14px/1.5 inherit; margin: 16px 0 8px; } .hm p { margin: 6px 0; }
.kinds { list-style: none; padding: 0; margin: 14px 0; display: grid; gap: 6px; } .kinds li { display: grid; grid-template-columns: 110px minmax(0, 1fr); gap: 10px; }
.roots, .pickers { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
.root { display: inline-flex; max-width: 100%; } .root button { overflow-wrap: anywhere; text-align: left; } .x { padding: 7px 8px; }
.go { margin: 18px 0 8px; padding: 12px 28px; font-size: 16px; }
.bar.big { height: 8px; margin-top: 14px; }
.notice { display: flex; justify-content: space-between; align-items: center; gap: 12px; flex-wrap: wrap; background: var(--ok-bg); border-radius: 14px; padding: 12px 14px; margin-bottom: 12px; }
.notice > div:first-child { flex: 1 1 320px; }
.tabs { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 10px; }
.tabs button { display: grid; gap: 2px; text-align: left; align-content: start; padding: 12px 14px; border-radius: 14px; background: var(--surface); min-width: 0; }
.tabs button.on { border-color: var(--accent); background: var(--accent-soft); }
.tt { font-weight: 700; font-size: 15px; display: flex; gap: 8px; align-items: baseline; flex-wrap: wrap; } .tt em { font: 500 13px system-ui; color: var(--accent); }
.tools { display: flex; justify-content: space-between; gap: 10px; flex-wrap: wrap; margin: 12px 0; } .tools button { padding: 5px 12px; font-size: 13px; }
.grp { background: var(--surface); border: 1px solid var(--line); border-radius: 14px; padding: 12px 14px; margin-bottom: 10px; }
.grp header { display: flex; justify-content: space-between; gap: 10px; align-items: baseline; } .grp header b { overflow-wrap: anywhere; }
.hint { margin: 6px 0 2px; padding: 5px 10px; border-radius: 8px; background: var(--warn-bg); color: var(--warn); font-size: 12.5px; }
.row { display: grid; grid-template-columns: 20px minmax(0, 1fr) auto; gap: 10px; align-items: center; padding: 9px 0; border-top: 1px solid var(--line); }
.grp header + .row { border-top: 0; }
.k { color: var(--accent); font-weight: 700; text-align: center; }
.info { min-width: 0; overflow-wrap: anywhere; } .n { font-weight: 600; display: flex; gap: 6px; flex-wrap: wrap; align-items: center; }
.row.out .n { color: var(--text-3); }
.plain { background: var(--inset); color: var(--text-2); }
.ra { display: flex; gap: 6px; flex-wrap: wrap; justify-content: flex-end; } .mini { padding: 3px 10px; font-size: 12.5px; }
.more { display: block; margin: 4px auto 12px; } .empty { text-align: center; padding: 40px 0; }
.foot { margin: 12px 0; } .foot :deep(svg) { width: 14px; height: 14px; vertical-align: -2px; }
.act { position: sticky; bottom: -8px; padding: 12px 16px; border-radius: 14px; box-shadow: var(--shadow); display: flex; justify-content: space-between; align-items: center; gap: 12px; flex-wrap: wrap; background: var(--surface); border: 1px solid var(--line-strong); }
@media (max-width: 760px) {
  .hero { grid-template-columns: 1fr; } .bb :deep(.bot) { max-width: 140px; } .kinds li { grid-template-columns: 1fr; gap: 0; }
  .tabs { grid-template-columns: 1fr; } .row { grid-template-columns: 20px minmax(0, 1fr); } .ra { grid-column: 2; justify-content: flex-start; }
}
</style>
