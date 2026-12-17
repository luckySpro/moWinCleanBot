<script setup lang="ts">
import { computed, onMounted, ref, shallowRef, watch } from 'vue'
import { api } from './api'
import { toast } from './util'
import Login from './pages/Login.vue'
import Dashboard from './pages/Dashboard.vue'
import Review from './pages/Review.vue'
import Fingerprints from './pages/Fingerprints.vue'
import Rules from './pages/Rules.vue'
import Apps from './pages/Apps.vue'
import Lists from './pages/Lists.vue'
import Packs from './pages/Packs.vue'
import Devices from './pages/Devices.vue'
import Users from './pages/Users.vue'
import Billing from './pages/Billing.vue'
import Jobs from './pages/Jobs.vue'
import Settings from './pages/Settings.vue'

const me = ref<any>(null)
const ready = ref(false)
const navOpen = ref(false)

const groups = [
  { title: '特征与规则', items: [
    { id: 'dashboard', label: '概览', comp: Dashboard },
    { id: 'review', label: '审核队列', comp: Review },
    { id: 'fingerprints', label: '特征库', comp: Fingerprints },
    { id: 'rules', label: '规则', comp: Rules },
    { id: 'apps', label: '应用档案', comp: Apps },
    { id: 'lists', label: '白名单与保护', comp: Lists },
    { id: 'packs', label: '规则包发布', comp: Packs },
  ] },
  { title: '用户与计费', items: [
    { id: 'devices', label: '设备', comp: Devices },
    { id: 'users', label: '账号', comp: Users },
    { id: 'billing', label: '订单与额度', comp: Billing },
  ] },
  { title: '系统', items: [
    { id: 'jobs', label: 'AI 任务', comp: Jobs },
    { id: 'settings', label: '设置', comp: Settings },
  ] },
]
const all = groups.flatMap((g) => g.items)
const route = ref((location.hash.slice(2) || 'dashboard').split('?')[0])
window.addEventListener('hashchange', () => { route.value = (location.hash.slice(2) || 'dashboard').split('?')[0]; navOpen.value = false })
const page = shallowRef<any>(Dashboard)
watch(route, (r) => { page.value = (all.find((x) => x.id === r) ?? all[0]).comp }, { immediate: true })
const title = computed(() => (all.find((x) => x.id === route.value) ?? all[0]).label)

const dark = ref(document.documentElement.dataset.theme === 'dark')
function toggleTheme() {
  dark.value = !dark.value
  document.documentElement.dataset.theme = dark.value ? 'dark' : 'light'
  localStorage.setItem('mowin-admin-theme', dark.value ? 'dark' : 'light')
}

async function loadMe() {
  try { me.value = await api.get('/me') } catch { me.value = null }
  ready.value = true
}
async function logout() {
  try { await api.post('/logout') } catch { /* 已过期 */ }
  me.value = null
}
window.addEventListener('mowin-logout', () => { me.value = null })
onMounted(loadMe)
</script>

<template>
  <div v-if="!ready" class="empty">加载中…</div>
  <Login v-else-if="!me" @done="loadMe" />
  <div v-else class="shell">
    <aside :class="{ open: navOpen }">
      <div class="brand"><span class="logo">墨</span><div><b>墨小净</b><small>管理后台</small></div></div>
      <nav>
        <template v-for="g in groups" :key="g.title">
          <div class="group">{{ g.title }}</div>
          <a v-for="it in g.items" :key="it.id" :href="`#/${it.id}`" :aria-current="route === it.id ? 'page' : undefined">{{ it.label }}</a>
        </template>
      </nav>
    </aside>
    <div class="main">
      <header>
        <button class="ghost menu" aria-label="菜单" @click="navOpen = !navOpen">☰</button>
        <h1>{{ title }}</h1>
        <span class="spacer" />
        <button class="ghost" :aria-label="dark ? '切换到浅色' : '切换到深色'" @click="toggleTheme">{{ dark ? '浅色' : '深色' }}</button>
        <span class="muted">{{ me.username }}<span v-if="me.role !== 'admin'">（审核员）</span></span>
        <button class="ghost" @click="logout">退出</button>
      </header>
      <main><component :is="page" :key="route" :me="me" /></main>
    </div>
  </div>
  <div v-if="toast.text" class="toast" :class="toast.kind" role="status">{{ toast.text }}</div>
</template>

<style scoped>
.shell { display: grid; grid-template-columns: 208px minmax(0, 1fr); min-height: 100%; }
aside { background: var(--surface); border-right: 1px solid var(--line); padding: 16px 12px; position: sticky; top: 0; height: 100vh; overflow-y: auto; }
.brand { display: flex; gap: 10px; align-items: center; padding: 4px 8px 16px; }
.brand b { display: block; font-family: "Noto Serif SC", serif; font-size: 17px; }
.brand small { color: var(--text-3); }
.logo { width: 36px; height: 36px; border-radius: 10px; display: grid; place-items: center; background: var(--accent); color: var(--on-accent);
  font-family: "Noto Serif SC", serif; font-size: 20px; font-weight: 700; }
nav { display: flex; flex-direction: column; gap: 2px; }
.group { font-size: 12px; color: var(--text-3); padding: 12px 10px 4px; }
nav a { color: var(--text-2); text-decoration: none; padding: 6px 10px; border-radius: 8px; }
nav a:hover { background: var(--inset); }
nav a[aria-current="page"] { background: var(--accent-soft); color: var(--accent); font-weight: 600; }
.main { min-width: 0; display: flex; flex-direction: column; }
header { display: flex; align-items: center; gap: 8px; padding: 12px 24px; border-bottom: 1px solid var(--line); background: var(--bg); position: sticky; top: 0; z-index: 5; }
header h1 { margin: 0; }
main { padding: 20px 24px 48px; min-width: 0; }
.menu { display: none; }
@media (max-width: 860px) {
  .shell { grid-template-columns: minmax(0, 1fr); }
  aside { position: fixed; left: 0; top: 0; z-index: 30; width: 230px; transform: translateX(-100%); transition: transform .2s; }
  aside.open { transform: none; box-shadow: 0 0 40px rgba(0,0,0,.3); }
  .menu { display: inline-block; }
  header, main { padding-left: 14px; padding-right: 14px; }
}
</style>
