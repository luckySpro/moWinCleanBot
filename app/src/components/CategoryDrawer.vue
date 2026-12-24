<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { t } from '../i18n'
import { GROUPS, groupOf, issues, setGroupItems, state } from '../store'
import Icon from './Icon.vue'

const g = computed(() => GROUPS.find((x) => x.id === state.openGroup)!)
const items = computed(() => issues.value.filter((p) => groupOf(p) === state.openGroup))
const sel = computed(() => items.value.filter((i) => i.checked).length)
const mode = ref<'recommended' | 'all' | 'none' | null>(null)
const hasRec = computed(() => items.value.some((i) => i.tags.includes('recommended')))
function pick(m: 'recommended' | 'all' | 'none') { mode.value = m; setGroupItems(state.openGroup!, m) }
const close = () => (state.openGroup = null)
const esc = (e: KeyboardEvent) => e.key === 'Escape' && close()
onMounted(() => window.addEventListener('keydown', esc))
onUnmounted(() => window.removeEventListener('keydown', esc))
function tagClass(tag: string) { return tag === 'recommended' ? 't-lo' : tag === 'conflict' ? 't-hi' : tag === 'optional' ? 't-mid' : 't-info' }
</script>

<template>
  <div class="scrim" @click="close" />
  <aside class="drawer" :class="`sev-${g.sev}`" role="dialog" :aria-label="t(`g.${g.id}`)">
    <div class="dh">
      <div class="ic"><Icon :name="g.icon" /></div>
      <div><h3>{{ t(`g.${g.id}`) }} <span class="muted cnt">{{ items.length }}</span></h3>
        <div v-if="g.id === 'optimize' || g.id === 'unknown'" class="muted sub">{{ t(`gd.${g.id}` as 'gd.optimize') }}</div></div>
      <button class="ghost" :aria-label="t('dr.done')" @click="close">✕</button>
    </div>
    <div v-if="g.id !== 'unknown'" class="dtools">
      <div class="seg" role="group">
        <button v-if="hasRec" :class="{ on: mode === 'recommended' }" @click="pick('recommended')">{{ t('dr.rec') }}</button>
        <button :class="{ on: mode === 'all' }" @click="pick('all')">{{ t('dr.all') }}</button>
        <button :class="{ on: mode === 'none' }" @click="pick('none')">{{ t('dr.none') }}</button>
      </div>
    </div>
    <div class="items">
      <label v-for="p in items" :key="p.id" class="item">
        <div class="n">{{ p.name }}
          <span v-for="tg in p.tags.filter((x) => ['recommended', 'optional', 'conflict'].includes(x))" :key="tg" class="tag" :class="tagClass(tg)">{{ t(`tag.${tg}` as 'tag.recommended') }}</span>
          <span v-if="p.trusted" class="tag t-lo">{{ t('trusted') }}</span>
          <span v-else-if="p.protected" class="tag t-lo">{{ t('v.protected') }}</span>
          <span v-else-if="p.verdict !== 'tweak'" class="tag" :class="`b-${p.verdict}`">{{ t(`v.${p.verdict}` as 'v.malicious') }}</span>
        </div>
        <button v-if="p.actions.length && g.id !== 'unknown'" type="button" class="sw" role="switch" :aria-checked="p.checked" :aria-label="p.name" @click="p.checked = !p.checked" />
        <span v-else />
        <div class="m">{{ p.reason }}<template v-if="p.signer"> · {{ p.signer }}</template></div>
        <div class="m"><code>{{ p.location }}<template v-if="p.target"> → {{ p.target }}</template></code></div>
        <div v-for="(a, i) in p.actions" :key="i" class="m act">↳ {{ a.text }}</div>
        <div v-for="b in p.blocked" :key="b" class="m blocked">⛔ {{ t('note.blocked') }}{{ b }}</div>
      </label>
    </div>
    <div class="df"><span class="muted">{{ t('dr.sel', { n: sel, m: items.length }) }}</span><button class="primary" @click="close">{{ t('dr.done') }}</button></div>
  </aside>
</template>

<style scoped>
.scrim { position: fixed; inset: 0; background: rgba(0, 0, 0, .4); z-index: 20; }
.drawer { position: fixed; right: 0; top: 0; bottom: 0; width: min(520px, 94vw); background: var(--surface); border-left: 1px solid var(--line-strong);
  box-shadow: -20px 0 50px rgba(0, 0, 0, .3); display: grid; grid-template-rows: auto auto minmax(0, 1fr) auto; z-index: 21; }
.dh { padding: 16px 18px 10px; display: grid; grid-template-columns: 38px minmax(0, 1fr) auto; gap: 12px; align-items: center; }
.dh .ic { width: 38px; height: 38px; border-radius: 11px; background: var(--inset); display: grid; place-items: center; color: var(--sev); }
.dh h3 { font-size: 17px; } .cnt { font: 500 13px system-ui; } .sub { font-size: 12.5px; }
.dtools { padding: 0 18px 10px; }
.items { overflow: auto; padding: 0 10px; }
.item { display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: 4px 12px; padding: 10px 8px; border-top: 1px solid var(--line); align-items: start; }
.item:first-child { border-top: 0; }
.n { font-weight: 600; overflow-wrap: anywhere; display: flex; gap: 6px; flex-wrap: wrap; align-items: center; }
.m { grid-column: 1 / -1; font-size: 12.5px; color: var(--text-3); overflow-wrap: anywhere; }
.m code { font: 12px ui-monospace, Consolas, monospace; color: var(--text-2); }
.m.act { color: var(--text-2); } .m.blocked { color: var(--danger); }
.df { padding: 12px 18px; border-top: 1px solid var(--line); display: flex; justify-content: space-between; align-items: center; gap: 10px; }
</style>
