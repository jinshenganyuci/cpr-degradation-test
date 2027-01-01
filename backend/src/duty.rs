//! 只读 CPR 账号列表的实时排班结论。宿主负责个人/组并集、时区、跨夜和提前下班。
use crate::admin;
use gateway_plugin_sdk::{
    call::middleware::http::Version,
    client::{HostClient, HttpBody, HttpRequest},
};
use serde::Serialize;
use serde_json::Value;
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::{sync::Mutex, time::Instant};

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Shift {
    Unscheduled,
    OnDuty,
    OffDuty,
    QuotaReached,
    Unknown,
}

impl Shift {
    pub fn allowed(self) -> bool {
        matches!(self, Self::Unscheduled | Self::OnDuty)
    }

    pub fn resting(self) -> bool {
        matches!(self, Self::OffDuty | Self::QuotaReached)
    }
}

#[derive(Default)]
pub struct Snapshot(HashMap<String, Shift>);

impl Snapshot {
    pub fn duty(&self, id: &str) -> Shift {
        self.0.get(id).copied().unwrap_or(Shift::Unknown)
    }

    // 勿用上游 accountId 或邮箱匹配。无排班/关闭总开关/旧版会省略 scheduleDuty，
    // 与遗漏整个账号、响应异常不同。后两种情况等下一次扫描，不冒险发请求。
    fn append(&mut self, data: Value, page: u64) -> Option<u64> {
        if data["page"]["page"].as_u64()? != page {
            return None;
        }
        let pages = data["page"]["totalPages"].as_u64()?;
        let rows = data["items"].as_array()?;
        if (rows.is_empty() && page < pages) || (pages < page && !rows.is_empty()) {
            return None;
        }
        for row in rows {
            let id = row["id"].as_str().filter(|s| !s.is_empty())?;
            let duty = match &row["scheduleDuty"] {
                Value::Null => Shift::Unscheduled,
                v if v == "onDuty" => Shift::OnDuty,
                v if v == "offDuty" => Shift::OffDuty,
                v if v == "quotaReached" => Shift::QuotaReached,
                _ => Shift::Unknown,
            };
            // 翻页期间列表变化时，有歧义的账号等待下轮。
            self.0
                .entry(id.to_owned())
                .and_modify(|v| *v = Shift::Unknown)
                .or_insert(duty);
        }
        Some(pages)
    }

    async fn fetch(host: &HostClient) -> Option<Self> {
        let mut result = Self::default();
        let mut page = 1;
        loop {
            let response = host.dispatch_http(request(page)).await.ok()?;
            let data = admin::data(response, 8 * 1024 * 1024).await.ok()?;
            let pages = result.append(data, page)?;
            if page >= pages {
                return Some(result);
            }
            page += 1;
        }
    }
}

fn request(page: u64) -> HttpRequest {
    HttpRequest {
        settings: Value::Null,
        method: "GET".into(),
        uri: format!("/api/admin/accounts?provider=openai&page={page}&pageSize=200"),
        version: Version::Http11,
        headers: vec![],
        timeout_ms: Some(4_000),
        body: HttpBody::empty(),
    }
}

// 同批并发首检共享在途查询；不按时间缓存，下一次独立检查重新读取。
// 只存账号 ID 和状态，不保留管理接口响应，也不写入插件状态。
#[derive(Default)]
pub struct Reader(Mutex<Option<(Instant, Arc<Snapshot>)>>);

impl Reader {
    pub async fn read(&self, host: &HostClient) -> Arc<Snapshot> {
        let since = Instant::now();
        let mut slot = self.0.lock().await;
        if let Some((finished, result)) = slot.as_ref()
            && *finished > since
        {
            return result.clone();
        }
        let snapshot = tokio::time::timeout(Duration::from_secs(12), Snapshot::fetch(host))
            .await
            .ok()
            .flatten()
            .unwrap_or_default();
        let result = Arc::new(snapshot);
        *slot = Some((Instant::now(), result.clone()));
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_current_native_account_status_across_pages() {
        let request = request(2);
        assert_eq!(request.method, "GET");
        assert_eq!(
            request.uri,
            "/api/admin/accounts?provider=openai&page=2&pageSize=200"
        );
        assert!(request.headers.is_empty());
        let mut s = Snapshot::default();
        let page = |i, items| json!({"page":{"page":i,"totalPages":2},"items":items});
        assert_eq!(
            s.append(
                page(
                    1,
                    json!([
                        {"id":"free"},{"id":"on","scheduleDuty":"onDuty"},
                        {"id":"off","accountId":"on","scheduleDuty":"offDuty"}
                    ])
                ),
                1
            ),
            Some(2)
        );
        assert_eq!(s.append(page(2,json!([
            {"id":"quota","scheduleDuty":"quotaReached"},{"id":"future","scheduleDuty":"other"}
        ])),2),Some(2));
        for id in ["free", "on"] {
            assert!(s.duty(id).allowed());
            assert!(!s.duty(id).resting());
        }
        for id in ["off", "quota"] {
            assert!(s.duty(id).resting());
            assert!(!s.duty(id).allowed());
        }
        for id in ["missing", "future"] {
            assert!(!s.duty(id).allowed());
            assert!(!s.duty(id).resting());
        }
        assert_eq!(
            serde_json::to_value(s.duty("quota")).unwrap(),
            "quotaReached"
        );
        assert_eq!(s.append(page(2, json!([{"id":"on"}])), 2), Some(2));
        assert_eq!(s.duty("on"), Shift::Unknown);
        assert!(s.append(page(1, json!([])), 1).is_none());
        assert!(s.append(page(2, json!([])), 1).is_none());
        assert!(s.append(json!({}), 1).is_none());
    }
}
