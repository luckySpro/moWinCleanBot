-- 墨小净服务端初始表结构。时间一律为 Unix 秒。

CREATE TABLE settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

-- 管理员
CREATE TABLE admins (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    username TEXT NOT NULL UNIQUE,
    password_hash TEXT NOT NULL,
    role TEXT NOT NULL DEFAULT 'admin',      -- admin | reviewer
    disabled INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);

CREATE TABLE admin_sessions (
    token_hash TEXT PRIMARY KEY,
    admin_id INTEGER NOT NULL REFERENCES admins(id),
    expires_at INTEGER NOT NULL
);

CREATE TABLE audit_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    admin TEXT NOT NULL,
    action TEXT NOT NULL,
    target TEXT NOT NULL,
    detail TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL
);

-- 用户账号（可选，绑定后额度归账号）
CREATE TABLE users (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    email TEXT NOT NULL UNIQUE,
    password_hash TEXT NOT NULL,
    note TEXT NOT NULL DEFAULT '',
    credits INTEGER NOT NULL DEFAULT 0,
    sub_until INTEGER,
    disabled INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);

CREATE TABLE user_sessions (
    token_hash TEXT PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users(id),
    expires_at INTEGER NOT NULL
);

-- 设备
CREATE TABLE devices (
    id TEXT PRIMARY KEY,                     -- 随机 UUID
    token_hash TEXT NOT NULL UNIQUE,
    user_id INTEGER REFERENCES users(id),
    version TEXT NOT NULL,
    os TEXT NOT NULL,
    rulepack TEXT NOT NULL DEFAULT '',
    bucket INTEGER NOT NULL,                 -- 0..99，灰度分桶
    trial_left INTEGER NOT NULL,
    credits INTEGER NOT NULL DEFAULT 0,
    sub_until INTEGER,
    banned INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    last_seen INTEGER NOT NULL
);
CREATE INDEX devices_user ON devices(user_id);

-- 额度流水
CREATE TABLE ledger (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    device_id TEXT,
    user_id INTEGER,
    kind TEXT NOT NULL,                      -- trial | credits | subscription
    delta INTEGER NOT NULL,                  -- 点数或订阅天数
    reason TEXT NOT NULL,                    -- analyze | redeem | order | admin | bind
    ref TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL
);

-- 指纹计费记录：同一计费主体 30 天内复查免费
CREATE TABLE charges (
    owner TEXT NOT NULL,                     -- u:<id> 或 d:<id>
    fingerprint TEXT NOT NULL,
    charged_at INTEGER NOT NULL,
    job TEXT NOT NULL DEFAULT '',            -- 扣这次费的任务，退费只退本任务的
    PRIMARY KEY (owner, fingerprint)
);

CREATE TABLE fair_use (
    owner TEXT NOT NULL,
    day INTEGER NOT NULL,
    used INTEGER NOT NULL,
    PRIMARY KEY (owner, day)
);

-- 兑换码
CREATE TABLE redeem_codes (
    code TEXT PRIMARY KEY,
    kind TEXT NOT NULL,                      -- credits | subscription
    amount INTEGER NOT NULL,
    batch TEXT NOT NULL DEFAULT '',
    used_by TEXT,
    used_at INTEGER,
    expires_at INTEGER,
    created_at INTEGER NOT NULL
);

-- 价格方案
CREATE TABLE price_plans (
    id TEXT PRIMARY KEY,
    name_zh TEXT NOT NULL,
    kind TEXT NOT NULL,
    amount INTEGER NOT NULL,
    price_cny_fen INTEGER NOT NULL,
    price_usd_cents INTEGER NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    sort INTEGER NOT NULL DEFAULT 0
);

-- 订单
CREATE TABLE orders (
    id TEXT PRIMARY KEY,
    device_id TEXT NOT NULL,
    user_id INTEGER,
    plan_id TEXT NOT NULL,
    plan_kind TEXT NOT NULL,                 -- 下单时的方案快照：credits | subscription
    plan_qty INTEGER NOT NULL,               -- 点数或天数
    channel TEXT NOT NULL,                   -- wechat | alipay | stripe
    amount INTEGER NOT NULL,                 -- 分（人民币）或美分
    currency TEXT NOT NULL,
    status TEXT NOT NULL,                    -- pending | paid | expired | refunded
    pay_url TEXT NOT NULL DEFAULT '',
    channel_trade_no TEXT,
    created_at INTEGER NOT NULL,
    paid_at INTEGER,
    expires_at INTEGER NOT NULL
);
CREATE INDEX orders_device ON orders(device_id);

-- 应用指纹聚合（ingest）
CREATE TABLE fingerprints (
    fingerprint TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    signer TEXT,
    product TEXT,
    sha256 TEXT,
    path TEXT,
    features TEXT NOT NULL,                  -- 最近一次的脱敏特征 JSON
    device_count INTEGER NOT NULL DEFAULT 0,
    first_seen INTEGER NOT NULL,
    last_seen INTEGER NOT NULL
);
CREATE INDEX fingerprints_signer ON fingerprints(signer);

CREATE TABLE fingerprint_devices (
    fingerprint TEXT NOT NULL,
    device_id TEXT NOT NULL,
    first_seen INTEGER NOT NULL,
    PRIMARY KEY (fingerprint, device_id)
);

-- 知识库：按指纹的判定（缓存 / 临时规则 / 人工）
CREATE TABLE knowledge (
    fingerprint TEXT PRIMARY KEY,
    verdict TEXT NOT NULL,
    confidence REAL NOT NULL,
    explain_zh TEXT NOT NULL,
    plan TEXT NOT NULL,                      -- Action JSON 数组
    origin TEXT NOT NULL,                    -- ai:<job> | admin:<name> | import
    status TEXT NOT NULL,                    -- cache | provisional | review | retired
    app_id TEXT,
    note TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,             -- 判定缓存有效期；provisional / 人工为远期
    retired_reason TEXT,
    retired_at INTEGER
);

-- AI 分析任务
CREATE TABLE jobs (
    id TEXT PRIMARY KEY,
    device_id TEXT NOT NULL,
    status TEXT NOT NULL,                    -- new（扣费中）| pending | running | need_evidence | done | failed
    progress INTEGER NOT NULL DEFAULT 0,
    round INTEGER NOT NULL DEFAULT 0,
    items TEXT NOT NULL,                     -- Item JSON 数组
    evidence TEXT NOT NULL DEFAULT '{}',
    requests TEXT NOT NULL DEFAULT '[]',     -- 待补充证据
    results TEXT NOT NULL DEFAULT '[]',
    error TEXT,
    charged INTEGER NOT NULL DEFAULT 0,
    provider TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE INDEX jobs_status ON jobs(status);

-- 执行结果回流
CREATE TABLE feedback (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    device_id TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    source TEXT NOT NULL,
    outcome TEXT NOT NULL,                   -- executed | failed | undone | user_skipped
    reason TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    UNIQUE (device_id, fingerprint, source, outcome)
);
CREATE INDEX feedback_source ON feedback(source);
CREATE INDEX feedback_fp ON feedback(fingerprint);

-- 规则
CREATE TABLE rules (
    id TEXT PRIMARY KEY,                     -- R-…
    body TEXT NOT NULL,                      -- mowin_core::rules::Rule JSON
    status TEXT NOT NULL,                    -- draft | review | gray | published | retired
    app_id TEXT,
    origin TEXT NOT NULL,                    -- import | admin | pipeline
    note TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    gray_since INTEGER,
    published_at INTEGER,
    retired_at INTEGER,
    retired_reason TEXT
);

-- 白名单签名者 / 哈希，追加保护项
CREATE TABLE whitelist (
    kind TEXT NOT NULL,                      -- signer | sha256
    value TEXT NOT NULL,
    note TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    PRIMARY KEY (kind, value)
);

CREATE TABLE protected (
    kind TEXT NOT NULL,                      -- process | service | path_prefix
    value TEXT NOT NULL,
    note TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    PRIMARY KEY (kind, value)
);

-- 应用档案：每个应用的处置建议
CREATE TABLE apps (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    category TEXT NOT NULL,
    signers TEXT NOT NULL DEFAULT '[]',
    images TEXT NOT NULL DEFAULT '[]',
    services TEXT NOT NULL DEFAULT '[]',
    advice_zh TEXT NOT NULL,
    uninstall_zh TEXT NOT NULL DEFAULT '',
    recommendation TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

-- 已发布的规则包
CREATE TABLE rulepacks (
    version TEXT NOT NULL,
    channel TEXT NOT NULL,                   -- stable | gray
    signed TEXT NOT NULL,                    -- SignedRulePack JSON
    rule_count INTEGER NOT NULL,
    note TEXT NOT NULL DEFAULT '',
    created_by TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (version, channel)
);
