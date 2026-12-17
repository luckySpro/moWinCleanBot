<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { api } from '../api'
import { REC, run, time } from '../util'

const items = ref<any[]>([])
const meta = ref<any>(null)
const cat = ref('')
const editing = ref<any>(null)
const isNew = ref(false)
async function load() { items.value = (await api.get('/apps')).items }
onMounted(async () => { meta.value = await api.get('/meta'); load() })
const catLabel = (c: string) => meta.value?.categories.find((x: any) => x.id === c)?.label ?? c
const lines = (a: string[]) => a.join('\n')
const split = (s: string) => s.split('\n').map((x) => x.trim()).filter(Boolean)
function edit(a: any) {
  editing.value = { ...a, signers: lines(a.signers), images: lines(a.images), services: lines(a.services) }
  isNew.value = false
}
function create() {
  editing.value = { id: '', name: '', category: 'rogue_security', signers: '', images: '', services: '', advice_zh: '', uninstall_zh: '', recommendation: 'uninstall', enabled: true }
  isNew.value = true
}
async function save() {
  const e = editing.value
  const body = { ...e, signers: split(e.signers), images: split(e.images), services: split(e.services) }
  if (await run(api.put(`/apps/${encodeURIComponent(e.id)}`, body), '已保存，客户端下次拉取建议时生效')) { editing.value = null; load() }
}
async function remove() {
  if (confirm(`删除「${editing.value.name}」？`) && (await run(api.del(`/apps/${encodeURIComponent(editing.value.id)}`), '已删除'))) { editing.value = null; load() }
}
</script>

<template>
  <div class="stack">
    <div class="row">
      <div class="tabs">
        <button :aria-pressed="cat === ''" @click="cat = ''">全部</button>
        <button v-for="c in meta?.categories ?? []" :key="c.id" :aria-pressed="cat === c.id" @click="cat = c.id">{{ c.label }}</button>
      </div>
      <span class="spacer" /><button class="primary" @click="create">新增应用</button>
    </div>
    <p class="muted" style="margin:0">每个应用的处置建议（如捆绑推广型安全软件的卸载步骤、可关闭的系统服务）。客户端通过 <code>/v1/advice</code> 拉取签名后的列表，按签名者、进程名、服务名识别后给出专门提示。</p>
    <div class="card table-wrap">
      <table>
        <thead><tr><th>应用</th><th>分类</th><th>建议</th><th>识别</th><th>关联规则</th><th>更新</th></tr></thead>
        <tbody>
          <tr v-for="a in items.filter((x) => !cat || x.category === cat)" :key="a.id" class="click" @click="edit(a)">
            <td><b>{{ a.name }}</b><span v-if="!a.enabled" class="badge" style="margin-left:6px">已停用</span><div class="muted">{{ a.advice_zh }}</div></td>
            <td>{{ catLabel(a.category) }}</td>
            <td><span class="badge" :class="`b-${a.recommendation}`">{{ REC[a.recommendation] }}</span></td>
            <td class="mono">{{ [...a.images, ...a.services.map((s: string) => 'svc:' + s), ...a.signers].join(' ') }}</td>
            <td class="mono">{{ a.rules.join(' ') || '—' }}</td>
            <td>{{ time(a.updated_at) }}</td>
          </tr>
        </tbody>
      </table>
    </div>
    <template v-if="editing && meta">
      <div class="drawer-mask" @click="editing = null" />
      <aside class="drawer" role="dialog" aria-label="编辑应用档案">
        <div class="row"><h2 style="margin:0">{{ isNew ? '新增应用' : editing.name }}</h2><span class="spacer" /><button class="ghost" @click="editing = null">关闭</button></div>
        <form class="stack" @submit.prevent="save">
          <div class="grid3">
            <label class="field">ID（字母数字 - _）<input v-model="editing.id" :disabled="!isNew" required /></label>
            <label class="field">分类<select v-model="editing.category"><option v-for="c in meta.categories" :key="c.id" :value="c.id">{{ c.label }}</option></select></label>
            <label class="field">建议<select v-model="editing.recommendation"><option v-for="r in meta.recommendations" :key="r" :value="r">{{ REC[r] }}</option></select></label>
          </div>
          <label class="field">名称<input v-model="editing.name" required /></label>
          <div class="grid3">
            <label class="field">签名者（每行一个）<textarea v-model="editing.signers" rows="3" /></label>
            <label class="field">进程映像名<textarea v-model="editing.images" rows="3" /></label>
            <label class="field">服务名<textarea v-model="editing.services" rows="3" /></label>
          </div>
          <label class="field">给用户的说明（客观描述影响）<textarea v-model="editing.advice_zh" rows="3" required /></label>
          <label class="field">卸载/关闭步骤<textarea v-model="editing.uninstall_zh" rows="3" /></label>
          <label class="row"><input v-model="editing.enabled" type="checkbox" /> 启用（停用后不再下发给客户端）</label>
          <div class="row"><button class="primary">保存</button><button v-if="!isNew" type="button" class="danger" @click="remove">删除</button></div>
        </form>
      </aside>
    </template>
  </div>
</template>
