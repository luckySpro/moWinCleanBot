//! [`Cloud`] 的 HTTP 实现（`http` 特性）：与 `mowin-server` 通信。
//!
//! 同步阻塞调用，界面层在后台线程里使用。

use crate::api::*;
use crate::*;
use mowin_core::rulepack::SignedRulePack;
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum HttpError {
    #[error("网络错误：{0}")]
    Transport(String),
    #[error("服务端返回 {status}：{code} {message}")]
    Api {
        status: u16,
        code: String,
        message: String,
    },
    #[error("响应格式错误：{0}")]
    Decode(String),
}

impl HttpError {
    /// 额度不足（402）。
    pub fn is_quota_exhausted(&self) -> bool {
        matches!(self, HttpError::Api { code, .. } if code == "quota_exhausted")
    }
}

pub struct HttpCloud {
    base: String,
    token: Option<String>,
    agent: ureq::Agent,
}

impl HttpCloud {
    /// `base` 形如 `https://api.example.com`（不含 `/v1`）。
    pub fn new(base: impl Into<String>, token: Option<String>) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(60))
            .build();
        HttpCloud {
            base: base.into().trim_end_matches('/').to_string(),
            token,
            agent,
        }
    }

    pub fn set_token(&mut self, token: String) {
        self.token = Some(token);
    }

    fn url(&self, path: &str) -> String {
        format!("{}/v1{}", self.base, path)
    }

    fn req(&self, method: &str, path: &str) -> ureq::Request {
        let r = self.agent.request(method, &self.url(path));
        match &self.token {
            Some(t) => r.set("Authorization", &format!("Bearer {t}")),
            None => r,
        }
    }

    fn handle(res: Result<ureq::Response, ureq::Error>) -> Result<ureq::Response, HttpError> {
        match res {
            Ok(r) => Ok(r),
            Err(ureq::Error::Status(status, r)) => {
                let e: ApiError = r.into_json().unwrap_or(ApiError {
                    code: "internal".into(),
                    message: String::new(),
                });
                Err(HttpError::Api {
                    status,
                    code: e.code,
                    message: e.message,
                })
            }
            Err(e) => Err(HttpError::Transport(e.to_string())),
        }
    }

    fn get<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T, HttpError> {
        Self::handle(self.req("GET", path).call())?
            .into_json()
            .map_err(|e| HttpError::Decode(e.to_string()))
    }

    fn post<B: Serialize, T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, HttpError> {
        Self::handle(self.req("POST", path).send_json(body))?
            .into_json()
            .map_err(|e| HttpError::Decode(e.to_string()))
    }

    fn post_empty<B: Serialize>(&self, path: &str, body: &B) -> Result<(), HttpError> {
        Self::handle(self.req("POST", path).send_json(body)).map(|_| ())
    }

    /// 注册设备并保存令牌。
    pub fn register(&mut self, req: &RegisterRequest) -> Result<RegisterResponse, HttpError> {
        let r: RegisterResponse = self.post("/devices", req)?;
        self.token = Some(r.token.clone());
        Ok(r)
    }

    /// 拉取比 `current` 更新的规则包；已是最新返回 `None`。返回的包仍需客户端验签。
    pub fn rulepack(&self, current: &str) -> Result<Option<SignedRulePack>, HttpError> {
        let r = Self::handle(
            self.req("GET", "/rulepack")
                .query("current", current)
                .call(),
        )?;
        if r.status() == 204 {
            return Ok(None);
        }
        r.into_json()
            .map(Some)
            .map_err(|e| HttpError::Decode(e.to_string()))
    }

    pub fn quota(&self) -> Result<QuotaStatus, HttpError> {
        self.get("/quota")
    }

    pub fn advice(&self) -> Result<SignedAdvice, HttpError> {
        self.get("/advice")
    }

    pub fn notices(&self) -> Result<Notices, HttpError> {
        self.get("/notices")
    }

    pub fn plans(&self) -> Result<Vec<PricePlan>, HttpError> {
        self.get("/plans")
    }

    pub fn create_order(&self, o: &CreateOrder) -> Result<OrderCreated, HttpError> {
        self.post("/orders", o)
    }

    pub fn order(&self, id: &str) -> Result<OrderStatus, HttpError> {
        self.get(&format!("/orders/{id}"))
    }

    pub fn bind_account(&self, b: &AccountBind) -> Result<QuotaStatus, HttpError> {
        self.post("/account/bind", b)
    }

    pub fn redeem(&self, code: &str) -> Result<QuotaStatus, HttpError> {
        self.post("/redeem", &Redeem { code: code.into() })
    }
}

impl Cloud for HttpCloud {
    type Error = HttpError;

    fn lookup(&mut self, req: &ItemsRequest) -> Result<LookupResponse, HttpError> {
        self.post("/lookup", req)
    }

    fn analyze(&mut self, req: &ItemsRequest) -> Result<AnalyzeAccepted, HttpError> {
        self.post("/analyze", req)
    }

    fn job(&mut self, job_id: &str) -> Result<JobStatus, HttpError> {
        self.get(&format!("/jobs/{job_id}"))
    }

    fn submit_evidence(&mut self, ev: &EvidenceSubmission) -> Result<(), HttpError> {
        self.post_empty(&format!("/jobs/{}/evidence", ev.job_id), ev)
    }

    fn feedback(&mut self, fb: &Feedback) -> Result<(), HttpError> {
        self.post_empty("/feedback", fb)
    }
}
