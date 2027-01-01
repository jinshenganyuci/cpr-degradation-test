//! 自动巡检按账号计时。单轮内的糖果重试不经过这里的到期判断。
use chrono::DateTime;
use serde_json::{Value, json};
use std::{collections::hash_map::RandomState, hash::BuildHasher};

pub const DEFAULT_PLUS_MINUTES: u32 = 30;
pub const MIN_MINUTES: i64 = 30;
pub const MAX_MINUTES: i64 = 60;
const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;

fn bounds(anchor: i64) -> (i64, i64) {
    // 北京时间为 UTC+8，整点与 UTC 对齐。保留秒与毫秒，避免向下取整提前执行。
    let next_hour = anchor.saturating_add(HOUR - anchor.rem_euclid(HOUR));
    let lower = next_hour.max(anchor.saturating_add(MIN_MINUTES * MINUTE));
    (lower, anchor.saturating_add(MAX_MINUTES * MINUTE))
}

fn sample(anchor: i64, draw: u64) -> i64 {
    let (lower, upper) = bounds(anchor);
    lower + (draw % (upper - lower + 1) as u64) as i64
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cadence {
    Plus(u32),
    CrossHour,
}

pub fn plus_minutes(config: &Value) -> Option<u32> {
    u32::try_from(config["plus_interval_minutes"].as_u64()?)
        .ok()
        .filter(|minutes| *minutes > 0)
}

pub fn custom_minutes(value: &Value) -> Option<u32> {
    let minutes = u32::try_from(value.as_u64()?).ok()?;
    (1..=1440).contains(&minutes).then_some(minutes)
}

pub fn legacy_anchor(state: &Value, pelican: &Value, legacy_probe: &Value) -> Option<i64> {
    [state, pelican, legacy_probe]
        .into_iter()
        .filter_map(|s| s["results"].as_array())
        .flatten()
        .filter(|r| r["inspection"] == true)
        .filter_map(|r| {
            let start = DateTime::parse_from_rfc3339(r["time"].as_str()?).ok()?;
            let elapsed = r["duration_ms"].as_i64().unwrap_or(0).max(0);
            start.timestamp_millis().checked_add(elapsed)
        })
        .max()
        // 历史被清空时按旧版最短可配间隔 1 分钟保守推算，避免过早复测。
        .or_else(|| state["next_at_ms"].as_i64()?.checked_sub(MINUTE))
}

impl Cadence {
    pub fn for_account(account: &Value, config: &Value) -> Self {
        if account["plan_type"]
            .as_str()
            .is_some_and(|p| p.trim().eq_ignore_ascii_case("plus"))
        {
            Self::Plus(plus_minutes(config).unwrap_or(DEFAULT_PLUS_MINUTES))
        } else {
            Self::CrossHour
        }
    }

    // 套餐决定默认值。每次读写计划时看最新账号状态，避免在途巡检覆盖刚改的间隔。
    fn fixed_due(self, state: &Value, anchor: i64) -> Option<i64> {
        let minutes = custom_minutes(&state["custom_interval_minutes"]).or(match self {
            Self::Plus(minutes) => Some(minutes),
            Self::CrossHour => None,
        })?;
        Some(anchor.saturating_add(i64::from(minutes) * MINUTE))
    }

    pub fn change_interval(
        self,
        state: &mut Value,
        id: &str,
        minutes: Option<u32>,
        anchor: Option<i64>,
    ) {
        if let Some(minutes) = minutes {
            state["custom_interval_minutes"] = json!(minutes);
        } else if let Some(object) = state.as_object_mut() {
            object.remove("custom_interval_minutes");
        }
        // 首检前不生成锚点。恢复非 Plus 默认时只重新抽取一次，不沿用固定的截止时间。
        if let Some(anchor) = anchor {
            self.schedule(state, id, anchor);
        }
    }

    /// 请求前先占位，正常收尾后从本轮最后一次检测结束起算。
    pub fn schedule(self, state: &mut Value, id: &str, anchor: i64) {
        let next = self
            .fixed_due(state, anchor)
            .unwrap_or_else(|| sample(anchor, RandomState::new().hash_one((id, anchor))));
        state["last_inspection_at_ms"] = json!(anchor);
        state["next_at_ms"] = json!(next);
    }

    pub fn scheduled(self, state: &Value) -> Option<i64> {
        let anchor = state["last_inspection_at_ms"].as_i64()?;
        // 始终用当前间隔和上轮结束时间计算，修改间隔后旧计划立即失效。
        if let Some(due) = self.fixed_due(state, anchor) {
            return Some(due);
        }
        let (lower, upper) = bounds(anchor);
        Some(
            state["next_at_ms"]
                .as_i64()
                .unwrap_or(upper)
                .clamp(lower, upper),
        )
    }

    /// 旧版本优先用三种检测的自动记录还原上轮结束时间，忽略手动测试。
    pub fn legacy_due(
        self,
        id: &str,
        state: &Value,
        pelican: &Value,
        legacy_probe: &Value,
    ) -> Option<i64> {
        let anchor = legacy_anchor(state, pelican, legacy_probe)?;
        if let Some(due) = self.fixed_due(state, anchor) {
            return Some(due);
        }
        let seed = format!("inspection-v1:{id}:{anchor}");
        let digest = crate::window::sha256(seed.as_bytes());
        let draw = u64::from_be_bytes(digest[..8].try_into().unwrap());
        Some(sample(anchor, draw))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_minute_positions_stay_in_the_next_hour_for_every_draw() {
        for sec in 0..3600 {
            for ms in [0, 1, 999] {
                let anchor = 23 * HOUR + sec * 1000 + ms;
                let (lo, hi) = bounds(anchor);
                assert_eq!(lo, (24 * HOUR).max(anchor + 30 * MINUTE));
                assert_eq!(hi, anchor + HOUR);
                for draw in [0, 1, 123456789, u64::MAX] {
                    let next = sample(anchor, draw);
                    assert_eq!(next / HOUR, 24);
                    assert!((30 * MINUTE..=HOUR).contains(&(next - anchor)));
                }
            }
        }
    }

    #[test]
    fn exact_hour_and_inclusive_endpoints() {
        assert_eq!(bounds(10 * HOUR), (11 * HOUR, 11 * HOUR));
        assert_eq!(
            bounds(10 * HOUR + 10 * MINUTE),
            (11 * HOUR, 11 * HOUR + 10 * MINUTE)
        );
        let t = 10 * HOUR + 40 * MINUTE + 987;
        assert_eq!(sample(t, 0), t + 30 * MINUTE);
        assert_eq!(sample(t, (30 * MINUTE) as u64), t + HOUR);
        assert_ne!(sample(t, 42), sample(t, 43));
    }

    #[test]
    fn account_timers_survive_reload_and_never_run_early() {
        let mut a = json!({"inspection_enabled":true});
        let mut b = json!({});
        Cadence::CrossHour.schedule(&mut a, "a", 10 * HOUR + 5 * MINUTE);
        Cadence::CrossHour.schedule(&mut b, "b", 11 * HOUR + 45 * MINUTE);
        let reload: Value = serde_json::from_str(&a.to_string()).unwrap();
        assert_eq!(
            Cadence::CrossHour.scheduled(&a),
            Cadence::CrossHour.scheduled(&reload)
        );
        assert!(
            Cadence::CrossHour.scheduled(&a).unwrap() < Cadence::CrossHour.scheduled(&b).unwrap()
        );
        assert_eq!(a["inspection_enabled"], true);
        a["next_at_ms"] = json!(10 * HOUR + 35 * MINUTE);
        assert_eq!(Cadence::CrossHour.scheduled(&a), Some(11 * HOUR));
        a["next_at_ms"] = json!(15 * HOUR);
        assert_eq!(
            Cadence::CrossHour.scheduled(&a),
            Some(11 * HOUR + 5 * MINUTE)
        );
    }

    #[test]
    fn migrate_all_modes_ignoring_manual_results_and_old_half_hour_deadline() {
        let state = json!({"next_at_ms":2400000,"results":[
            {"inspection":true,"time":"1970-01-01T08:10:00+08:00","duration_ms":5000},
            {"inspection":false,"time":"1970-01-01T08:59:00+08:00"}]});
        let pl = json!({"results":[{"inspection":true,"time":"1970-01-01T00:43:00Z"}]});
        let legacy_probe = json!({"results":[{"inspection":true,"time":"1970-01-01T00:59:59Z","duration_ms":1000}]});
        let empty = json!({});
        let old = Cadence::CrossHour
            .legacy_due("a", &state, &empty, &empty)
            .unwrap();
        assert!((HOUR..=HOUR + 10 * MINUTE + 5000).contains(&old));
        assert_eq!(
            Cadence::CrossHour.legacy_due("a", &state, &empty, &empty),
            Some(old)
        );
        assert!(
            Cadence::CrossHour
                .legacy_due("a", &state, &pl, &empty)
                .unwrap()
                >= 73 * MINUTE
        );
        assert_eq!(
            Cadence::CrossHour.legacy_due("a", &state, &pl, &legacy_probe),
            Some(2 * HOUR)
        );
        assert_eq!(
            Cadence::CrossHour.legacy_due("a", &empty, &empty, &empty),
            None
        );
    }

    #[test]
    fn plus_defaults_to_thirty_minutes_even_with_old_random_deadlines() {
        let plus = Cadence::for_account(&json!({"plan_type":" Plus "}), &json!({}));
        assert_eq!(plus, Cadence::Plus(30));
        for name in ["Pro", "promax", "free", "plus_team", ""] {
            assert_eq!(
                Cadence::for_account(
                    &json!({"plan_type":name}),
                    &json!({"plus_interval_minutes":7})
                ),
                Cadence::CrossHour
            );
        }
        for n in 0..60 {
            let start = 23 * HOUR + n * MINUTE + 1234;
            let mut state = json!({});
            Cadence::CrossHour.schedule(&mut state, "id", start);
            assert_eq!(plus.scheduled(&state), Some(start + 30 * MINUTE));
            plus.schedule(&mut state, "id", start);
            assert_eq!(state["next_at_ms"], start + 30 * MINUTE);
            assert_eq!(plus.scheduled(&state), Some(start + 30 * MINUTE));
            assert!(Cadence::CrossHour.scheduled(&state).unwrap() >= 24 * HOUR);
        }
    }

    #[test]
    fn changing_plus_interval_replaces_cached_deadlines_without_resetting_the_anchor() {
        let account = json!({"plan_type":"plus"});
        let old = Cadence::Plus(30);
        let anchor = 23 * HOUR + 55 * MINUTE + 2345;
        let mut saved = json!({});
        old.schedule(&mut saved, "a", anchor);
        let legacy = json!({"results":[{"inspection":true,"time":"1970-01-01T23:55:00Z","duration_ms":2345}]});
        let empty = json!({});
        for minutes in [1, 12, 45, 90, 1440] {
            let settings = json!({"plus_interval_minutes":minutes});
            let plan = Cadence::for_account(&account, &settings);
            assert_ne!(plan, old);
            let due = anchor + minutes * MINUTE;
            assert_eq!(plan.scheduled(&saved), Some(due));
            assert_eq!(plan.legacy_due("a", &legacy, &empty, &empty), Some(due));
            assert_eq!(plan.legacy_due("a", &empty, &empty, &empty), None);
            let mut next = json!({});
            plan.schedule(&mut next, "a", anchor);
            assert_eq!(next["next_at_ms"], due);
            assert_eq!(next["last_inspection_at_ms"], anchor);
        }
    }

    #[test]
    fn plus_legacy_history_and_first_inspection_are_distinct() {
        let state = json!({"results":[{"inspection":true, "time":"1970-01-01T00:05:00Z","duration_ms":2345}]});
        let empty = json!({});
        assert_eq!(
            Cadence::Plus(30).legacy_due("a", &empty, &empty, &state),
            Some(35 * MINUTE + 2345)
        );
        assert_eq!(
            Cadence::Plus(30).legacy_due("a", &empty, &empty, &empty),
            None
        );
    }

    #[test]
    fn only_integer_intervals_from_one_to_one_day_are_valid() {
        for invalid in [
            json!(0),
            json!(-1),
            json!(1441),
            json!(2.5),
            json!("15"),
            json!(false),
            Value::Null,
        ] {
            assert_eq!(custom_minutes(&invalid), None);
        }
        for minutes in 1..=1440 {
            assert_eq!(custom_minutes(&json!(minutes)), Some(minutes));
        }
    }

    #[test]
    fn overrides_ignore_plan_and_hour_and_restore_from_the_same_anchor() {
        let anchor = 9 * HOUR + 7 * MINUTE + 1234;
        for plan in [
            "promax",
            "pro",
            "prolite",
            "businesspremium",
            "business",
            "team",
            "Plus",
            "other",
        ] {
            let default = Cadence::for_account(
                &json!({"plan_type":plan}),
                &json!({"plus_interval_minutes":47}),
            );
            let mut state = json!({"inspection_enabled":false,"results":[{"ok":true}],"last_disable":{"outcome":"disabled"}});
            default.schedule(&mut state, "a", anchor);
            for n in [1440, 20, 1] {
                default.change_interval(&mut state, "a", Some(n), Some(anchor));
                let due = anchor + i64::from(n) * MINUTE;
                assert_eq!(state["next_at_ms"], due);
                assert_eq!(Cadence::Plus(99).scheduled(&state), Some(due));
                assert_eq!(Cadence::CrossHour.scheduled(&state), Some(due));
                assert_eq!(state["last_inspection_at_ms"], anchor);
            }
            default.change_interval(&mut state, "a", None, Some(anchor));
            assert!(state.get("custom_interval_minutes").is_none());
            let due = default.scheduled(&state).unwrap();
            if plan == "Plus" {
                assert_eq!(due, anchor + 47 * MINUTE);
            } else {
                assert!((10 * HOUR..=anchor + HOUR).contains(&due));
            }
            assert_eq!(state["next_at_ms"], due);
            assert_eq!(state["inspection_enabled"], false);
            assert_eq!(state["results"][0]["ok"], true);
            assert_eq!(state["last_disable"]["outcome"], "disabled");
        }
    }

    #[test]
    fn first_inspection_stays_pending_and_finish_uses_latest_override() {
        let c = Cadence::CrossHour;
        let mut state = json!({});
        c.change_interval(&mut state, "a", Some(10), None);
        assert!(c.scheduled(&state).is_none());
        assert!(state.get("next_at_ms").is_none());
        let start = 8 * HOUR;
        c.schedule(&mut state, "a", start);
        c.change_interval(&mut state, "a", Some(15), Some(start));
        c.schedule(&mut state, "a", start + 9311);
        assert_eq!(state["next_at_ms"], start + 9311 + 15 * MINUTE);
    }

    #[test]
    fn legacy_override_recovers_end_of_inspection_not_last_manual_test() {
        let mut state = json!({"results":[{"inspection":false,"time":"1970-01-01T01:00:00Z"}]});
        let pl = json!({"results":[{"inspection":true,"time":"1970-01-01T00:01:00Z","duration_ms":1234}]});
        let anchor = legacy_anchor(&state, &pl, &Value::Null);
        Cadence::Plus(30).change_interval(&mut state, "a", Some(20), anchor);
        assert_eq!(state["last_inspection_at_ms"], MINUTE + 1234);
        assert_eq!(state["next_at_ms"], 21 * MINUTE + 1234);
    }
}
