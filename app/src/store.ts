import { computed, reactive } from 'vue'
import { api } from './api'
import { t } from './i18n'
import { isTrusted, settings } from './settings'
import type { BoostItem, HelperInfo, PlanItem, RunState, Session } from './types'
import type { MascotState } from './components/Mascot.vue'

export type Phase = 'welcome' | 'boost' | 'scan' | 'plan' | 'fix' | 'done'

export const state = reactive({
  phase: 'welcome' as Phase,
  busy: false,
  error: '',
  helper: null as HelperInfo | null,
  boost: [] as (BoostItem & { checked: boolean })[],
  suspended: [] as number[],
  scanStage: '',
  scanPercent: 0,
  plan: [] as (PlanItem & { trusted: boolean })[],
  lastSession: null as Session | null,
  fixPercent: 0,
})

export const mascot = computed<MascotState>(() => {
  if (state.error) return 'alert'
  switch (state.phase) {
    case 'scan': return 'scan'
    case 'fix': return 'fix'
    case 'done': return 'done'
    case 'plan': return state.plan.some((p) => p.verdict === 'malicious') ? 'alert' : 'idle'
    default: return 'idle'
  }
})

export const speech = computed(() => {
  if (state.error) return t('say.error', { msg: state.error })
  switch (state.phase) {
    case 'boost': return t('say.boost')
    case 'scan': return state.suspended.length && !state.scanStage ? t('say.boosted', { n: state.suspended.length }) : t('say.scan', { stage: state.scanStage })
    case 'plan': return t('say.plan', { n: issues.value.length, c: state.plan.filter((p) => p.checked).length })
    case 'fix': return t('say.fix')
    case 'done': return t('say.done')
    default: return t('say.welcome')
  }
})

export const issues = computed(() => state.plan.filter((p) => p.verdict !== 'benign'))

async function run<T>(f: () => Promise<T>): Promise<T | undefined> {
  state.busy = true
  state.error = ''
  try { return await f() } catch (e) { state.error = e instanceof Error ? e.message : String(e) } finally { state.busy = false }
}

function publish(s: Partial<RunState>) {
  const base: RunState = { phase: 'idle', title: '', detail: '', percent: 0 }
  void api().then((a) => a.broadcast({ ...base, ...s }))
}

export async function ensureHelper() {
  if (!state.helper) state.helper = (await (await api()).start())
}

export async function startBoost() {
  await run(async () => {
    await ensureHelper()
    const list = await (await api()).boostPlan()
    state.boost = list.map((b) => {
      // 关闭「保护有窗口的程序」时，这类进程改为由用户决定（仍默认不勾选）
      const decision = !settings.protectWindowed && b.windowed && b.decision === 'keep' ? 'ask' : b.decision
      return { ...b, decision, checked: decision === 'suspend' && !isTrusted(b.path) }
    })
    state.phase = 'boost'
  })
}

export async function doSuspend() {
  const pids = state.boost.filter((b) => b.checked && b.decision !== 'keep').map((b) => b.pid)
  await run(async () => {
    publish({ phase: 'boost', title: t('step.boost'), percent: 50 })
    const r = await (await api()).suspend(pids)
    state.suspended = [...new Set([...state.suspended, ...r.ok])]
  })
  await startScan()
}

export async function resumeAll() {
  await run(async () => {
    const r = await (await api()).resume(state.suspended)
    state.suspended = state.suspended.filter((p) => !r.ok.includes(p))
  })
}

export async function startScan() {
  state.phase = 'scan'
  state.scanStage = ''
  state.scanPercent = 0
  await run(async () => {
    await ensureHelper()
    const items = await (await api()).scan((p) => {
      state.scanStage = p.stage
      state.scanPercent = p.percent
      publish({ phase: 'scan', title: t('float.scanning'), detail: p.stage, percent: p.percent })
    })
    state.plan = items.map((i) => {
      const trusted = isTrusted(i.target)
      return { ...i, trusted, checked: trusted ? false : i.checked && i.actions.length > 0 }
    })
    state.phase = 'plan'
    publish({ phase: 'alert', title: t('step.plan'), detail: t('say.plan', { n: issues.value.length, c: state.plan.filter((p) => p.checked).length }), percent: 100 })
  })
}

export async function doFix() {
  const chosen = state.plan.filter((p) => p.checked && p.actions.length)
  if (!chosen.length) return
  state.phase = 'fix'
  state.fixPercent = 0
  const a = await api()
  if (settings.autoFloat) void a.showFloat()
  const label = chosen.map((c) => c.name).slice(0, 3).join('、') + (chosen.length > 3 ? ` 等 ${chosen.length} 项` : '')
  // 执行在助手里一次完成；这里按项目数推进度，让悬浮窗有反馈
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
    const done = s.entries.filter((e) => e.status === 'done').length
    publish({ phase: 'done', title: t('step.done'), detail: `${done} ✓`, percent: 100 })
  } else {
    state.phase = 'plan'
    publish({ phase: 'alert', title: t('say.error', { msg: '' }), detail: state.error, percent: 0 })
  }
}

export function restart() {
  state.phase = 'welcome'
  state.plan = []
  state.boost = []
  state.error = ''
  state.lastSession = null
  publish({ phase: 'idle' })
}
