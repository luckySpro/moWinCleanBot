# 墨小净服务端（mowin-server）

一个 Linux 单文件程序：客户端云端接口 + 管理后台（内嵌 Vue 前端）+ 每日回流流水线 + 计费与支付回调。数据库默认 SQLite（WAL），不需要额外服务。

## 截图（真实界面 · 演示数据）

| 概览 | 审核队列（AI 判不了的指纹、候选规则） |
| --- | --- |
| ![概览](../docs/screenshots/admin-dashboard-dark.png) | ![审核](../docs/screenshots/admin-review-dark.png) |

| 特征库与指纹详情 | 规则（审核 → 灰度 → 全量） |
| --- | --- |
| ![指纹](../docs/screenshots/admin-fingerprint-detail-dark.png) | ![规则](../docs/screenshots/admin-rules-dark.png) |

| 应用档案（360、2345、鲁大师、可关闭的系统服务） | 设备与额度 |
| --- | --- |
| ![应用](../docs/screenshots/admin-apps-dark.png) | ![设备](../docs/screenshots/admin-devices-dark.png) |

更多：[订单与兑换码](../docs/screenshots/admin-billing-dark.png) · [账号](../docs/screenshots/admin-users-dark.png) · [规则包发布](../docs/screenshots/admin-packs-dark.png) · [白名单](../docs/screenshots/admin-lists-dark.png) · [AI 任务](../docs/screenshots/admin-jobs-dark.png) · [设置](../docs/screenshots/admin-settings-dark.png) · [浅色概览](../docs/screenshots/admin-dashboard-light.png) · [窄屏](../docs/screenshots/admin-narrow-dark.png)

## 部署

```sh
chmod +x mowin-server_0.2.0_linux-x64
./mowin-server keygen                 # 生成 MOWIN_SIGNING_KEY 和公钥（公钥用于编译客户端 MOWIN_RULEPACK_PUBKEY）
export MOWIN_SIGNING_KEY=...          # 不设置时用开发密钥，只能测试
MOWIN_ADMIN_PASSWORD='至少10位' ./mowin-server create-admin admin
./mowin-server serve                  # 默认 0.0.0.0:8080，后台 http://<host>:8080/admin/
```

前面放 Nginx/Caddy 做 HTTPS，并把 `MOWIN_PUBLIC_URL` 设为外部地址（支付回调和跳转用）。数据在 `data/mowin.db`，备份这个文件（或用 `sqlite3 .backup`）即可。

## 环境变量

| 变量 | 默认 | 说明 |
| --- | --- | --- |
| `MOWIN_LISTEN` | `0.0.0.0:8080` | 监听地址 |
| `MOWIN_DATABASE_URL` | `sqlite://data/mowin.db?mode=rwc` | 数据库 |
| `MOWIN_PUBLIC_URL` | `http://localhost:8080` | 对外地址 |
| `MOWIN_SIGNING_KEY` / `MOWIN_KEY_ID` | 开发密钥 | 规则包、云端判定、应用建议的 Ed25519 签名私钥 |
| `MOWIN_AI_PROVIDER` | 有 `ANTHROPIC_API_KEY` 时 `claude`，否则 `none` | `claude` / `openai` / `mock` / `none`（`none` 时未知项转人工审核） |
| `ANTHROPIC_API_KEY` / `ANTHROPIC_BASE_URL` / `MOWIN_AI_MODEL` | — / 官方 / `claude-opus-5-5` | Claude |
| `MOWIN_OPENAI_KEY` / `MOWIN_OPENAI_BASE` | — | OpenAI 兼容接口（国内模型等） |
| `WECHAT_MCHID` `WECHAT_APPID` `WECHAT_SERIAL_NO` `WECHAT_PRIVATE_KEY` `WECHAT_APIV3_KEY` `WECHAT_PLATFORM_PUBLIC_KEY` | — | 微信支付 Native（APIv3），全部填写才启用 |
| `ALIPAY_APP_ID` `ALIPAY_PRIVATE_KEY` `ALIPAY_PUBLIC_KEY` `ALIPAY_GATEWAY` | — | 支付宝电脑网站支付（RSA2） |
| `STRIPE_SECRET_KEY` `STRIPE_WEBHOOK_SECRET` | — | Stripe Checkout（美元） |

没填的支付渠道在客户端自动隐藏；兑换码和后台手动发放额度始终可用。阈值（试用次数、灰度比例、回流门槛、限流等）在后台「设置」里改。

支付回调地址：`/pay/notify/wechat`、`/pay/notify/alipay`、`/pay/notify/stripe`。

## 开发

```sh
cd server/admin && npm ci && npm run build      # 构建后台前端（server/admin/dist，编译时内嵌）
cargo test -p mowin-server                       # 单元 + 端到端（模拟 AI）
cargo run -p mowin-server --example demo         # 演示服务端 127.0.0.1:8090，demo / demo-password
cd server/admin && npm run dev                   # 前端热更新，/admin/api 代理到 127.0.0.1:8080
npm run screenshots                              # 重新生成 docs/screenshots/admin-*.png
```

Linux 单文件：`cargo build --release -p mowin-server --target x86_64-unknown-linux-musl`（需要 musl-tools）。

接口一览见 `crates/mowin-proto/src/api.rs` 文件头；方案与决策见 [docs/server/PLAN.md](../docs/server/PLAN.md)、[DECISIONS D11–D14](../docs/v1/DECISIONS.md)。
