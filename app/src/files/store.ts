import { computed, reactive } from 'vue'
import { filesApi, type FileSession, type Group, type Kind, type Mode, type Progress, type Report, type Root } from './api'
import { ft } from './i18n'

/** 界面里的一组：`keep` 是保留的那份，`picked` 是要移走的。 */
export type UiGroup = Group & { keep: string; picked: Set<string> }
type Info = Omit<Report, 'groups'>

export const fs = reactive({
  phase: 'start' as 'start' | 'scanning' | 'results',
  roots: [] as (Root & { on: boolean })[],
  progress: null as Progress | null,
  info: null as Info | null,
  groups: [] as UiGroup[],
  tab: 'same' as Kind,
  busy: false,
  error: '',
  last: null as FileSession | null,
})

export const KINDS: Kind[] = ['same', 'version', 'name']
export const byKind = computed(() => {
  const m: Record<Kind, UiGroup[]> = { same: [], version: [], name: [] }
  for (const g of fs.groups) m[g.kind].push(g)
  return m
})
export const extra = (g: UiGroup) => g.files.reduce((a, f) => a + (f.path === g.keep ? 0 : f.size), 0)
export const current = computed(() => byKind.value[fs.tab])
export const selection = computed(() => {
  let n = 0, bytes = 0
  for (const g of current.value) for (const f of g.files) if (g.picked.has(f.path)) { n++; bytes += f.size }
  return { n, bytes }
})

async function run(f: () => Promise<void>) {
  fs.busy = true
  fs.error = ''
  try { await f() } catch (e) {
    const m = e instanceof Error ? e.message : String(e)
    fs.error = m === 'system_folder' ? ft('systemFolder') : m
  } finally { fs.busy = false }
}

const KEY = 'mo.files.roots'
export async function loadRoots() {
  if (fs.roots.length) return
  await run(async () => {
    let saved: { off: string[]; custom: string[] } = { off: [], custom: [] }
    try { saved = { ...saved, ...JSON.parse(localStorage.getItem(KEY) ?? '{}') } } catch { /* 损坏的本地设置按默认处理 */ }
    const known = await (await filesApi()).roots()
    const custom = saved.custom.filter((p) => !known.some((k) => k.path === p)).map((path): Root => ({ path, kind: 'custom' }))
    fs.roots = [...known, ...custom].map((r) => ({ ...r, on: !saved.off.includes(r.path) }))
  })
}
function saveRoots() {
  localStorage.setItem(KEY, JSON.stringify({ off: fs.roots.filter((r) => !r.on).map((r) => r.path), custom: fs.roots.filter((r) => r.kind === 'custom').map((r) => r.path) }))
}
export function toggleRoot(r: Root & { on: boolean }) { r.on = !r.on; saveRoots() }
export function dropRoot(path: string) { fs.roots = fs.roots.filter((r) => r.path !== path); saveRoots() }
export async function addRoot() {
  await run(async () => {
    const p = await (await filesApi()).pick()
    if (!p) return
    const had = fs.roots.find((r) => r.path.toLowerCase() === p.toLowerCase())
    if (had) had.on = true
    else fs.roots.push({ path: p, kind: 'custom', on: true })
    saveRoots()
  })
}

export async function search() {
  fs.phase = 'scanning'
  fs.progress = null
  fs.last = null
  fs.groups = []
  await run(async () => {
    const { groups, ...info } = await (await filesApi()).scan(fs.roots.filter((r) => r.on).map((r) => r.path), (p) => { fs.progress = p })
    fs.info = info
    fs.groups = groups.map((g) => ({ ...g, keep: g.files[0].path, picked: new Set(g.files.filter((f) => f.suggested).map((f) => f.path)) }))
    fs.tab = KINDS.find((k) => byKind.value[k].length) ?? 'same'
    fs.phase = 'results'
  })
  if (fs.phase === 'scanning') fs.phase = 'start'
}
export async function stop() { await (await filesApi()).cancel() }

export function setKeep(g: UiGroup, path: string) {
  // 原来保留的那份换成待移走，前提是新保留的那份本来就要移走
  if (g.picked.delete(path)) g.picked.add(g.keep)
  g.keep = path
}
export function toggle(g: UiGroup, path: string) {
  if (path !== g.keep && !g.picked.delete(path)) g.picked.add(path)
}
export function bulk(mode: 'suggested' | 'all' | 'none') {
  for (const g of current.value) {
    // 多版本里带提醒的组必须逐个看，不参与批量选择
    if (mode === 'none' || g.hints.length) { g.picked = new Set(); continue }
    if (mode === 'suggested' || g.kind === 'version') g.keep = g.files[0].path
    g.picked = new Set(g.files.filter((f) => f.path !== g.keep && (mode === 'all' || f.suggested)).map((f) => f.path))
  }
}

export async function apply(mode: Mode) {
  await run(async () => {
    const picks = current.value.filter((g) => g.picked.size).map((g) => ({ group: g.id, keep: g.keep, remove: [...g.picked] }))
    const s = await (await filesApi()).apply(mode, picks)
    fs.last = s
    const gone = new Set(s.entries.filter((e) => e.status === 'done').map((e) => e.original))
    for (const g of fs.groups) {
      g.files = g.files.filter((f) => !gone.has(f.path))
      for (const p of gone) g.picked.delete(p)
      // 其他分类里保留的那份可能刚被移走
      if (g.files.length && !g.files.some((f) => f.path === g.keep)) { g.keep = g.files[0].path; g.picked.delete(g.keep) }
    }
    fs.groups = fs.groups.filter((g) => g.files.length > 1)
  })
}
