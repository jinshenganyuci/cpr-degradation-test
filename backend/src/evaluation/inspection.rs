//! 发现账号与执行检测分开。某个模型长时间未返回时仍能发现新账号。
use super::{
    RunKind, Running, accounts, acquire, effective_inspection_window, in_scope,
    log_trigger::{self, Hit, Listener},
    run_inspection, validate_settings,
};
use crate::{
    cadence::Cadence,
    duty::Reader,
    state::{account_key, fault, get, legacy_probe_key, pelican_key, put, settings},
};
use chrono::Utc;
use gateway_plugin_sdk::{ErrorCode, PluginFault, call::data::AccessQuery, client::HostClient};
use serde_json::Value;
use std::{collections::HashMap, time::Duration};
use tokio::time::Instant;

// CPR 3.70 的 MAX_MODEL_STREAMS_PER_CALL。维护任务内手动鹈鹕也使用这批名额。
pub(super) const CAPACITY: usize = 16;
pub(super) const POLL: Duration = Duration::from_secs(5);
const REGULAR_LIMIT: usize = 8;

pub(super) type Timers = HashMap<String, (Cadence, i64)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Trigger {
    Log(Hit),
    First,
    Scheduled,
    Manual,
}

impl Trigger {
    pub fn manual(self) -> bool {
        self == Self::Manual
    }

    pub fn mark(self, record: &mut Value, config: &Value) {
        record["inspection"] = Value::Bool(true);
        record["manual_inspection"] = Value::Bool(self.manual());
        let origin = match self {
            Self::First => "first",
            Self::Scheduled => "scheduled",
            Self::Manual => "manual",
            Self::Log(hit) => {
                record["log_trigger_code"] = config["log_trigger_codes"][hit.rule].clone();
                "log"
            }
        };
        record["inspection_trigger"] = Value::from(origin);
    }

    pub async fn allowed_now(self, config: &Value) -> bool {
        self.manual()
            || effective_inspection_window(config)
                .await
                .is_open(Utc::now().timestamp_millis())
    }
}

pub(super) fn kind(config: &Value) -> RunKind {
    match config["inspection_mode"].as_str() {
        Some("pelican") => RunKind::Pelican,
        Some("tibo") => RunKind::Tibo,
        _ => RunKind::Candy,
    }
}

// 手动巡检只接受目标和页面读到的版本，不允许请求覆盖 Key、模型、停用或登出策略。
pub(super) async fn inspect_now(
    host: &HostClient,
    running: Running,
    body: &Value,
    roster: &Reader,
) -> Result<Value, PluginFault> {
    let id = super::text(body, "account_id")?;
    let (version, value) = get(host, "settings").await?;
    let config = settings(value);
    if version.is_none() || config["client_key_id"].as_str().is_none_or(str::is_empty) {
        return Err(fault("请先在设置中保存巡检方式和客户端 Key"));
    }
    validate_settings(&config)?;
    let _guard = acquire(running, id, kind(&config))?;
    let account = accounts(host)
        .await?
        .into_iter()
        .find(|a| a["account_id"] == id && a["provider_id"] == "openai")
        .ok_or_else(|| fault("账号不存在"))?;
    if account["enabled"] != true {
        return Err(fault("请先启用账号"));
    }
    let (revision, saved) = get(host, &account_key(id)).await?;
    if body["expected_settings_version"].as_u64() != version
        || body.get("expected_version") != Some(&serde_json::json!(revision))
        || body["expected_updated_at_ms"].as_i64() != account["updated_at_ms"].as_i64()
    {
        return Err(PluginFault::new(
            ErrorCode::Conflict,
            "账号或巡检设置已更新，请刷新后重试",
        ));
    }
    if body["confirmed"] != true {
        return Err(fault("请确认本轮巡检和降级处理方式"));
    }
    let access = access(host, &config, vec![id.to_owned()]).await?;
    if !access[0] {
        return Err(fault(
            "巡检 Key 暂时无法访问该账号，请检查 Key 的分组权限或稍后重试",
        ));
    }
    run_inspection(
        host,
        Candidate {
            account,
            revision,
            saved,
        },
        config,
        Trigger::Manual,
        roster,
    )
    .await
}

// CPR 在一次维护调用内复用同一 Key 的授权快照。权限不包含新账号时不占位、
// 不发送模型请求，等当前工作结束后交回宿主，在新调用中再取一次权限。
async fn access(
    host: &HostClient,
    config: &Value,
    ids: Vec<String>,
) -> Result<Vec<bool>, PluginFault> {
    let key = super::text(config, "client_key_id")?;
    let reply = host
        .check_access(AccessQuery {
            client_key_id: key.to_owned(),
            account_ids: ids.clone(),
            upstream_model: None,
        })
        .await?;
    if reply.client_key_id != key
        || reply.schema_version != 1
        || !reply.accounts.iter().map(|a| &a.account_id).eq(ids.iter())
    {
        return Err(fault("巡检权限响应不匹配"));
    }
    Ok(reply.accounts.into_iter().map(|a| a.allowed).collect())
}

pub(super) struct Candidate {
    pub account: Value,
    pub revision: Option<u64>,
    pub saved: Value,
}

pub(super) struct Batch {
    pub config: Value,
    pub next: Instant,
    pub timers: Timers,
    pub renew: bool,
    priority: Vec<(Hit, Candidate)>,
    first: Vec<Candidate>,
    regular: Vec<Candidate>,
}

impl Batch {
    pub fn defer_overflow(&mut self, logs: &Listener, slots: usize) {
        for (hit, job) in self.priority.drain(slots.min(self.priority.len())..) {
            logs.defer(job.account["account_id"].as_str().unwrap().to_owned(), hit);
        }
    }

    pub fn take_jobs(
        &mut self,
        available: usize,
        regular_running: usize,
    ) -> impl Iterator<Item = (Trigger, Candidate)> + '_ {
        let regular_slots = REGULAR_LIMIT.saturating_sub(regular_running);
        self.priority
            .drain(..)
            .map(|(hit, job)| (Trigger::Log(hit), job))
            .chain(self.first.drain(..).map(|job| (Trigger::First, job)))
            .chain(
                self.regular
                    .drain(..)
                    .take(regular_slots)
                    .map(|job| (Trigger::Scheduled, job)),
            )
            .take(available)
    }

    async fn admit_first(
        &mut self,
        host: &HostClient,
        pending: &mut Vec<Candidate>,
    ) -> Result<(), PluginFault> {
        if pending.is_empty() {
            return Ok(());
        }
        let ids = pending
            .iter()
            .map(|job| job.account["account_id"].as_str().unwrap().to_owned())
            .collect();
        let allowed = access(host, &self.config, ids).await?;
        for (job, permitted) in pending.drain(..).zip(allowed) {
            if permitted {
                self.first.push(job);
            } else {
                self.renew = true;
            }
        }
        Ok(())
    }

    fn defer(&mut self, at: i64, now: i64) {
        let wait = Duration::from_millis(at.saturating_sub(now).max(0) as u64);
        self.next = self.next.min(Instant::now() + wait.min(POLL));
    }
}

pub(super) async fn scan(
    host: HostClient,
    running: Running,
    timers: Timers,
    roster: std::sync::Arc<Reader>,
    logs: std::sync::Arc<Listener>,
) -> Result<Batch, PluginFault> {
    let mut result = Batch {
        config: settings(get(&host, "settings").await?.1),
        next: Instant::now() + POLL,
        timers: HashMap::new(),
        renew: false,
        priority: vec![],
        first: vec![],
        regular: vec![],
    };
    if result.config["enabled"] != true {
        logs.reset();
        return Ok(result);
    }
    validate_settings(&result.config)?;
    let window = effective_inspection_window(&result.config).await;
    let now = Utc::now().timestamp_millis();
    let open_at = window.next_allowed(now);
    if open_at > now {
        logs.reset();
        result.defer(open_at, now);
        return Ok(result);
    }

    let mut list = accounts(&host).await?;
    let mut hits = if result.config["log_trigger_enabled"] == true {
        result.next = result.next.min(Instant::now() + log_trigger::POLL);
        logs.poll(&host, &result.config, &window, now).await
    } else {
        logs.reset();
        HashMap::new()
    };
    if !hits.is_empty() {
        list.sort_by_key(|a| !hits.contains_key(a["account_id"].as_str().unwrap_or("")));
    }
    let mut pending = vec![];
    let mut urgent = vec![];
    let mut duties = None;
    for account in list {
        if !in_scope(&account, &result.config) {
            continue;
        }
        let id = account["account_id"].as_str().unwrap();
        if running.lock().unwrap().contains_key(id) {
            continue;
        }
        let cadence = Cadence::for_account(&account, &result.config);
        let now = Utc::now().timestamp_millis();
        // 只缓存未到期的时间。套餐或间隔变化、到期或重启后必须重新读取持久化状态。
        let hit = hits.remove(id);
        if hit.is_none()
            && let Some(&(plan, at)) = timers.get(id)
            && plan == cadence
            && at > now
        {
            result.timers.insert(id.to_owned(), (plan, at));
            result.defer(at, now);
            continue;
        }
        let (revision, saved) = get(&host, &account_key(id)).await?;
        if saved["inspection_enabled"] == false {
            continue;
        }
        let hit = hit.filter(|h| h.ready(&saved, &result.config));
        let due = match cadence.scheduled(&saved) {
            Some(at) => Some(at),
            None => {
                let (_, pelican) = get(&host, &pelican_key(id)).await?;
                let (_, legacy) = get(&host, &legacy_probe_key(id)).await?;
                cadence.legacy_due(id, &saved, &pelican, &legacy)
            }
        };
        if hit.is_none()
            && let Some(at) = due.filter(|at| *at > now)
        {
            result.timers.insert(id.to_owned(), (cadence, at));
            result.defer(at, now);
            continue;
        }
        // 无到期账号时无需请求管理列表。休班不占首检名额，也不把休班状态放进 timers。
        let snapshot = match &duties {
            Some(s) => s,
            None => duties.insert(roster.read(&host).await),
        };
        if !snapshot.duty(id).allowed() {
            continue;
        }
        let job = Candidate {
            account,
            revision,
            saved,
        };
        if let Some(hit) = hit {
            urgent.push((hit, job));
        } else if due.is_none() {
            pending.push(job);
            if pending.len() == CAPACITY {
                result.admit_first(&host, &mut pending).await?;
                if result.first.len() >= CAPACITY {
                    break;
                }
            }
        } else if result.regular.len() < REGULAR_LIMIT {
            result.regular.push(job);
        }
    }
    result.admit_first(&host, &mut pending).await?;
    // 先按账号合并，再批量核对巡检 Key。权限不足不产生检测记录。
    while !urgent.is_empty() {
        let chunk = urgent.drain(..urgent.len().min(CAPACITY));
        let ids = chunk
            .as_slice()
            .iter()
            .map(|(_, job)| job.account["account_id"].as_str().unwrap().to_owned())
            .collect();
        let Ok(allowed) = access(&host, &result.config, ids).await else {
            continue;
        };
        for (job, permitted) in chunk.zip(allowed) {
            if permitted {
                result.priority.push(job);
            }
        }
    }
    Ok(result)
}

// 仅在本轮没有任何已发请求、宿主明确确认休班时撤销占位。
// 合并当前记录，保留并发更新的参与开关、独立间隔、历史和处置记录。
pub(super) struct Reservation {
    at: i64,
    before: Value,
}

impl Reservation {
    pub fn new(saved: &Value, at: i64) -> Self {
        let mut before = serde_json::json!({});
        for field in [
            "last_log_trigger_at_ms",
            "last_inspection_at_ms",
            "next_at_ms",
            "verdict",
            "custom_interval_minutes",
        ] {
            if let Some(value) = saved.get(field) {
                before[field] = value.clone();
            }
        }
        Self { at, before }
    }

    fn restore(&self, current: &mut Value, cadence: Cadence, id: &str) -> bool {
        if current["last_inspection_at_ms"].as_i64() != Some(self.at) {
            return false;
        }
        for field in [
            "last_log_trigger_at_ms",
            "last_inspection_at_ms",
            "next_at_ms",
            "verdict",
        ] {
            if let Some(value) = self.before.get(field) {
                current[field] = value.clone();
            } else if let Some(fields) = current.as_object_mut() {
                fields.remove(field);
            }
        }
        if current["custom_interval_minutes"] != self.before["custom_interval_minutes"]
            && let Some(anchor) = current["last_inspection_at_ms"].as_i64()
        {
            cadence.schedule(current, id, anchor);
        }
        true
    }

    pub async fn release(
        &self,
        host: &HostClient,
        id: &str,
        cadence: Cadence,
    ) -> Result<Value, PluginFault> {
        let key = account_key(id);
        for _ in 0..5 {
            let (version, mut current) = get(host, &key).await?;
            if !self.restore(&mut current, cadence, id) {
                return Ok(Value::Null);
            }
            match put(host, &key, version, current).await {
                Ok(_) => return Ok(Value::Null),
                Err(e) if e.code == ErrorCode::Conflict => continue,
                Err(e) => return Err(e),
            }
        }
        Err(PluginFault::new(ErrorCode::Conflict, "巡检占位已变更"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn shift_boundary_releases_only_the_unsent_slot() {
        let plan = Cadence::CrossHour;
        let mut saved =
            json!({"verdict":"normal", "last_inspection_at_ms":1000, "next_at_ms":3000000});
        let hold = Reservation::new(&saved, 5000000);
        plan.schedule(&mut saved, "a", 5000000);
        saved.as_object_mut().unwrap().remove("verdict");
        saved["last_log_trigger_at_ms"] = json!(5000000);
        saved["inspection_enabled"] = json!(false);
        saved["custom_interval_minutes"] = json!(20);
        assert!(hold.restore(&mut saved, plan, "a"));
        assert_eq!(saved["verdict"], "normal");
        assert!(saved.get("last_log_trigger_at_ms").is_none());
        assert_eq!(saved["inspection_enabled"], false);
        assert_eq!(saved["last_inspection_at_ms"], 1000);
        assert_eq!(saved["next_at_ms"], 1201000);
        assert!(!hold.restore(&mut saved, plan, "a"));
        let mut new = json!({"custom_interval_minutes":1});
        let hold = Reservation::new(&new, 10);
        plan.schedule(&mut new, "b", 10);
        assert!(hold.restore(&mut new, plan, "b"));
        assert_eq!(new, json!({"custom_interval_minutes":1}));
    }

    fn jobs(n: usize) -> Vec<Candidate> {
        (0..n)
            .map(|i| Candidate {
                account: json!({"account_id":i.to_string()}),
                revision: None,
                saved: json!({}),
            })
            .collect()
    }

    #[test]
    fn new_accounts_get_the_available_slots_before_routine_checks() {
        let mut b = Batch {
            config: json!({}),
            next: Instant::now(),
            timers: Timers::new(),
            renew: false,
            priority: vec![],
            first: jobs(14),
            regular: jobs(8),
        };
        let batch: Vec<_> = b.take_jobs(16, 0).map(|(first, _)| first).collect();
        assert_eq!(batch.len(), 16);
        assert!(batch[..14].iter().all(|first| *first == Trigger::First));
        assert_eq!(batch[14..], [Trigger::Scheduled; 2]);
        b.first = jobs(16);
        assert_eq!(b.take_jobs(10, 0).count(), 10);
        b.regular = jobs(8);
        assert_eq!(b.take_jobs(9, 7).count(), 1);
    }
}
