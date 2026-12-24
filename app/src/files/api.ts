// 文件整理的后端接口。类型与 crates/mowin-files 一致。
import { hasTauri } from '../api'
import { demoFiles } from './demo'

export type Kind = 'same' | 'version' | 'name'
export type Hint = 'series' | 'order_mismatch' | 'low_similarity' | 'name_only'
export interface FileItem {
  path: string; name: string; dir: string; size: number; modified: number
  origin: 'folder' | 'desktop' | 'download' | 'chat'
  copy: boolean; marks: string[]; similarity: number | null; suggested: boolean
}
export interface Group { id: string; kind: Kind; title: string; files: FileItem[]; hints: Hint[] }
export interface Report { groups: Group[]; files: number; cloudOnly: number; unreadable: number; cancelled: boolean; ms: number }
export interface Progress { stage: 'walk' | 'hash' | 'compare'; files: number; percent: number }
export interface Root { path: string; kind: 'desktop' | 'downloads' | 'documents' | 'pictures' | 'videos' | 'music' | 'drive' | 'custom' }
export type Mode = 'hold' | 'archive'
export interface Pick { group: string; keep: string; remove: string[] }
export type Reason = 'changed' | 'keep_missing' | 'not_identical' | 'missing' | 'in_use' | 'io'
export interface Moved { original: string; stored: string; size: number; status: 'pending' | 'done' | 'failed' | 'undone' | 'purged'; reason: Reason | null }
export interface FileSession { id: string; createdAt: string; mode: Mode; entries: Moved[] }

export interface FilesApi {
  roots(): Promise<Root[]>
  pick(): Promise<string | null>
  scan(roots: string[], onProgress: (p: Progress) => void): Promise<Report>
  cancel(): Promise<void>
  apply(mode: Mode, picks: Pick[]): Promise<FileSession>
  sessions(): Promise<FileSession[]>
  undo(id: string, index?: number): Promise<FileSession>
  purge(id: string): Promise<FileSession>
  reveal(path: string): Promise<void>
}

async function tauriFiles(): Promise<FilesApi> {
  const { invoke, Channel } = await import('@tauri-apps/api/core')
  let token = 0
  return {
    roots: () => invoke('files_roots'),
    pick: () => invoke('files_pick'),
    async scan(roots, cb) {
      token = Date.now()
      const ch = new Channel<Progress>()
      ch.onmessage = cb
      return invoke('files_scan', { roots, token, onProgress: ch })
    },
    cancel: () => invoke('files_cancel', { token }),
    apply: (mode, picks) => invoke('files_apply', { mode, picks }),
    sessions: () => invoke('files_sessions'),
    undo: (id, index) => invoke('files_undo', { id, index: index ?? null }),
    purge: (id) => invoke('files_purge', { id }),
    reveal: (path) => invoke('files_reveal', { path }),
  }
}

let cached: Promise<FilesApi> | null = null
export function filesApi(): Promise<FilesApi> {
  return (cached ??= hasTauri() ? tauriFiles() : Promise.resolve(demoFiles()))
}
