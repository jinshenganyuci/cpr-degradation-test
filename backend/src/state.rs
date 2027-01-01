//! 插件私有状态通过宿主版本校验读写，历史按账号保存
use crate::cadence;
use gateway_plugin_sdk::{
    ErrorCode, PluginFault,
    call::host::*,
    client::{HostClient, SessionError},
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

pub fn fault(message: &str) -> PluginFault {
    PluginFault::new(ErrorCode::InvalidInput, message)
}

pub async fn callback<I: Serialize, O: DeserializeOwned>(
    host: &HostClient,
    method: &str,
    input: I,
) -> Result<O, PluginFault> {
    let reply = host
        .call(
            method,
            serde_json::to_value(input).map_err(|_| fault("请求编码失败"))?,
            Vec::new(),
        )
        .await
        .map_err(SessionError::into_plugin_fault)?;
    serde_json::from_value(reply.result).map_err(|_| fault("宿主响应格式无效"))
}

pub async fn get(host: &HostClient, key: &str) -> Result<(Option<u64>, Value), PluginFault> {
    let result: StateGetResult = callback(
        host,
        STATE_GET,
        StateGetRequest {
            namespace: "evaluation".into(),
            key: key.into(),
        },
    )
    .await?;
    Ok(result
        .record
        .map(|r| (Some(r.version), r.value))
        .unwrap_or((None, json!({}))))
}

pub async fn put(
    host: &HostClient,
    key: &str,
    version: Option<u64>,
    value: Value,
) -> Result<u64, PluginFault> {
    let result: StatePutResult = callback(
        host,
        STATE_PUT,
        StatePutRequest {
            namespace: "evaluation".into(),
            key: key.into(),
            value,
            expected_version: version,
        },
    )
    .await?;
    Ok(result.version)
}

pub async fn delete_key(host: &HostClient, key: &str) -> Result<(), PluginFault> {
    if let (Some(version), _) = get(host, key).await? {
        callback::<_, StateDeleteResult>(
            host,
            STATE_DELETE,
            StateDeleteRequest {
                namespace: "evaluation".into(),
                key: key.into(),
                expected_version: version,
            },
        )
        .await?;
    }
    Ok(())
}

pub fn account_key(id: &str) -> String {
    format!("account.{id}")
}

pub fn pelican_key(id: &str) -> String {
    format!("pelican.{id}")
}

pub fn pelican_page_key(account_id: &str, record_id: &str) -> String {
    format!("pelican_page.{account_id}.{record_id}")
}

pub fn tibo_key(id: &str) -> String {
    format!("tibo.{id}")
}

// 仅用于还原没有持久化巡检时间的旧计划，不向新历史导入任何记录。
pub fn legacy_probe_key(id: &str) -> String {
    format!("audio.{id}")
}

pub fn valid_effort(v: &Value) -> bool {
    matches!(
        v["effort"].as_str(),
        Some("none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max")
    )
}

pub fn settings(value: Value) -> Value {
    let mut defaults = json!({
        "enabled": false,
        "log_trigger_enabled": true,
        "log_trigger_codes": ["server_is_overloaded", "503"],
        "log_trigger_cooldown_minutes": 15,
        "disable_on_degraded": true,
        "sign_out_on_degraded": false,
        "inspection_mode": "candy",
        "pelican_variant": "original",
        "client_key_id": "",
        "group_id": "",
        "model": "gpt-6.1-sol",
        "effort": "low",
        "max_tests_per_account": 3,
        "plus_interval_minutes": cadence::DEFAULT_PLUS_MINUTES,
        "inspection_start": "07:00",
        "inspection_end": "01:00"
    });
    if let Some(object) = value.as_object() {
        for (k, v) in object {
            defaults[k] = v.clone();
        }
    }
    if defaults["inspection_mode"] == "audio" {
        defaults["inspection_mode"] = json!("tibo");
        // 旧版固定模型，允许未填写模型和推理强度。
        if defaults["model"]
            .as_str()
            .is_none_or(|s| s.trim().is_empty())
        {
            defaults["model"] = json!("gpt-6.1-sol");
        }
        if !valid_effort(&defaults) {
            defaults["effort"] = json!("low");
        }
    }
    // 兼容旧管理端的字段，升级时不再沿用 30/30 等旧间隔。
    defaults["min_wait_minutes"] = json!(cadence::MIN_MINUTES);
    defaults["max_wait_minutes"] = json!(cadence::MAX_MINUTES);
    defaults
}

pub fn merge_history(saved: &mut Value, incoming: &[Value]) {
    let mut history = saved["results"].as_array().cloned().unwrap_or_default();
    for entry in incoming {
        if !history
            .iter()
            .any(|r| r["run_id"] == entry["run_id"] && r["time"] == entry["time"])
        {
            history.push(entry.clone());
        }
    }
    history.sort_by_key(|r| r["time"].as_str().unwrap_or("").to_owned());
    if history.len() > 20 {
        history.drain(..history.len() - 20);
    }
    saved["results"] = json!(history);
}

pub fn merge_pelican_history(saved: &mut Value, incoming: &[Value]) -> Vec<String> {
    let mut history = saved["results"].as_array().cloned().unwrap_or_default();
    for entry in incoming {
        if !history
            .iter()
            .any(|r| r["run_id"] == entry["run_id"] && r["time"] == entry["time"])
        {
            history.push(entry.clone());
        }
    }
    history.sort_by_key(|r| r["time"].as_str().unwrap_or("").to_owned());
    let mut pruned = Vec::new();
    if history.len() > 20 {
        for dropped in history.drain(..history.len() - 20) {
            if let Some(id) = dropped["id"].as_str() {
                pruned.push(id.to_owned());
            }
        }
    }
    saved["results"] = json!(history);
    pruned
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migration_keeps_settings_and_only_replaces_the_retired_mode() {
        for (before, after) in [
            ("audio", "tibo"),
            ("candy", "candy"),
            ("pelican", "pelican"),
            ("tibo", "tibo"),
        ] {
            let saved = json!({"inspection_mode":before, "model":"custom", "effort":"high",
                "group_id":"g", "plus_interval_minutes":21, "enabled":true, "sign_out_on_degraded":true,
                "client_key_id":"demo", "inspection_start":"06:00", "max_tests_per_account":7});
            let effective = settings(saved.clone());
            assert_eq!(effective["inspection_mode"], after);
            for (key, value) in saved.as_object().unwrap() {
                if key != "inspection_mode" {
                    assert_eq!(effective[key], *value);
                }
            }
            assert_eq!(settings(effective.clone()), effective);
        }
    }

    #[test]
    fn import_preserves_new_results_and_deduplicates_retries() {
        let old = json!({"run_id":"old","time":"2026-01-01T00:00:00Z","ok":true});
        let new = json!({"run_id":"new","time":"2026-01-02T00:00:00Z","ok":false});
        let mut state = json!({"results":[new.clone()]});
        merge_history(&mut state, &[old.clone(), old]);
        assert_eq!(state["results"].as_array().unwrap().len(), 2);
        assert_eq!(state["results"][1], new);
    }

    #[test]
    fn pelican_history_prunes_oldest_ids_past_twenty() {
        let mut state = json!({});
        let items: Vec<Value> = (0..22)
            .map(|i| {
                json!({
                    "id": format!("rec-{i:02}"),
                    "run_id": format!("run-{i:02}"),
                    "time": format!("2026-01-{:02}T00:00:00Z", i + 1),
                    "variant": "original",
                    "status": "completed"
                })
            })
            .collect();
        let pruned = merge_pelican_history(&mut state, &items);
        assert_eq!(state["results"].as_array().unwrap().len(), 20);
        assert_eq!(pruned, vec!["rec-00".to_string(), "rec-01".to_string()]);
    }
}
