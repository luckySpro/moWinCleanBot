// 界面与后端之间的 DTO。Rust 端（src-tauri/src/dto.rs）把助手协议转换成这些结构，界面不直接依赖核心类型。

export type Verdict = 'benign' | 'tweak' | 'unknown' | 'suspicious' | 'pup' | 'malicious'
export type Decision = 'suspend' | 'ask' | 'keep'

export interface BoostItem {
  pid: number
  name: string
  path?: string
  decision: Decision
  reason: string
  cpu?: number
  /** 有可见窗口（用户正在使用） */
  windowed?: boolean
}

export interface PlanAction { kind: string; text: string; destructive: boolean }

export interface PlanItem {
  id: string
  category: 'process' | 'startup' | 'task' | 'service' | 'browser' | 'system' | 'software' | 'optimize' | 'other'
  name: string
  location: string
  target?: string
  signer?: string
  verdict: Verdict
  confidence: number
  source: string
  reason: string
  actions: PlanAction[]
  blocked: string[]
  checked: boolean
  protected: boolean
  /** conflict：会拦截/还原修复的软件；recommended / optional：优化档位 */
  tags: string[]
}

export interface ScanProgress { stage: string; found: number; percent: number }

export interface SessionEntry { text: string; status: 'done' | 'failed' | 'skipped' | 'undone'; reason?: string; undoable: boolean }
export interface Session {
  id: string
  label: string
  createdAt: string
  restorePoint: boolean | null
  entries: SessionEntry[]
  /** 本次撤销中失败的条目说明 */
  errors?: string[]
}

export interface HelperInfo { helperVersion: string; rulepack: string; elevated: boolean; demo: boolean }

export type UpdateStatus =
  | { kind: 'unknown'; reason: string }
  | { kind: 'up_to_date'; current: string }
  | { kind: 'optional'; current: string; latest: string; notes: string; /** 只能去下载页手动更新 */ manual?: boolean }
  | { kind: 'required'; current: string; latest: string; minimum: string; notes: string }

/** 执行过程中的广播，主窗口与悬浮窗都会收到。 */
export interface RunState {
  phase: 'idle' | 'boost' | 'scan' | 'fix' | 'done' | 'alert'
  title: string
  detail: string
  percent: number
}

/** 系统负载快照，用于提速前后对比。 */
export interface SysStats { cpu: number; mem: number; memUsedGb: number; procs: number }
