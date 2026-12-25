//! 统一中转服务与自动巡检时间段：支持每日 ±30 分钟确定性随机跳动，
//! 与 gateway.py 使用完全一致的 SHA-256 偏移算法，保证中转网关与自动巡检严格对齐。

use crate::state::fault;
use chrono::{Datelike, Days, NaiveDate, TimeZone, Utc};
use gateway_plugin_sdk::PluginFault;
use serde_json::Value;

const MINUTE_MS: i64 = 60_000;
const DAY_MINUTES: i64 = 24 * 60;
const BEIJING_OFFSET_MS: i64 = 8 * 60 * MINUTE_MS;
pub const DEFAULT_JITTER_MINUTES: i64 = 30;

/// 纯 Rust SHA-256（无额外依赖），与 Python `hashlib.sha256` 逐字节一致
pub(super) fn sha256(input: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (input.len() as u64).wrapping_mul(8);
    let mut msg = input.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// 与 `gateway.py::daily_jitter_minutes` 完全一致：按北京时间日期确定性生成 [-max_jitter, +max_jitter] 分钟偏移
pub fn daily_jitter_minutes(date: NaiveDate, kind: &str, max_jitter: i64) -> i64 {
    if max_jitter <= 0 {
        return 0;
    }
    let key = format!(
        "cpr-relay-hours:v1:{:04}-{:02}-{:02}:{kind}",
        date.year(),
        date.month(),
        date.day()
    );
    let digest = sha256(key.as_bytes());
    let num = u64::from_be_bytes([
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7],
    ]);
    let span = (max_jitter as u64) * 2 + 1;
    (num % span) as i64 - max_jitter
}

fn parse_hhmm(value: &Value) -> Option<i64> {
    let s = value.as_str()?;
    let [h1, h2, b':', m1, m2] = *s.as_bytes() else {
        return None;
    };
    if ![h1, h2, m1, m2].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let hour = (h1 - b'0') * 10 + h2 - b'0';
    let minute = (m1 - b'0') * 10 + m2 - b'0';
    (hour < 24 && minute < 60).then_some(i64::from(hour) * 60 + i64::from(minute))
}

fn beijing_date(at_ms: i64) -> NaiveDate {
    let bj_ms = at_ms.saturating_add(BEIJING_OFFSET_MS);
    let secs = bj_ms.div_euclid(1000);
    Utc.timestamp_opt(secs, 0)
        .single()
        .map(|dt| dt.date_naive())
        .unwrap_or_else(|| NaiveDate::from_ymd_opt(2026, 1, 1).unwrap())
}

fn beijing_midnight_utc_ms(date: NaiveDate) -> i64 {
    let dt = date.and_hms_opt(0, 0, 0).unwrap();
    Utc.from_utc_datetime(&dt).timestamp_millis() - BEIJING_OFFSET_MS
}

/// 统一的“中转服务 / 自动巡检”时间窗：
/// - `pause_enabled == false`：全天开放（中转和自动巡检均全天允许）
/// - `pause_enabled == true`：每天 `[pause_start + jitter, pause_end + jitter)` 暂停中转且暂停发起自动巡检，
///   其余开放时段同时允许中转服务与自动巡检。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InspectionWindow {
    pause_enabled: bool,
    pause_start: i64,
    pause_end: i64,
    jitter_minutes: i64,
}

impl InspectionWindow {
    /// 从中转网关返回的 relay-hours JSON 构建（自动巡检与中转服务完全共用同一时间段）
    pub fn from_relay_hours(relay: &Value) -> Result<Self, PluginFault> {
        let enabled = relay["enabled"]
            .as_bool()
            .ok_or_else(|| fault("中转时间段 enabled 字段无效"))?;
        let start = parse_hhmm(&relay["start"]).ok_or_else(|| fault("中转暂停时间须为 HH:MM"))?;
        let end = parse_hhmm(&relay["end"]).ok_or_else(|| fault("中转恢复时间须为 HH:MM"))?;
        let jitter = relay["jitter_minutes"]
            .as_i64()
            .unwrap_or(DEFAULT_JITTER_MINUTES)
            .clamp(0, 60);
        if start == end {
            return Err(fault("暂停时间和恢复时间不能相同"));
        }
        Ok(Self {
            pause_enabled: enabled,
            pause_start: start,
            pause_end: end,
            jitter_minutes: jitter,
        })
    }

    /// 兜底：若网关暂不可达，沿用旧设置字段（允许窗口 [inspection_start, inspection_end) 即暂停窗口 [inspection_end, inspection_start)）
    pub fn from_settings(value: &Value) -> Result<Self, PluginFault> {
        let allow_start = parse_hhmm(&value["inspection_start"])
            .ok_or_else(|| fault("巡检开始时间须为 HH:MM"))?;
        let allow_end =
            parse_hhmm(&value["inspection_end"]).ok_or_else(|| fault("巡检结束时间须为 HH:MM"))?;
        if allow_start == allow_end {
            return Err(fault("巡检开始时间和结束时间不能相同"));
        }
        Ok(Self {
            pause_enabled: true,
            pause_start: allow_end,
            pause_end: allow_start,
            jitter_minutes: DEFAULT_JITTER_MINUTES,
        })
    }

    pub fn always_open() -> Self {
        Self {
            pause_enabled: false,
            pause_start: 60,
            pause_end: 420,
            jitter_minutes: DEFAULT_JITTER_MINUTES,
        }
    }

    /// 返回锚定在北京时间 `date` 当天的具体暂停区间 `[pause_start_ms, pause_end_ms)`（UTC 毫秒）
    pub fn pause_interval_ms(&self, date: NaiveDate) -> (i64, i64) {
        let start_offset = daily_jitter_minutes(date, "start", self.jitter_minutes);
        let end_offset = daily_jitter_minutes(date, "end", self.jitter_minutes);
        let midnight = beijing_midnight_utc_ms(date);
        let start_ms = midnight + (self.pause_start + start_offset) * MINUTE_MS;
        let end_day_shift = if self.pause_start < self.pause_end {
            0
        } else {
            DAY_MINUTES
        };
        let end_ms = midnight + (end_day_shift + self.pause_end + end_offset) * MINUTE_MS;
        (start_ms, end_ms)
    }

    /// 若 `at_ms` 落在某天的暂停时段内，返回该暂停区间结束时刻（恢复开放时刻）；否则返回 `at_ms`
    pub fn next_allowed(&self, at_ms: i64) -> i64 {
        if !self.pause_enabled {
            return at_ms;
        }
        let today = beijing_date(at_ms);
        let days = [
            today.checked_sub_days(Days::new(1)),
            Some(today),
            today.checked_add_days(Days::new(1)),
        ];
        for date in days.into_iter().flatten() {
            let (start_ms, end_ms) = self.pause_interval_ms(date);
            if at_ms >= start_ms && at_ms < end_ms {
                return end_ms;
            }
        }
        at_ms
    }

    pub fn is_open(&self, at_ms: i64) -> bool {
        self.next_allowed(at_ms) == at_ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn beijing_on(y: i32, mo: u32, d: u32, h: i64, m: i64) -> i64 {
        let date = NaiveDate::from_ymd_opt(y, mo, d).unwrap();
        beijing_midnight_utc_ms(date) + (h * 60 + m) * MINUTE_MS
    }

    #[test]
    fn relay_disabled_means_always_open() {
        let w = InspectionWindow::from_relay_hours(&json!({
            "enabled": false,
            "start": "01:00",
            "end": "07:00",
            "jitter_minutes": 30
        }))
        .unwrap();
        assert!(w.is_open(beijing_on(2026, 12, 23, 3, 0)));
        assert_eq!(
            w.next_allowed(beijing_on(2026, 12, 23, 3, 0)),
            beijing_on(2026, 12, 23, 3, 0)
        );
    }

    #[test]
    fn fixed_zero_jitter_matches_exact_pause_boundaries() {
        let w = InspectionWindow::from_relay_hours(&json!({
            "enabled": true,
            "start": "01:00",
            "end": "07:00",
            "jitter_minutes": 0
        }))
        .unwrap();
        assert!(w.is_open(beijing_on(2026, 12, 23, 0, 59)));
        assert!(!w.is_open(beijing_on(2026, 12, 23, 1, 0)));
        assert_eq!(
            w.next_allowed(beijing_on(2026, 12, 23, 1, 0)),
            beijing_on(2026, 12, 23, 7, 0)
        );
        assert_eq!(
            w.next_allowed(beijing_on(2026, 12, 23, 7, 0) - 1),
            beijing_on(2026, 12, 23, 7, 0)
        );
        assert!(w.is_open(beijing_on(2026, 12, 23, 7, 0)));
    }

    #[test]
    fn daily_jitter_is_bounded_varies_across_days_and_aligns_with_python_sha256() {
        // Cross-check SHA-256 test vector ("abc")
        let abc = sha256(b"abc");
        assert_eq!(
            abc[..4],
            [0xba, 0x78, 0x16, 0xbf],
            "SHA-256 must match standard FIPS 180-4 / Python hashlib"
        );

        let w = InspectionWindow::from_relay_hours(&json!({
            "enabled": true,
            "start": "01:00",
            "end": "07:00",
            "jitter_minutes": 30
        }))
        .unwrap();
        let mut seen_starts = std::collections::BTreeSet::new();
        let mut seen_ends = std::collections::BTreeSet::new();
        for day in 1..=30 {
            let date = NaiveDate::from_ymd_opt(2026, 12, day).unwrap();
            let so = daily_jitter_minutes(date, "start", 30);
            let eo = daily_jitter_minutes(date, "end", 30);
            assert!((-30..=30).contains(&so));
            assert!((-30..=30).contains(&eo));
            seen_starts.insert(so);
            seen_ends.insert(eo);
            let (s_ms, e_ms) = w.pause_interval_ms(date);
            assert!(w.is_open(s_ms - 1));
            assert!(!w.is_open(s_ms));
            assert_eq!(w.next_allowed(s_ms), e_ms);
            assert_eq!(w.next_allowed(e_ms - 1), e_ms);
            assert!(w.is_open(e_ms));
        }
        assert!(seen_starts.len() > 10);
        assert!(seen_ends.len() > 10);
    }

    #[test]
    fn overnight_pause_interval_resumes_next_morning() {
        let w = InspectionWindow::from_relay_hours(&json!({
            "enabled": true,
            "start": "23:00",
            "end": "06:00",
            "jitter_minutes": 0
        }))
        .unwrap();
        assert!(w.is_open(beijing_on(2026, 12, 23, 22, 59)));
        assert!(!w.is_open(beijing_on(2026, 12, 23, 23, 0)));
        assert_eq!(
            w.next_allowed(beijing_on(2026, 12, 23, 23, 30)),
            beijing_on(2026, 12, 24, 6, 0)
        );
        assert_eq!(
            w.next_allowed(beijing_on(2026, 12, 24, 5, 59)),
            beijing_on(2026, 12, 24, 6, 0)
        );
        assert!(w.is_open(beijing_on(2026, 12, 24, 6, 0)));
    }
}
