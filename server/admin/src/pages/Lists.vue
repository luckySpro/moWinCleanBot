<script setup lang="ts">
import { onMounted, reactive, ref } from 'vue'
import { api } from '../api'
import { run, time } from '../util'

const props = defineProps<{ me: any }>()
const data = ref<any>(null)
const form = reactive({ table: 'whitelist', kind: 'signer', value: '', note: '' })
const KIND: Record<string, string> = { signer: '可信签名者', sha256: '可信文件哈希', process: '受保护进程', service: '受保护服务', path_prefix: '受保护目录' }
async function load() { data.value = await api.get('/lists') }
onMounted(load)
async function add() {
  if (await run(api.post('/lists', form), '已添加并重新发布规则包')) { form.value = ''; form.note = ''; load() }
}
async function del(table: string, x: any) {
  if (confirm(`删除 ${x.value}？`) && (await run(api.post('/lists/delete', { table, kind: x.kind, value: x.value }), '已删除并重新发布规则包'))) load()
}
function setTable(t: string) { form.table = t; form.kind = t === 'whitelist' ? 'signer' : 'process' }
</script>

<template>
  <div v-if="data" class="stack">
    <form v-if="props.me.role === 'admin'" class="card row" @submit.prevent="add">
      <select :value="form.table" @change="setTable(($event.target as HTMLSelectElement).value)"><option value="whitelist">白名单</option><option value="protected">保护项</option></select>
      <select v-model="form.kind">
        <template v-if="form.table === 'whitelist'"><option value="signer">签名者</option><option value="sha256">SHA-256</option></template>
        <template v-else><option value="process">进程名</option><option value="service">服务名</option><option value="path_prefix">目录前缀</option></template>
      </select>
      <input v-model="form.value" placeholder="值" required style="flex:1;min-width:200px" />
      <input v-model="form.note" placeholder="备注" />
      <button class="primary">添加</button>
    </form>
    <div class="grid2">
      <div class="card">
        <h2>白名单</h2>
        <p class="muted">命中即判正常；AI 和规则都不能把白名单签名者判为恶意。</p>
        <table><tbody><tr v-for="x in data.whitelist" :key="x.kind + x.value">
          <td><span class="badge">{{ KIND[x.kind] }}</span></td><td class="mono">{{ x.value }}<div class="muted">{{ x.note }}</div></td><td class="muted">{{ time(x.created_at) }}</td>
          <td><button v-if="props.me.role === 'admin'" class="small danger" @click="del('whitelist', x)">删除</button></td></tr></tbody></table>
      </div>
      <div class="card">
        <h2>追加保护项</h2>
        <p class="muted">客户端内置的系统进程、服务与目录保护不能删除，这里只能追加。</p>
        <table><tbody><tr v-for="x in data.protected" :key="x.kind + x.value">
          <td><span class="badge">{{ KIND[x.kind] }}</span></td><td class="mono">{{ x.value }}<div class="muted">{{ x.note }}</div></td><td class="muted">{{ time(x.created_at) }}</td>
          <td><button v-if="props.me.role === 'admin'" class="small danger" @click="del('protected', x)">删除</button></td></tr></tbody></table>
        <div v-if="!data.protected.length" class="empty">暂无追加项</div>
      </div>
    </div>
  </div>
</template>
