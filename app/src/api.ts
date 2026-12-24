import type { BoostItem, HelperInfo, PlanItem, RunState, ScanProgress, Session, SysStats, UpdateStatus } from './types'
import { demoApi } from './demo'

export interface Api {
  /** 启动提权助手并握手（会弹出 Windows UAC）。 */
  start(): Promise<HelperInfo>
  boostPlan(): Promise<BoostItem[]>
  /** 系统负载（普通权限即可读取）。 */
  stats(): Promise<SysStats>
  suspend(pids: number[]): Promise<{ ok: number[]; failed: [number, string][] }>
  resume(pids: number[]): Promise<{ ok: number[]; failed: [number, string][] }>
  scan(onProgress: (p: ScanProgress) => void): Promise<PlanItem[]>
  execute(label: string, ids: string[], restorePoint: boolean): Promise<Session>
  undo(sessionId: string, index?: number): Promise<Session>
  sessions(): Promise<Session[]>
  checkUpdate(): Promise<UpdateStatus>
  installUpdate(onProgress: (pct: number) => void): Promise<void>
  openDownloadPage(): Promise<void>
  /** 主窗口 ↔ 悬浮窗 */
  showFloat(): Promise<void>
  focusMain(): Promise<void>
  broadcast(s: RunState): Promise<void>
  onRunState(cb: (s: RunState) => void): Promise<() => void>
  isDemo: boolean
}

export function hasTauri(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window
}

async function tauriApi(): Promise<Api> {
  const { invoke, Channel } = await import('@tauri-apps/api/core')
  const { emit, listen } = await import('@tauri-apps/api/event')
  return {
    isDemo: false,
    start: () => invoke('helper_start'),
    boostPlan: () => invoke('boost_plan'),
    stats: () => invoke('sys_stats'),
    suspend: (pids) => invoke('suspend', { pids }),
    resume: (pids) => invoke('resume', { pids }),
    async scan(onProgress) {
      const ch = new Channel<ScanProgress>()
      ch.onmessage = onProgress
      return invoke('scan', { onProgress: ch })
    },
    execute: (label, ids, restorePoint) => invoke('execute', { label, ids, restorePoint }),
    undo: (sessionId, index) => invoke('undo', { sessionId, index: index ?? null }),
    sessions: () => invoke('list_sessions'),
    checkUpdate: () => invoke('check_update'),
    async installUpdate(onProgress) {
      const ch = new Channel<number>()
      ch.onmessage = onProgress
      await invoke('install_update', { onProgress: ch })
    },
    openDownloadPage: () => invoke('open_download_page'),
    showFloat: () => invoke('show_float'),
    focusMain: () => invoke('focus_main'),
    broadcast: (s) => emit('run-state', s),
    async onRunState(cb) {
      return listen<RunState>('run-state', (e) => cb(e.payload))
    },
  }
}

let cached: Promise<Api> | null = null
export function api(): Promise<Api> {
  if (!cached) cached = hasTauri() ? tauriApi() : Promise.resolve(demoApi())
  return cached
}
