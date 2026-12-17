// 管理接口：Cookie 会话 + 自定义请求头（服务端据此拒绝跨站请求）
export class ApiError extends Error {
  constructor(public status: number, public code: string, message: string) { super(message) }
}

async function req<T = any>(method: string, path: string, body?: unknown): Promise<T> {
  const res = await fetch(`/admin/api${path}`, {
    method,
    credentials: 'same-origin',
    headers: { 'x-mowin-admin': '1', ...(body !== undefined ? { 'content-type': 'application/json' } : {}) },
    body: body !== undefined ? JSON.stringify(body) : undefined,
  })
  if (!res.ok) {
    let e: any = {}
    try { e = await res.json() } catch { /* 非 JSON */ }
    if (res.status === 401) window.dispatchEvent(new Event('mowin-logout'))
    throw new ApiError(res.status, e.code ?? 'error', e.message ?? `请求失败（${res.status}）`)
  }
  const t = res.headers.get('content-type') ?? ''
  return (t.includes('json') ? res.json() : res.text()) as Promise<T>
}

export const api = {
  get: <T = any>(p: string) => req<T>('GET', p),
  post: <T = any>(p: string, b: unknown = {}) => req<T>('POST', p, b),
  put: <T = any>(p: string, b: unknown) => req<T>('PUT', p, b),
  del: <T = any>(p: string) => req<T>('DELETE', p),
}

export function qs(o: Record<string, unknown>): string {
  const p = new URLSearchParams()
  for (const [k, v] of Object.entries(o)) if (v !== '' && v !== undefined && v !== null) p.set(k, String(v))
  const s = p.toString()
  return s ? `?${s}` : ''
}
