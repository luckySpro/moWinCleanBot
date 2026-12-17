# 墨小净 · moCleanBot

Windows 桌面 AI 清理机器人：一键急救提速，查清并修复浏览器劫持、垃圾启动项、计划任务和服务，修复前自动备份、可一键撤销。各客户端的发现每天汇总到服务端，所有用户共享处理经验。

- 方案：[docs/v1/PLAN.md](docs/v1/PLAN.md)
- 决策：[docs/v1/DECISIONS.md](docs/v1/DECISIONS.md)
- 进度：[docs/v1/PROGRESS.md](docs/v1/PROGRESS.md)
- 形象、悬浮窗与主界面效果图：[docs/mascot/mascot.html](docs/mascot/mascot.html)（浏览器直接打开）

## 截图（真实界面 · 演示数据 · 默认深色）

| 急救提速：只挂起后台流氓进程 | 修复方案：只默认勾选确认恶意的项 |
| --- | --- |
| ![急救](docs/screenshots/app-boost-dark.png) | ![方案](docs/screenshots/app-plan-dark.png) |

| 完成，可一键撤销 | 执行时悬浮窗（胶囊 / 球） |
| --- | --- |
| ![完成](docs/screenshots/app-done-dark.png) | ![胶囊](docs/screenshots/app-float-capsule-dark.png) ![球](docs/screenshots/app-float-orb-dark.png) |

| 设置（信任列表在界面里管理） | 强制升级（不可关闭） |
| --- | --- |
| ![设置](docs/screenshots/app-settings-dark.png) | ![强制升级](docs/screenshots/app-update-required-dark.png) |

更多：[浅色方案](docs/screenshots/app-plan-light.png) · [浅色急救](docs/screenshots/app-boost-light.png) · [历史](docs/screenshots/app-history-dark.png) · [窄屏](docs/screenshots/app-narrow-dark.png) · [欢迎页](docs/screenshots/app-welcome-dark.png) · [形象五种状态](docs/screenshots/mascot-dark.png) · [效果图](docs/screenshots/main-dark.png)

## 结构

| 目录 | 作用 |
| --- | --- |
| `crates/mowin-core` | 领域模型、规则 DSL、安全策略、签名规则包、判定引擎、急救选择 |
| `crates/mowin-proto` | 云端求助协议、助手管道协议、界面 DTO、强制升级策略验签 |
| `crates/mowin-win` | Windows 扫描与系统操作（进程挂起、注册表、服务、计划任务、浏览器、签名） |
| `crates/mowin-remedy` | 修复执行器：备份、隔离区、撤销日志、还原点 |
| `crates/mowin-helper` | 提权助手（管理员），只经命名管道接受类型化请求 |
| `crates/mowin-rulepack` | 规则包签名工具 |
| `app/` | Tauri 2 + Vue 3 界面（普通权限），主窗口 + 悬浮窗 |
| `server/` | 服务端单文件（Axum + SQLite）：云端判定、规则与特征管理、用户/设备/额度、支付，内嵌 Vue 管理后台，见 [server/README.md](server/README.md) |

## 开发

```sh
cargo test                       # 核心 crate（任意平台）
cd app && npm ci && npm run dev  # 浏览器里看演示数据界面
npm run build && npm run screenshots   # 重新生成 docs/screenshots
# Windows：
cargo build --release -p mowin-helper
cd app && npx tauri build --config src-tauri/tauri.bundle.conf.json
```

强制升级：发行时需要用 `npx tauri signer generate` 生成升级签名密钥，公钥填进 `app/src-tauri/tauri.conf.json` 的 `plugins.updater.pubkey`，私钥放 CI secret `TAURI_SIGNING_PRIVATE_KEY`。未配置时安装包照常生成，但不带升级能力。

© M&J Group · 473276@qq.com
