<script setup lang="ts">
import { onMounted, reactive, ref, watch } from 'vue'
import { api, qs } from '../api'
import { KSTATUS, VERDICT, ago } from '../util'
import FingerprintDrawer from './FingerprintDrawer.vue'
import Pager from './Pager.vue'

const q = reactive({ q: '', status: '', verdict: '', page: 0 })
const data = ref<any>({ items: [], total: 0 })
const open = ref('')
async function load() { data.value = await api.get(`/fingerprints${qs(q)}`) }
onMounted(load)
// 换筛选条件时回到第一页，否则会停在不存在的页码上
watch(() => [q.status, q.verdict], () => { if (q.page) q.page = 0; else load() })
watch(() => q.page, load)
</script>

<template>
  <div class="stack">
    <div class="row">
      <input v-model="q.q" placeholder="搜索名称、签名者、路径、指纹" style="width:280px" @keyup.enter="q.page = 0; load()" />
      <select v-model="q.status"><option value="">全部状态</option><option v-for="(v, k) in KSTATUS" :key="k" :value="k">{{ v }}</option></select>
      <select v-model="q.verdict"><option value="">全部判定</option><option v-for="(v, k) in VERDICT" :key="k" :value="k">{{ v }}</option></select>
      <button @click="q.page = 0; load()">搜索</button>
      <span class="spacer" /><span class="muted">共 {{ data.total }} 个指纹</span>
    </div>
    <div class="card table-wrap">
      <table>
        <thead><tr><th>名称</th><th>类型</th><th>签名者</th><th>路径</th><th>判定</th><th>状态</th><th>设备</th><th>最近</th></tr></thead>
        <tbody>
          <tr v-for="f in data.items" :key="f.fingerprint" class="click" @click="open = f.fingerprint">
            <td><b>{{ f.name }}</b><div class="muted">{{ f.product }}</div></td>
            <td>{{ f.kind }}</td>
            <td>{{ f.signer ?? '无签名' }}</td>
            <td class="mono">{{ f.path }}</td>
            <td><span class="badge" :class="`b-${f.verdict ?? 'unknown'}`">{{ VERDICT[f.verdict ?? 'none'] }}</span><div v-if="f.confidence != null" class="muted">{{ f.confidence.toFixed(2) }}</div></td>
            <td><span class="badge" :class="`b-${f.status}`">{{ KSTATUS[f.status ?? 'none'] }}</span></td>
            <td>{{ f.device_count }}</td>
            <td>{{ ago(f.last_seen) }}</td>
          </tr>
        </tbody>
      </table>
      <div v-if="!data.items.length" class="empty">没有符合条件的指纹。客户端上报未知项后会出现在这里。</div>
    </div>
    <Pager v-model="q.page" :total="data.total" />
    <FingerprintDrawer v-if="open" :fp="open" @close="open = ''; load()" />
  </div>
</template>
