import { computed, reactive } from 'vue'
import { api } from './api'
import { t } from './i18n'
import { isTrusted, settings } from './settings'
import type { BoostItem, HelperInfo, PlanItem, RunState, Session, SysStats } from './types'
import type { MascotState } from './components/Mascot.vue'

/** 打开 → 提速 → 后台体检 → 结果 → 处理 → 完成 */
export type Phase = 'start' | 'boosting' | 'boosted' | 'results' | 'fixing' | 'done'

export type Group = 'browser' | 'software' | 'process' | 'startup' | 'task' | 'optimize' | 'system' | 'unknown'
export const GROUPS: { id: Group; icon: string; sev: 'hi' | 'mid' | 'lo' | 'info' }[] = [
  { id: 'browser', icon: 'web', sev: 'hi' },
  { id: 'software', icon: 'pkg', sev: 'hi' },
  { id: 'system', icon: 'shield', sev: 'hi' },
  { id: 'process', icon: 'proc', sev: 'mid' },
  { id: 'startup', icon: 'boot', sev: 'mid' },
  { id: 'task', icon: 'task', sev: 'mid' },
  { id: 'optimize', icon: 'svc', sev: 'lo' },
  { id: 'unknown', icon: 'cloud', sev: 'info' },
]

export type Item = PlanItem & { trusted: boolean }

export function groupOf(p: PlanItem): Group {
  if (p.verdict === 'unknown') return 'unknown'
  switch (p.category) {
    case 'browser': return 'browser'
    case 'software': return 'software'
    case 'optimize': return 'optimize'
    case 'process': return 'process'
    case 'startup': return 'startup'
    case 'task': return 'task'
    case 'service': return p.verdict === 'tweak' ? 'optimize' : 'startup'
    default: return 'system'
  }
}

export const state = reactive({
  phase: 'start' as Phase,
  busy: false,
  error: '',
  helper: null as HelperInfo | null,
  boost: [] as (BoostItem & { checked: boolean })[],
  suspended: [] as { pid: number; name: string }[],
  before: null as SysStats | null,
  after: null as SysStats | null,
  boostMs: 0,
  boostFailed: false,
  scanFailed: false,
  resuming: false,
  notice: '',
  scanning: false,
  scanStage: '',
  scanPercent: 0,
  plan: [] as Item[],
  groupOn: {} as Record<string, boolean>,
  conflictDismissed: false,
  openGroup: null as Group | null,
  lastSession: null as Session | null,
  fixPercent: 0,
  scannedAt: 0,
})

export const issues = computed(() => state.plan.filter((p) => p.verdict !== 'benign'))
export const groups = computed(() =>
  GROUPS.map((g) => {
    const items = issues.value.filter((p) => groupOf(p) === g.id)
    return { ...g, items, on: state.groupOn[g.id] ?? g.id !== 'unknown', selected: items.filter((i) => i.checked && i.actions.length) }
  }).filter((g) => g.items.length),
)
/** 真正的问题数：待云端分析的只是「不认识」，不能算作问题。 */
export const problems = computed(() => issues.value.filter((p) => p.verdict !== 'unknown'))
/** 有签名的后台软件：不自动挂起，列出来由用户点。 */
export const askable = computed(() => {
  const paused = new Set(state.suspended.map((s) => s.pid))
  return state.boost.filter((b) => b.decision === 'ask' && !b.windowed && !paused.has(b.pid) && !isTrusted(b.path))
})
/** 一键处理时真正会执行的项目：所在类别打开、且本项勾选。 */
export const toFix = computed(() => groups.value.filter((g) => g.on && g.id !== 'unknown').flatMap((g) => g.selected))
export const conflicts = computed(() => issues.value.filter((p) => p.tags.includes('conflict')))

/** 健康分：按严重程度扣分，只是直观提示，不是精确度量。 */
export const score = computed(() => {
  let s = 100
  for (const p of issues.value) {
    s -= p.verdict === 'malicious' ? 8 : p.verdict === 'pup' ? 5 : p.verdict === 'suspicious' ? 3 : p.verdict === 'tweak' ? 1 : 0
  }
  return Math.max(20, s)
})
export const scoreAfter = computed(() => {
  const fixed = new Set(toFix.value.map((p) => p.id))
  let s = 100
  for (const p of issues.value.filter((x) => !fixed.has(x.id))) {
    s -= p.verdict === 'malicious' ? 8 : p.verdict === 'pup' ? 5 : p.verdict === 'suspicious' ? 3 : p.verdict === 'tweak' ? 1 : 0
  }
  return Math.max(20, s)
})

export const mascot = computed<MascotState>(() => {
  if (state.error) return 'alert'
  switch (state.phase) {
    case 'boosting': return 'fix'
    case 'boosted': return state.scanning ? 'scan' : 'done'
    case 'fixing': return 'fix'
    case 'done': return 'done'
    case 'results': return issues.value.some((p) => p.verdict === 'malicious' || p.tags.includes('conflict')) ? 'alert' : 'idle'
    default: return 'idle'
  }
})

export const errText = (e: unknown) => (e instanceof Error ? e.message : String(e))

let running = 0
async function run<T>(f: () => Promise<T>): Promise<T | undefined> {
  running++
  state.busy = true
  state.error = ''
  try { return await f() } catch (e) { state.error = errText(e) } finally { state.busy = --running > 0 }
}

function publish(s: Partial<RunState>) {
  const base: RunState = { phase: 'idle', title: '', detail: '', percent: 0 }
  void api().then((a) => a.broadcast({ ...base, ...s }))
}

export async function ensureHelper() {
  // 每次都调用：已连接时直接返回，连接断开过则会重新启动助手
  state.helper = await (await api()).start()
}

/** 打开即提速：拿权限 → 记录负载 → 挂起建议项 → 再测负载 → 后台体检。 */
export async function quickBoost() {
  const a = await api()
  state.phase = 'boosting'
  state.boostFailed = false
  const t0 = performance.now()
  const ok = await run(async () => {
    state.before = await a.stats().catch(() => null)
    await ensureHelper()
    const list = await a.boostPlan()
    state.boost = list.map((b) => {
      // 关掉「保护有窗口的程序」后，有窗口的也一并挂起；系统、安全软件和可信厂商始终是 keep
      const decision = !settings.protectWindowed && b.windowed && b.decision === 'ask' ? 'suspend' : b.decision
      return { ...b, decision, checked: decision === 'suspend' && !isTrusted(b.path) }
    })
    const pick = state.boost.filter((b) => b.checked)
    if (pick.length) {
      publish({ phase: 'boost', title: t('step.boost'), detail: `${pick.length}`, percent: 50 })
      const r = await a.suspend(pick.map((b) => b.pid))
      const done = new Set(r.ok)
      state.suspended = pick.filter((b) => done.has(b.pid)).map((b) => ({ pid: b.pid, name: b.name }))
    }
    // 给系统一点时间回落，再测一次
    await new Promise((r) => setTimeout(r, new URLSearchParams(location.search).has('fast') ? 0 : 1200))
    state.after = await a.stats().catch(() => null)
    return true
  })
  state.boostMs = Math.round(performance.now() - t0)
  state.boostFailed = !ok
  state.phase = 'boosted'
  if (ok) void startScan(false)
}

async function resume(pids: number[]) {
  state.resuming = true
  await run(async () => {
    const r = await (await api()).resume(pids)
    state.suspended = state.suspended.filter((p) => !r.ok.includes(p.pid))
    if (r.failed.length) throw new Error(r.failed.map((f) => f[1]).join('；'))
  })
  state.resuming = false
}
export const resumeAll = () => resume(state.suspended.map((s) => s.pid))
export const resumeOne = (pid: number) => resume([pid])

export async function suspendOne(b: BoostItem) {
  await run(async () => {
    const r = await (await api()).suspend([b.pid])
    if (r.failed.length) throw new Error(r.failed[0][1])
    state.suspended.push({ pid: b.pid, name: b.name })
  })
}

/** 体检；`show` 为 true 时直接切到结果页（重新体检），否则留在提速页后台跑。 */
export async function startScan(show = true) {
  if (state.scanning) return
  state.scanning = true
  state.scanFailed = false
  state.notice = ''
  state.scanStage = ''
  state.scanPercent = 0
  if (show) state.phase = 'boosted'
  const ok = await run(async () => {
    await ensureHelper()
    const items = await (await api()).scan((p) => {
      state.scanStage = p.stage
      state.scanPercent = p.percent
      publish({ phase: 'scan', title: t('float.scanning'), detail: p.stage, percent: p.percent })
    })
    state.plan = items.map((i) => {
      const trusted = isTrusted(i.target)
      return { ...i, tags: i.tags ?? [], trusted, checked: trusted ? false : i.checked && i.actions.length > 0 }
    })
    state.groupOn = {}
    state.scannedAt = Date.now()
    publish({ phase: 'alert', title: t('step.plan'), detail: t('res.found', { n: problems.value.length }), percent: 100 })
    return true
  })
  state.scanFailed = !ok
  state.scanning = false
}

export function setGroup(g: Group, on: boolean) { state.groupOn[g] = on }

export function setGroupItems(g: Group, mode: 'recommended' | 'all' | 'none') {
  for (const p of issues.value.filter((x) => groupOf(x) === g && x.actions.length && !x.trusted)) {
    p.checked = mode === 'all' ? true : mode === 'none' ? false : p.tags.includes('recommended') || p.verdict === 'malicious'
  }
  if (mode !== 'none') state.groupOn[g] = true
}

export async function doFix() {
  const chosen = toFix.value
  if (!chosen.length) return
  state.phase = 'fixing'
  state.fixPercent = 0
  const a = await api()
  if (settings.autoFloat) void a.showFloat().catch(() => {})
  const label = chosen.map((c) => c.name).slice(0, 3).join('、') + (chosen.length > 3 ? ` +${chosen.length - 3}` : '')
  const timer = setInterval(() => {
    state.fixPercent = Math.min(95, state.fixPercent + 7)
    const i = Math.min(chosen.length - 1, Math.floor((state.fixPercent / 100) * chosen.length))
    publish({ phase: 'fix', title: t('float.fixing', { d: `${i + 1} / ${chosen.length}` }), detail: chosen[i].actions[0]?.text ?? '', percent: state.fixPercent })
  }, 180)
  const s = await run(() => a.execute(label, chosen.map((c) => c.id), settings.restorePoint))
  clearInterval(timer)
  if (s) {
    state.lastSession = s
    state.fixPercent = 100
    state.phase = 'done'
    publish({ phase: 'done', title: t('step.done'), detail: `${s.entries.filter((e) => e.status === 'done').length} ✓`, percent: 100 })
  } else {
    state.phase = 'results'
    publish({ phase: 'alert', title: t('say.error', { msg: '' }), detail: state.error, percent: 0 })
  }
  // 自动缩到悬浮窗的，播完 3 秒结果后自动展开主窗口
  if (settings.autoFloat) setTimeout(() => void a.focusMain().catch(() => {}), 3000)
}

export function rescan() {
  state.lastSession = null
  state.plan = []
  state.scannedAt = 0
  void startScan(true)
}
