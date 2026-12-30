//! 发现账号与执行检测分开。某个模型长时间未返回时仍能发现新账号。
use super::{Running, accounts, effective_inspection_window, in_scope, validate_settings};
use crate::{
    cadence::Cadence,
    state::{account_key, audio_key, get, pelican_key, settings},
};
use chrono::Utc;
use gateway_plugin_sdk::{PluginFault, client::HostClient};
use serde_json::Value;
use std::{collections::HashMap, time::Duration};
use tokio::time::Instant;

// CPR 3.70 的 MAX_MODEL_STREAMS_PER_CALL。维护任务内手动鹈鹕也使用这批名额。
pub(super) const CAPACITY: usize = 16;
pub(super) const POLL: Duration = Duration::from_secs(5);
const REGULAR_LIMIT: usize = 8;

pub(super) type Timers = HashMap<String, (Cadence, i64)>;

pub(super) struct Candidate {
    pub account: Value,
    pub revision: Option<u64>,
    pub saved: Value,
}

pub(super) struct Batch {
    pub config: Value,
    pub next: Instant,
    pub timers: Timers,
    first: Vec<Candidate>,
    regular: Vec<Candidate>,
}

impl Batch {
    pub fn take_jobs(
        &mut self,
        available: usize,
        regular_running: usize,
    ) -> impl Iterator<Item = (bool, Candidate)> + '_ {
        let regular_slots = REGULAR_LIMIT.saturating_sub(regular_running);
        self.first
            .drain(..)
            .map(|job| (true, job))
            .chain(
                self.regular
                    .drain(..)
                    .take(regular_slots)
                    .map(|job| (false, job)),
            )
            .take(available)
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
) -> Result<Batch, PluginFault> {
    let mut result = Batch {
        config: settings(get(&host, "settings").await?.1),
        next: Instant::now() + POLL,
        timers: HashMap::new(),
        first: vec![],
        regular: vec![],
    };
    if result.config["enabled"] != true {
        return Ok(result);
    }
    validate_settings(&result.config)?;
    let window = effective_inspection_window(&result.config).await;
    let now = Utc::now().timestamp_millis();
    let open_at = window.next_allowed(now);
    if open_at > now {
        result.defer(open_at, now);
        return Ok(result);
    }

    for account in accounts(&host).await? {
        if !in_scope(&account, &result.config) {
            continue;
        }
        let id = account["account_id"].as_str().unwrap();
        if running.lock().unwrap().contains_key(id) {
            continue;
        }
        let cadence = Cadence::for_account(&account);
        let now = Utc::now().timestamp_millis();
        // 只缓存未到期的时间。套餐变化、到期或重启后必须重新读取持久化状态。
        if let Some(&(plan, at)) = timers.get(id)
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
        let due = match cadence.scheduled(&saved) {
            Some(at) => Some(at),
            None => {
                let (_, pelican) = get(&host, &pelican_key(id)).await?;
                let (_, audio) = get(&host, &audio_key(id)).await?;
                cadence.legacy_due(id, &saved, &pelican, &audio)
            }
        };
        if let Some(at) = due.filter(|at| *at > now) {
            result.timers.insert(id.to_owned(), (cadence, at));
            result.defer(at, now);
            continue;
        }
        let job = Candidate {
            account,
            revision,
            saved,
        };
        if due.is_none() {
            result.first.push(job);
            if result.first.len() == CAPACITY {
                break;
            }
        } else if result.regular.len() < REGULAR_LIMIT {
            result.regular.push(job);
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
            first: jobs(14),
            regular: jobs(8),
        };
        let batch: Vec<_> = b.take_jobs(16, 0).map(|(first, _)| first).collect();
        assert_eq!(batch.len(), 16);
        assert!(batch[..14].iter().all(|first| *first));
        assert_eq!(batch[14..], [false, false]);
        b.first = jobs(16);
        assert_eq!(b.take_jobs(10, 0).count(), 10);
        b.regular = jobs(8);
        assert_eq!(b.take_jobs(9, 7).count(), 1);
    }
}
