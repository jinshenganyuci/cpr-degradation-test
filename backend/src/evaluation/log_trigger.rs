//! CPR 运维日志只提供巡检线索。只保留短期去重 ID、时间与配置里的规则下标，
//! 不读取请求详情、不保存响应正文，也不根据日志直接判断降级。
use crate::{admin, state::fault, window::InspectionWindow};
use chrono::{DateTime, SecondsFormat, Utc};
use gateway_plugin_sdk::{
    PluginFault,
    call::middleware::http::Version,
    client::{HostClient, HttpBody, HttpRequest},
};
use serde_json::Value;
use std::{collections::HashMap, sync::Mutex, time::Duration};

pub(super) const POLL: Duration = Duration::from_secs(3);
const OVERLAP_MS: i64 = 15_000;
const PAGE_SIZE: u64 = 100;
const MAX_PAGES: u64 = 20;

pub(super) fn rules(config: &Value) -> Result<Vec<String>, PluginFault> {
    if !config["log_trigger_enabled"].is_boolean()
        || !matches!(
            config["log_trigger_cooldown_minutes"].as_u64(),
            Some(1..=1440)
        )
    {
        return Err(fault(
            "日志触发开关或冷却时间无效，冷却时间应为 1～1440 分钟",
        ));
    }
    let invalid = || fault("请设置 1～32 个有效错误码或 HTTP 状态码（100～599）");
    let mut out = Vec::new();
    for item in config["log_trigger_codes"].as_array().ok_or_else(invalid)? {
        let code = item
            .as_str()
            .ok_or_else(invalid)?
            .trim()
            .to_ascii_lowercase();
        if !(1..=64).contains(&code.len())
            || !code
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
            || (code.bytes().all(|b| b.is_ascii_digit())
                && (code.len() != 3 || !matches!(code.as_bytes()[0], b'1'..=b'5')))
        {
            return Err(invalid());
        }
        if !out.contains(&code) {
            out.push(code);
        }
    }
    if !(1..=32).contains(&out.len()) {
        return Err(invalid());
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Hit {
    pub rule: usize,
    at: i64,
    epoch: u64,
}

impl Hit {
    pub fn ready(self, saved: &Value, config: &Value) -> bool {
        // 异步入库的旧失败不能在冷却结束后补触发，其他巡检已覆盖的请求也不再插队。
        let cooldown = config["log_trigger_cooldown_minutes"]
            .as_i64()
            .unwrap_or(15)
            * 60_000;
        saved["last_log_trigger_at_ms"]
            .as_i64()
            .is_none_or(|at| self.at >= at.saturating_add(cooldown))
            && saved["last_inspection_at_ms"]
                .as_i64()
                .is_none_or(|at| self.at > at)
    }
}

type Hits = HashMap<String, Hit>;

#[derive(Default)]
struct Cursor {
    epoch: u64,
    since: Option<i64>,
    through: i64,
    unavailable: bool,
    seen: HashMap<(String, String), i64>,
    pending: Hits,
}

fn matched_rule(row: &Value, rules: &[String]) -> Option<usize> {
    // 路由失败继承原请求的入口信息，不能只排除最终错误或按 requestId 合并。
    let source = row["metadata"]["source"].as_str()?;
    if !matches!(
        (source, row["kind"].as_str()?),
        ("model_request", "model_request") | ("ops_event", "routing")
    ) || row["provider"] != "openai"
        || row["requestId"].as_str()?.trim().is_empty()
        || !matches!(
            row["clientTransport"].as_str()?,
            "http_json" | "http_sse" | "websocket"
        )
        || row["requestKind"]
            .as_str()
            .is_some_and(|k| k.starts_with("plugin_"))
        || row["route"] == "host.model"
    {
        return None;
    }
    for field in [
        "providerErrorCode",
        "upstreamStatusCode",
        "clientStatusCode",
        "failureClass",
    ] {
        let code = &row[field];
        if let Some(index) = rules.iter().position(|r| match code {
            Value::String(s) => r.eq_ignore_ascii_case(s.trim()),
            Value::Number(n) => n.as_u64().is_some_and(|v| r.parse::<u64>() == Ok(v)),
            _ => false,
        }) {
            return Some(index);
        }
    }
    None
}

struct Event {
    key: (String, String),
    account: String,
    at: i64,
    rule: usize,
}

impl Event {
    fn parse(row: &Value, rules: &[String], from: i64, to: i64) -> Option<Self> {
        let rule = matched_rule(row, rules)?;
        let at = DateTime::parse_from_rfc3339(row["createdAt"].as_str()?)
            .ok()?
            .timestamp_millis();
        let id = row["id"].as_str()?.trim();
        let account = row["accountId"].as_str()?.trim();
        if !(from..to).contains(&at) || id.is_empty() || account.is_empty() {
            return None;
        }
        Some(Self {
            key: (row["metadata"]["source"].as_str()?.into(), id.into()),
            account: account.into(),
            at,
            rule,
        })
    }
}

fn timestamp(ms: i64) -> String {
    DateTime::<Utc>::from_timestamp_millis(ms)
        .unwrap()
        .to_rfc3339_opts(SecondsFormat::Millis, true)
}

async fn fetch(host: &HostClient, from: i64, to: i64, rules: &[String]) -> Option<Vec<Event>> {
    let start = timestamp(from);
    let end = timestamp(to);
    let mut events = vec![];
    for page in 1..=MAX_PAGES {
        let req = HttpRequest {
            settings: Value::Null,
            method: "GET".into(),
            uri: format!(
                "/api/admin/operations/errors?provider=openai&currentPage={page}&pageSize={PAGE_SIZE}&startTime={start}&endTime={end}"
            ),
            version: Version::Http11,
            headers: vec![],
            timeout_ms: Some(2_000),
            body: HttpBody::empty(),
        };
        let data = admin::data(host.dispatch_http(req).await.ok()?, 8 * 1024 * 1024)
            .await
            .ok()?;
        let rows = data["items"].as_array()?;
        if data["currentPage"].as_u64()? != page || data["pageSize"].as_u64()? != PAGE_SIZE {
            return None;
        }
        events.extend(
            rows.iter()
                .filter_map(|row| Event::parse(row, rules, from, to)),
        );
        if page * PAGE_SIZE >= data["total"].as_u64()? || rows.is_empty() {
            break;
        }
    }
    Some(events)
}

// 生命周期跟随插件进程，跨维护回调保留。重启不恢复游标，冷却则随账号持久化。
#[derive(Default)]
pub(super) struct Listener(Mutex<Cursor>);

impl Listener {
    pub fn reset(&self) {
        let mut cursor = self.0.lock().unwrap();
        *cursor = Cursor {
            epoch: cursor.epoch.wrapping_add(1),
            ..Cursor::default()
        };
    }

    pub fn status(&self) -> &'static str {
        let cursor = self.0.lock().unwrap();
        if cursor.since.is_none() {
            "paused"
        } else if cursor.unavailable {
            "unavailable"
        } else {
            "watching"
        }
    }

    pub fn defer(&self, id: String, hit: Hit) {
        let mut cursor = self.0.lock().unwrap();
        if hit.epoch == cursor.epoch {
            cursor.pending.insert(id, hit);
        }
    }

    pub async fn poll(
        &self,
        host: &HostClient,
        config: &Value,
        window: &InspectionWindow,
        now: i64,
    ) -> Hits {
        let (epoch, from) = {
            let mut cursor = self.0.lock().unwrap();
            let Some(since) = cursor.since else {
                cursor.since = Some(now + 1);
                cursor.through = now;
                return Hits::new();
            };
            // 短暂重叠以接住异步入库，故障恢复只看近期，绝不跨过本次开启的边界。
            let from = since.max(cursor.through - OVERLAP_MS).max(now - 120_000);
            if from >= now {
                return Hits::new();
            }
            (cursor.epoch, from)
        };
        let Ok(codes) = rules(config) else {
            return Hits::new();
        };
        let events = tokio::time::timeout(Duration::from_secs(2), fetch(host, from, now, &codes))
            .await
            .ok()
            .flatten();
        self.consume(epoch, from, now, events, window)
    }

    fn consume(
        &self,
        epoch: u64,
        from: i64,
        now: i64,
        events: Option<Vec<Event>>,
        window: &InspectionWindow,
    ) -> Hits {
        let mut cursor = self.0.lock().unwrap();
        if cursor.epoch != epoch {
            return Hits::new();
        }
        cursor.unavailable = events.is_none();
        if let Some(events) = events {
            cursor.through = now;
            cursor.seen.retain(|_, at| *at >= from);
            for event in events {
                if cursor.seen.insert(event.key, event.at).is_some() || !window.is_open(event.at) {
                    continue;
                }
                // 每次扫描每个账号只产生一个候选，忙碌、休班和不在范围的命中也消费掉。
                let hit = Hit {
                    rule: event.rule,
                    at: event.at,
                    epoch,
                };
                cursor
                    .pending
                    .entry(event.account)
                    .and_modify(|prev| {
                        if prev.at < hit.at {
                            *prev = hit;
                        }
                    })
                    .or_insert(hit);
            }
        }
        std::mem::take(&mut cursor.pending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{evaluation::inspection::Trigger, state::settings};
    use serde_json::json;

    fn row() -> Value {
        json!({"id":"r", "requestId":"r", "accountId":"a", "createdAt":timestamp(1200),
            "provider":"openai", "metadata":{"source":"model_request"}, "kind":"model_request",
            "clientTransport":"http_sse", "route":"/v1/responses", "requestKind":null,
            "upstreamStatusCode":503, "providerErrorCode":"SERVER_IS_OVERLOADED"})
    }

    fn event(row: &Value) -> Option<Event> {
        Event::parse(row, &rules(&settings(json!({}))).unwrap(), 1000, 1500)
    }

    #[test]
    fn upgrades_and_rule_validation() {
        let mut cfg = settings(json!({}));
        assert_eq!(cfg["log_trigger_enabled"], true);
        assert_eq!(cfg["log_trigger_cooldown_minutes"], 15);
        assert_eq!(rules(&cfg).unwrap(), ["server_is_overloaded", "503"]);
        cfg["log_trigger_codes"] = json!([" Foo_1 ", "foo_1", "429", "e.2-x:y"]);
        assert_eq!(rules(&cfg).unwrap(), ["foo_1", "429", "e.2-x:y"]);
        for invalid in [json!(0), json!(1441), json!(1.1), json!("15"), Value::Null] {
            cfg["log_trigger_cooldown_minutes"] = invalid;
            assert!(rules(&cfg).is_err());
        }
        cfg["log_trigger_cooldown_minutes"] = json!(1440);
        assert!(rules(&cfg).is_ok());
        for invalid in [
            json!([]),
            json!([""]),
            json!(["01"]),
            json!(["099"]),
            json!(["600"]),
            json!(["0503"]),
            json!(["*"]),
            json!([503]),
            json!(["x".repeat(65)]),
            json!((100..133).map(|v| v.to_string()).collect::<Vec<_>>()),
        ] {
            cfg["log_trigger_codes"] = invalid;
            assert!(rules(&cfg).is_err());
        }
    }

    #[test]
    fn only_exact_structured_codes_on_external_model_traffic() {
        let mut r = row();
        assert_eq!(event(&r).unwrap().rule, 0);
        r["providerErrorCode"] = json!("not_server_is_overloaded");
        assert_eq!(event(&r).unwrap().rule, 1);
        r["upstreamStatusCode"] = json!(502);
        r["message"] = json!("server_is_overloaded 503");
        assert!(event(&r).is_none());
        r["clientStatusCode"] = json!(503);
        assert_eq!(event(&r).unwrap().rule, 1);
        for (key, bad) in [
            ("clientTransport", "internal_plugin"),
            ("clientTransport", "internal"),
            ("clientTransport", ""),
            ("route", "host.model"),
            ("requestKind", "plugin_child_model"),
            ("requestKind", "plugin_bound_model"),
            ("kind", "probe"),
            ("provider", "other"),
            ("requestId", ""),
            ("accountId", " "),
            ("id", ""),
            ("createdAt", "invalid"),
        ] {
            let mut copy = r.clone();
            copy[key] = json!(bad);
            assert!(event(&copy).is_none(), "{key}={bad}");
        }
        r["clientTransport"] = Value::Null;
        assert!(event(&r).is_none());
    }

    #[test]
    fn same_request_different_accounts_overlap_and_epoch() {
        let logs = Listener::default();
        let window = InspectionWindow::always_open();
        let mut retry = row();
        retry["kind"] = json!("routing");
        retry["metadata"]["source"] = json!("ops_event");
        retry["accountId"] = json!("b");
        retry["providerErrorCode"] = Value::Null;
        retry["attemptIndex"] = json!(1);
        retry["clientTransport"] = json!("websocket");
        let batch = || Some(vec![event(&row()).unwrap(), event(&retry).unwrap()]);
        let hits = logs.consume(0, 1000, 1500, batch(), &window);
        assert_eq!(hits["a"].rule, 0);
        assert_eq!(hits["b"].rule, 1);
        assert!(logs.consume(0, 1000, 1600, batch(), &window).is_empty());
        logs.defer("b".into(), hits["b"]);
        assert_eq!(logs.consume(0, 1000, 1700, batch(), &window).len(), 1);
        logs.reset();
        logs.defer("b".into(), hits["b"]);
        assert!(logs.consume(0, 1000, 1800, batch(), &window).is_empty());
        assert_eq!(logs.status(), "paused");
        retry["clientTransport"] = json!("internal_plugin");
        assert!(event(&retry).is_none());
    }

    #[test]
    fn half_open_boundaries_and_delayed_failures_obey_persisted_cooldown() {
        let mut r = row();
        r["createdAt"] = json!(timestamp(1500));
        assert!(event(&r).is_none());
        r["createdAt"] = json!("1970-01-01T00:00:00.999999Z");
        assert!(event(&r).is_none());
        r["createdAt"] = json!("1970-01-01T00:00:01.000001Z");
        let mut hit = Hit {
            rule: event(&r).unwrap().rule,
            at: 901_000,
            epoch: 0,
        };
        let cfg = settings(json!({}));
        assert!(hit.ready(&json!({"last_log_trigger_at_ms":1000}), &cfg));
        hit.at -= 1;
        assert!(!hit.ready(&json!({"last_log_trigger_at_ms":1000}), &cfg));
        assert!(!hit.ready(&json!({"last_inspection_at_ms":901000}), &cfg));
        assert!(hit.ready(&json!({}), &cfg));
        let mut record = json!({"inspection_stage":"candy_review"});
        Trigger::Log(hit).mark(&mut record, &cfg);
        assert_eq!(
            record,
            json!({"inspection_stage":"candy_review","inspection":true,
          "manual_inspection":false,"inspection_trigger":"log","log_trigger_code":"server_is_overloaded"})
        );
    }
}
