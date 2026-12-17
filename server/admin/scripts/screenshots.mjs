// 启动演示服务端（临时库 + 模拟 AI + 演示数据），用无头 Chromium 截管理后台真实界面到 docs/screenshots，并检查横向溢出。
// 用法：npm run build && npm run screenshots
import { spawn } from 'node:child_process'
import { createRequire } from 'node:module'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const require = createRequire(import.meta.url)
const { chromium } = require('playwright')
const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)))
const repo = path.join(root, '..', '..')
const out = path.join(repo, 'docs', 'screenshots')
const listen = '127.0.0.1:8091'
const base = `http://${listen}/admin/`

const srv = spawn('cargo', ['run', '-q', '-p', 'mowin-server', '--example', 'demo'], {
  cwd: repo, env: { ...process.env, MOWIN_DEMO_LISTEN: listen }, stdio: ['ignore', 'pipe', 'inherit'],
})
await new Promise((res, rej) => {
  srv.stdout.on('data', (d) => { if (String(d).includes('DEMO READY')) res() })
  srv.on('exit', (c) => rej(new Error(`演示服务端退出：${c}`)))
})
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

const browser = await chromium.launch()
const overflow = []
async function open(w, h, theme) {
  const ctx = await browser.newContext({ viewport: { width: w, height: h }, deviceScaleFactor: 2, reducedMotion: 'reduce' })
  await ctx.addInitScript((t) => localStorage.setItem('mowin-admin-theme', t), theme)
  const p = await ctx.newPage()
  await p.goto(base)
  await p.getByLabel('用户名').fill('demo')
  await p.getByLabel('密码').fill('demo-password')
  await p.getByRole('button', { name: '登录' }).click()
  await p.getByRole('link', { name: '概览' }).waitFor()
  return p
}
async function checkOverflow(p, name) {
  const bad = await p.evaluate(() => {
    const r = []
    if (document.documentElement.scrollWidth > document.documentElement.clientWidth) r.push('document')
    for (const el of document.querySelectorAll('body *')) {
      const cs = getComputedStyle(el)
      if (cs.overflowX === 'visible' && el.scrollWidth > el.clientWidth + 1 && el.clientWidth > 0 && !el.closest('svg, .table-wrap')) r.push(el.className || el.tagName)
    }
    return r.slice(0, 5)
  })
  if (bad.length) overflow.push(`${name}: ${bad.join(', ')}`)
}
async function shot(p, name) { await sleep(300); await checkOverflow(p, name); await p.screenshot({ path: path.join(out, `${name}.png`) }) }
async function go(p, id) { await p.evaluate((h) => { location.hash = h }, `#/${id}`); await sleep(500) }

const pages = ['dashboard', 'review', 'fingerprints', 'rules', 'apps', 'lists', 'packs', 'devices', 'users', 'billing', 'jobs', 'settings']
for (const theme of ['dark', 'light']) {
  const p = await open(1280, 800, theme)
  for (const id of theme === 'dark' ? pages : ['dashboard', 'review', 'fingerprints']) {
    await go(p, id)
    await shot(p, `admin-${id}-${theme}`)
  }
  if (theme === 'dark') {
    await go(p, 'fingerprints')
    await p.locator('tr.click').first().click()
    await sleep(600)
    await shot(p, 'admin-fingerprint-detail-dark')
  }
  await p.context().close()
}
{
  const p = await open(390, 844, 'dark')
  await go(p, 'review')
  await shot(p, 'admin-narrow-dark')
  await p.context().close()
}
await browser.close()
srv.kill()
if (overflow.length) { console.error('横向溢出：\n' + overflow.join('\n')); process.exitCode = 1 } else console.log('截图完成，无横向溢出')
