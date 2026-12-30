//! 糖果、鹈鹕与音频快检降智测试、历史与自动巡检，复用宿主账号、执行租约、代理和用量链
use crate::{
    RunKind, Running, audio, cadence, devices, pelican,
    review::{SkipReason, check_target, in_group},
    scheduling,
    state::*,
    window::InspectionWindow,
};
use chrono::Utc;
use gateway_plugin_sdk::{
    ErrorCode, PluginFault,
    call::{data::AccountFactsQuery, host::*, management::*, model::CanonicalEvent},
    client::{CallCancellation, HostClient, SessionError, TypedCall, TypedReply},
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const MAX_CONCURRENT_PELICANS: usize = 6;
const RECONCILE_MAX_RESIDENT: Duration = Duration::from_secs(1200);
const PELICAN_ACCEPT_MIN_BUDGET: Duration = Duration::from_secs(660);
mod inspection;
use inspection::Trigger;

pub(crate) struct PelicanJob {
    account_id: String,
    client_key_id: String,
    model: String,
    effort: String,
    variant: &'static pelican::PelicanVariant,
    run_id: String,
    _guard: Guard,
}

#[derive(Default)]
pub(crate) struct PelicanQueue {
    jobs: Mutex<VecDeque<PelicanJob>>,
    notify: tokio::sync::Notify,
}

impl PelicanQueue {
    fn push(&self, job: PelicanJob) {
        self.jobs.lock().unwrap().push_back(job);
        self.notify.notify_one();
    }

    fn pop(&self) -> Option<PelicanJob> {
        self.jobs.lock().unwrap().pop_front()
    }

    async fn notified(&self) {
        self.notify.notified().await;
    }
}

pub const PROMPT: &str = "不使用任何外部工具回答以下问题：\n\n在一个黑色的袋子里放有三种口味的糖果，每种糖果有两种不同的形状（圆形和五角星形，不同的形状靠手感可以分辨）。现已知不同口味的糖和不同形状的数量统计如下表。参赛者需要在活动前决定摸出的糖果数目，那么，最少取出多少个糖果才能保证手中同时拥有不同形状的苹果味和桃子味的糖？（同时手中有圆形苹果味匹配五角星桃子味糖果，或者有圆形桃子味匹配五角星苹果味糖果都满足要求）\n\n        苹果味  桃子味  西瓜味\n圆形       7      9      8\n五角星形   7      6      4\n";

pub fn registration() -> ManagementRegistration {
    let routes = [
        ("GET", "snapshot"),
        ("POST", "models"),
        ("GET", "relay-hours"),
        ("POST", "relay-hours"),
        ("POST", "run"),
        ("POST", "pelican-run"),
        ("POST", "pelican-page"),
        ("POST", "pelican-clear"),
        ("POST", "audio-run"),
        ("POST", "settings"),
        ("POST", "account"),
        ("POST", "scheduling"),
        ("POST", "inspect-now"),
        ("POST", "import"),
    ]
    .into_iter()
    .map(|(method, path)| ManagementRoute {
        method: method.into(),
        path: path.into(),
        request_content_types: if method == "GET" {
            vec![]
        } else {
            vec!["application/json".into()]
        },
        response_content_types: vec!["application/json".into()],
    })
    .collect();
    ManagementRegistration {
        routes,
        resources: ["web/index.html", "web/app.js", "web/app.css"]
            .into_iter()
            .map(|path| ManagementResource {
                path: path.into(),
                public: false,
            })
            .collect(),
        pages: vec![ManagementPage {
            id: "degradation-test".into(),
            title: "降智测试".into(),
            description: Some("糖果/鹈鹕/音频快检测试与自动巡检".into()),
            entry: "web/index.html".into(),
            icon: None,
        }],
        callbacks: vec![],
    }
}

fn reply(status: u16, value: Value) -> Result<TypedReply<ManagementResponse>, PluginFault> {
    Ok(TypedReply::new(ManagementResponse {
        status,
        content_type: "application/json".into(),
        headers: vec![],
    })
    .with_payload(serde_json::to_vec(&value).map_err(|_| fault("响应编码失败"))?))
}

pub async fn handle(
    call: TypedCall<ManagementRequest>,
    running: Running,
    queue: Arc<PelicanQueue>,
) -> Result<TypedReply<ManagementResponse>, PluginFault> {
    match route(&call, running, queue).await {
        Ok(v) => reply(200, v),
        Err(e) => reply(
            if e.code == ErrorCode::Conflict {
                409
            } else {
                400
            },
            json!({"error":{"message":e.message}}),
        ),
    }
}

async fn accounts(host: &HostClient) -> Result<Vec<Value>, PluginFault> {
    let mut cursor = None;
    let mut out = vec![];
    let mut groups = HashMap::new();
    loop {
        let p = host
            .account_facts(AccountFactsQuery {
                provider_id: Some("openai".into()),
                cursor,
                limit: 200,
            })
            .await?;
        for a in p.accounts {
            groups.insert(a.account_id, (a.group_ids, a.updated_at_ms));
        }
        cursor = p.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    let mut cursor = None;
    loop {
        let request = AuthListRequest {
            provider_id: Some("openai".into()),
            cursor,
            limit: 200,
        };
        let response = host
            .call(
                AUTH_LIST,
                json!({}),
                serde_json::to_vec(&request).map_err(|_| fault("账号请求编码失败"))?,
            )
            .await
            .map_err(SessionError::into_plugin_fault)?;
        if response.result != json!({}) {
            return Err(fault("账号响应元数据无效"));
        }
        let p: AuthListResult =
            serde_json::from_slice(&response.payload).map_err(|_| fault("账号响应格式无效"))?;
        for a in p.accounts {
            let id = a.account_id.clone();
            let mut v = serde_json::to_value(a).map_err(|_| fault("账号响应无效"))?;
            let (ids, updated) = groups.remove(&id).unwrap_or_default();
            v["group_ids"] = json!(ids);
            v["updated_at_ms"] = json!(updated);
            out.push(v);
        }
        cursor = p.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    Ok(out)
}

async fn keys(host: &HostClient) -> Result<Vec<ClientKey>, PluginFault> {
    let mut all = vec![];
    let mut cursor = None;
    loop {
        let p = host
            .list_keys(KeyListRequest { cursor, limit: 200 })
            .await?;
        all.extend(p.keys);
        cursor = p.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    Ok(all)
}

fn text<'a>(v: &'a Value, k: &str) -> Result<&'a str, PluginFault> {
    v[k].as_str()
        .filter(|s| !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control))
        .ok_or_else(|| fault(&format!("{k} 无效")))
}

fn record_id_text<'a>(v: &'a Value, k: &str) -> Result<&'a str, PluginFault> {
    let s = text(v, k)?;
    if s.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        Ok(s)
    } else {
        Err(fault(&format!("{k} 无效")))
    }
}

fn validate_effort(v: &Value) -> Result<(), PluginFault> {
    if !["none", "minimal", "low", "medium", "high", "xhigh", "max"]
        .contains(&v["effort"].as_str().unwrap_or(""))
    {
        return Err(fault("推理强度无效"));
    }
    Ok(())
}

async fn effective_inspection_window(config: &Value) -> InspectionWindow {
    if let Ok(relay) = crate::relay::request(None).await
        && let Ok(window) = InspectionWindow::from_relay_hours(&relay)
    {
        return window;
    }
    InspectionWindow::from_settings(config).unwrap_or_else(|_| InspectionWindow::always_open())
}

fn validate_settings(v: &Value) -> Result<(), PluginFault> {
    text(v, "client_key_id")?;
    let mode = v["inspection_mode"].as_str().unwrap_or("candy");
    if !matches!(mode, "candy" | "pelican" | "audio") {
        return Err(fault("检测方式无效"));
    }
    if mode != "audio" {
        text(v, "model")?;
        validate_effort(v)?;
    }
    if !v["sign_out_on_degraded"].is_boolean()
        || (v["sign_out_on_degraded"] == true && v["disable_on_degraded"] != true)
    {
        return Err(fault("自动登出全部设备需要先开启降级时停用账号"));
    }
    let variant = v["pelican_variant"].as_str().unwrap_or("original");
    if pelican::find_variant(variant).is_none() {
        return Err(fault("鹈鹕测试版本无效"));
    }
    if cadence::plus_minutes(v).is_none() {
        return Err(fault("Plus 巡检间隔必须是正整数分钟"));
    }
    if !(1..=10).contains(&v["max_tests_per_account"].as_u64().unwrap_or(0))
        || !v["enabled"].is_boolean()
        || !v["disable_on_degraded"].is_boolean()
    {
        return Err(fault("巡检开关或测试次数无效"));
    }
    Ok(())
}

async fn route(
    call: &TypedCall<ManagementRequest>,
    running: Running,
    queue: Arc<PelicanQueue>,
) -> Result<Value, PluginFault> {
    if !call.request.query.is_empty() {
        return Err(fault("此接口不支持查询参数"));
    }
    let host = &call.host;
    let body: Value = if call.payload.is_empty() {
        json!({})
    } else {
        serde_json::from_slice(&call.payload).map_err(|_| fault("请求 JSON 无效"))?
    };
    match (call.request.method.as_str(), call.request.path.as_str()) {
        ("GET", "snapshot") => {
            let (version, s) = get(host, "settings").await?;
            let settings = settings(s);
            let window = effective_inspection_window(&settings).await;
            let now = Utc::now().timestamp_millis();
            let mut list = vec![];
            for mut a in accounts(host).await? {
                let id = a["account_id"].as_str().unwrap().to_owned();
                let (v, state) = get(host, &account_key(&id)).await?;
                let (_, pl_state) = get(host, &pelican_key(&id)).await?;
                let (_, audio_state) = get(host, &audio_key(&id)).await?;
                let cadence = cadence::Cadence::for_account(&a, &settings);
                if let Some(due) = cadence
                    .scheduled(&state)
                    .or_else(|| cadence.legacy_due(&id, &state, &pl_state, &audio_state))
                {
                    a["next_inspection_at_ms"] = json!(window.next_allowed(due.max(now)));
                } else if settings["enabled"] == true
                    && in_scope(&a, &settings)
                    && state["inspection_enabled"] != false
                {
                    a["first_inspection_pending"] = json!(true);
                    if !window.is_open(now) {
                        a["next_inspection_at_ms"] = json!(window.next_allowed(now));
                    }
                }
                a["state"] = state;
                a["version"] = json!(v);
                a["pelicans"] = json!(pl_state["results"].as_array().cloned().unwrap_or_default());
                a["audios"] = json!(
                    audio_state["results"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default()
                );
                let active = running.lock().unwrap().get(&id).copied();
                a["running"] = json!(active == Some(RunKind::Candy));
                a["scheduling"] = json!(active == Some(RunKind::Scheduling));
                a["pelican_running"] = json!(active == Some(RunKind::Pelican));
                a["audio_running"] = json!(active == Some(RunKind::Audio));
                list.push(a);
            }
            Ok(json!({
                "accounts": list,
                "keys": keys(host).await?,
                "server_time_ms": Utc::now().timestamp_millis(),
                "settings": settings,
                "settings_version": version,
                "prompt": PROMPT,
                "pelican_variants": pelican::variants_json(),
                "audio_model": audio::MODEL,
                "audio_sample_id": audio::SAMPLE_ID,
            }))
        }
        ("GET", "relay-hours") => crate::relay::request(None).await,
        ("POST", "relay-hours") => crate::relay::request(Some(body)).await,
        ("POST", "models") => {
            let p: ModelListResult = callback(
                host,
                MODELS_LIST,
                ModelListRequest {
                    client_key_id: text(&body, "client_key_id")?.into(),
                    protocol: "openai".into(),
                    client_version: concat!("degradation-test/", env!("CARGO_PKG_VERSION")).into(),
                },
            )
            .await?;
            Ok(json!(p))
        }
        ("POST", "settings") => {
            let mut value = settings(body["value"].clone());
            let (_, saved) = get(host, "settings").await?;
            let current = settings(saved);
            // 保留旧客户端未提交的可选字段。关闭停用时同时撤销自动登出授权。
            for field in [
                "inspection_start",
                "inspection_end",
                "plus_interval_minutes",
                "inspection_mode",
                "pelican_variant",
                "disable_on_degraded",
                "sign_out_on_degraded",
            ] {
                if body["value"].get(field).is_none() {
                    value[field] = current[field].clone();
                }
            }
            if value["disable_on_degraded"] == false {
                value["sign_out_on_degraded"] = json!(false);
            }
            validate_settings(&value)?;
            if needs_confirmation(&current, &value) && body["confirm_sign_out_all"] != true {
                return Err(fault("请确认降级时自动登出该账号的全部设备"));
            }
            if !keys(host)
                .await?
                .iter()
                .any(|k| k.id == value["client_key_id"].as_str().unwrap() && k.enabled)
            {
                return Err(fault("请选择可用 Key"));
            }
            let version = put(host, "settings", body["expected_version"].as_u64(), value).await?;
            Ok(json!({"version":version}))
        }
        ("POST", "inspect-now") => inspection::inspect_now(host, running, &body).await,
        ("POST", "scheduling") => {
            let id = text(&body, "account_id")?;
            let _guard = acquire(running, id, RunKind::Scheduling)?;
            let account = accounts(host)
                .await?
                .into_iter()
                .find(|a| a["account_id"] == id && a["provider_id"] == "openai")
                .ok_or_else(|| fault("账号不存在"))?;
            let enabled = requested_change(&body, &account)?;
            match scheduling::set_enabled(host, id, enabled).await {
                scheduling::Outcome::Enabled | scheduling::Outcome::Disabled => {
                    // 启停已提交。计时记录保存失败也不能重发启停操作。
                    let closed = close_disable_timer(host, id).await.is_ok();
                    Ok(json!({"enabled": enabled, "timer_update_failed": !closed}))
                }
                scheduling::Outcome::Rejected => Err(fault("CPR 拒绝了账号启停请求")),
                _ => Err(fault("启停结果未确认，请刷新核对账号状态")),
            }
        }
        ("POST", "account") => {
            let id = text(&body, "account_id")?;
            if !accounts(host).await?.iter().any(|a| a["account_id"] == id) {
                return Err(fault("账号不存在"));
            }
            let (version, mut state) = get(host, &account_key(id)).await?;
            if body["expected_version"].as_u64() != version {
                return Err(PluginFault::new(ErrorCode::Conflict, "记录已更新，请刷新"));
            }
            state["inspection_enabled"] = json!(
                body["enabled"]
                    .as_bool()
                    .ok_or_else(|| fault("开关值无效"))?
            );
            let v = put(host, &account_key(id), version, state).await?;
            Ok(json!({"version":v}))
        }
        ("POST", "run") => {
            let mut config = settings(body.clone());
            config["enabled"] = json!(false);
            config["max_tests_per_account"] = json!(1);
            validate_settings(&config)?;
            let id = text(&body, "account_id")?;
            let run_id = text(&body, "run_id")?;
            let runs = body["runs"].as_u64().unwrap_or(1);
            if !(1..=10).contains(&runs) {
                return Err(fault("每账户次数须为 1–10"));
            }
            let a = accounts(host)
                .await?
                .into_iter()
                .find(|a| a["account_id"] == id)
                .ok_or_else(|| fault("账号不存在"))?;
            if a["enabled"] != true {
                return Err(fault("账号已停用，请先打开「启用」开关"));
            }
            let _guard = acquire(running, id, RunKind::Candy)?;
            for n in 0..runs {
                let rid = format!("{run_id}.{n}");
                let (_, saved) = get(host, &account_key(id)).await?;
                if saved["results"]
                    .as_array()
                    .is_some_and(|h| h.iter().any(|r| r["run_id"] == rid))
                {
                    continue;
                }
                let (r, _) = execute(host, id, &config, &rid, false).await;
                save_result(host, id, r, None).await?;
            }
            Ok(json!({"completed":true}))
        }
        ("POST", "pelican-run") => {
            let client_key_id = text(&body, "client_key_id")?;
            let model = text(&body, "model")?;
            validate_effort(&body)?;
            let effort = body["effort"].as_str().unwrap();
            let variant_id = body["variant"].as_str().unwrap_or("original");
            let variant =
                pelican::find_variant(variant_id).ok_or_else(|| fault("鹈鹕测试版本无效"))?;
            let id = text(&body, "account_id")?;
            let run_id = text(&body, "run_id")?;
            let a = accounts(host)
                .await?
                .into_iter()
                .find(|a| a["account_id"] == id)
                .ok_or_else(|| fault("账号不存在"))?;
            if a["enabled"] != true {
                return Err(fault("账号已停用，请先打开「启用」开关"));
            }
            let guard = acquire(running, id, RunKind::Pelican)?;
            let (_, saved) = get(host, &pelican_key(id)).await?;
            if let Some(existing) = saved["results"]
                .as_array()
                .and_then(|h| h.iter().find(|r| r["run_id"] == run_id))
            {
                return Ok(json!({"completed": true, "record": existing}));
            }
            if body["async"].as_bool() == Some(true) {
                queue.push(PelicanJob {
                    account_id: id.into(),
                    client_key_id: client_key_id.into(),
                    model: model.into(),
                    effort: effort.into(),
                    variant,
                    run_id: run_id.into(),
                    _guard: guard,
                });
                return Ok(json!({"queued": true, "run_id": run_id}));
            }
            let _guard = guard;
            let (summary, html) =
                execute_pelican(host, id, client_key_id, model, effort, variant, run_id).await;
            save_pelican_result(host, id, summary.clone(), html).await?;
            Ok(json!({"completed": true, "record": summary}))
        }
        ("POST", "pelican-page") => {
            let id = text(&body, "account_id")?;
            let record_id = record_id_text(&body, "record_id")?;
            let (version, value) = get(host, &pelican_page_key(id, record_id)).await?;
            let Some(html) = version.and_then(|_| value["html"].as_str()) else {
                return Err(fault("鹈鹕画面不存在或已被清理"));
            };
            Ok(json!({"html": html}))
        }
        ("POST", "pelican-clear") => {
            let target_id = body["account_id"].as_str().filter(|s| !s.is_empty());
            let eligible = accounts(host).await?;
            let ids: Vec<_> = eligible
                .iter()
                .filter_map(|a| a["account_id"].as_str())
                .filter(|id| target_id.is_none_or(|want| want == *id))
                .collect();
            let _guards = ids
                .iter()
                .map(|id| acquire(running.clone(), id, RunKind::Pelican))
                .collect::<Result<Vec<_>, _>>()?;
            let mut cleared_accounts = 0u64;
            for id in ids {
                let (version, saved) = get(host, &pelican_key(id)).await?;
                if version.is_none() {
                    continue;
                }
                if let Some(list) = saved["results"].as_array() {
                    for r in list {
                        if let Some(rid) = r["id"].as_str() {
                            delete_key(host, &pelican_page_key(id, rid)).await?;
                        }
                    }
                }
                put(host, &pelican_key(id), version, json!({"results": []})).await?;
                cleared_accounts += 1;
            }
            Ok(json!({"cleared": true, "accounts": cleared_accounts}))
        }
        ("POST", "audio-run") => {
            let client_key_id = text(&body, "client_key_id")?;
            let id = text(&body, "account_id")?;
            let run_id = text(&body, "run_id")?;
            let a = accounts(host)
                .await?
                .into_iter()
                .find(|a| a["account_id"] == id)
                .ok_or_else(|| fault("账号不存在"))?;
            if a["enabled"] != true {
                return Err(fault("账号已停用，请先打开「启用」开关"));
            }
            let _guard = acquire(running, id, RunKind::Audio)?;
            let (_, saved) = get(host, &audio_key(id)).await?;
            if let Some(existing) = saved["results"]
                .as_array()
                .and_then(|h| h.iter().find(|r| r["run_id"] == run_id))
            {
                return Ok(json!({"completed": true, "record": existing}));
            }
            // 手动快检只保存本次记录，不覆盖自动巡检判定。
            let (summary, _) = execute_audio(host, id, client_key_id, run_id, false).await;
            save_audio_result(host, id, summary.clone(), None).await?;
            Ok(json!({"completed": true, "record": summary}))
        }
        ("POST", "import") => {
            let available = accounts(host).await?;
            let entries = body["accounts"]
                .as_array()
                .ok_or_else(|| fault("缺少账号历史"))?;
            let mut imported = 0;
            for e in entries {
                let id = text(e, "account_id")?;
                if !available.iter().any(|a| a["account_id"] == id) {
                    return Err(fault("历史账号与新平台不匹配"));
                }
                let _guard = acquire(running.clone(), id, RunKind::Candy)?;
                let (version, mut saved) = get(host, &account_key(id)).await?;
                let records = e["results"]
                    .as_array()
                    .ok_or_else(|| fault("历史结果格式无效"))?;
                merge_history(&mut saved, records);
                if version.is_none() {
                    saved["inspection_enabled"] =
                        json!(e["inspection_enabled"].as_bool().unwrap_or(true));
                    saved["verdict"] = e["verdict"].clone();
                }
                saved["source_account_id"] = e["source_account_id"].clone();
                put(host, &account_key(id), version, saved).await?;
                imported += 1;
            }
            Ok(json!({"imported_accounts":imported}))
        }
        _ => Err(fault("页面接口不存在")),
    }
}

// 手动启停只结束旧计时，不修改参与开关、巡检计划或测试记录。
fn requested_change(body: &Value, account: &Value) -> Result<bool, PluginFault> {
    let enabled = body["enabled"]
        .as_bool()
        .ok_or_else(|| fault("开关值无效"))?;
    if account["enabled"].as_bool() != Some(!enabled)
        || account["updated_at_ms"].as_i64().is_none_or(|t| t <= 0)
        || body["expected_updated_at_ms"] != account["updated_at_ms"]
    {
        return Err(PluginFault::new(
            ErrorCode::Conflict,
            "账号状态已变化，请刷新后重试",
        ));
    }
    Ok(enabled)
}

struct Guard {
    running: Running,
    id: String,
}
impl Drop for Guard {
    fn drop(&mut self) {
        self.running.lock().unwrap().remove(&self.id);
    }
}
fn acquire(running: Running, id: &str, kind: RunKind) -> Result<Guard, PluginFault> {
    let mut map = running.lock().unwrap();
    if let Some(existing) = map.get(id) {
        let label = match existing {
            RunKind::Candy => "糖果测试",
            RunKind::Pelican => "鹈鹕测试",
            RunKind::Audio => "音频快检",
            RunKind::Scheduling => "账号启停",
        };
        return Err(PluginFault::new(
            ErrorCode::Conflict,
            format!("该账号正在进行{label}"),
        ));
    }
    map.insert(id.into(), kind);
    Ok(Guard {
        running: running.clone(),
        id: id.into(),
    })
}

pub fn has_standalone_21(s: &str) -> bool {
    let b = s.as_bytes();
    b.windows(2).enumerate().any(|(i, w)| {
        w == b"21"
            && (i == 0 || !b[i - 1].is_ascii_digit())
            && (i + 2 == b.len() || !b[i + 2].is_ascii_digit())
    })
}

struct ModelOutput {
    answer: String,
    completed: bool,
    input_tokens: Option<Value>,
    output_tokens: Option<Value>,
    reasoning_tokens: Option<Value>,
}

const MODEL_STREAM_READ_BYTES: u32 = 1024 * 1024;
const MAX_MODEL_ANSWER_BYTES: usize = 2 * 1024 * 1024;

async fn close_model_stream(host: &HostClient, stream: String) {
    if let Ok(params) = serde_json::to_value(ModelStreamCloseRequest { stream }) {
        let _ = host.call(MODEL_STREAM_CLOSE, params, Vec::new()).await;
    }
}

async fn read_model_stream(
    host: &HostClient,
    stream_id: &str,
    out: &mut ModelOutput,
) -> Result<(), PluginFault> {
    loop {
        let read_reply = host
            .call(
                MODEL_STREAM_READ,
                serde_json::to_value(ModelStreamReadRequest {
                    stream: stream_id.into(),
                    maximum_bytes: MODEL_STREAM_READ_BYTES,
                })
                .map_err(|_| fault("测试请求编码失败"))?,
                Vec::new(),
            )
            .await
            .map_err(SessionError::into_plugin_fault)?;
        let meta: ModelStreamReadResult =
            serde_json::from_value(read_reply.result).map_err(|_| fault("模型响应格式无效"))?;
        if meta.end {
            return Ok(());
        }
        if !read_reply.payload.is_empty() {
            let batch = ModelEventBatch::decode(&read_reply.payload)
                .map_err(|_| fault("模型响应格式无效"))?;
            for event in batch.events {
                for fact in event.facts {
                    match fact {
                        CanonicalEvent::TextDelta { text, .. } => {
                            if out.answer.len().saturating_add(text.len()) > MAX_MODEL_ANSWER_BYTES
                            {
                                return Err(PluginFault::new(
                                    ErrorCode::Capacity,
                                    "模型输出超过最大缓冲上限",
                                ));
                            }
                            out.answer.push_str(&text);
                        }
                        CanonicalEvent::Usage { usage } => {
                            out.input_tokens = Some(json!(usage.input_tokens));
                            out.output_tokens = Some(json!(usage.output_tokens));
                            out.reasoning_tokens = Some(json!(usage.reasoning_tokens));
                        }
                        CanonicalEvent::Completed { .. } => out.completed = true,
                        _ => {}
                    }
                }
            }
        }
    }
}

/// 每次单次检测生成独立随机 UUIDv4 作为 `prompt_cache_key`，
/// 避免 CPR 回退到 `content-preference` 将不同账号或历史检测绑死在同一会话亲和键上。
fn fresh_prompt_cache_key() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    use std::io::Read;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(1);
    let mut b = [0u8; 16];
    let filled = std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut b))
        .is_ok();
    if !filled {
        let mut h1 = RandomState::new().build_hasher();
        h1.write_u64(SEQ.fetch_add(1, Ordering::Relaxed));
        h1.write_i64(Utc::now().timestamp_nanos_opt().unwrap_or_default());
        let mut h2 = RandomState::new().build_hasher();
        h2.write_u64(SEQ.fetch_add(1, Ordering::Relaxed));
        h2.write_u32(std::process::id());
        b[..8].copy_from_slice(&h1.finish().to_le_bytes());
        b[8..].copy_from_slice(&h2.finish().to_le_bytes());
    }
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0],
        b[1],
        b[2],
        b[3],
        b[4],
        b[5],
        b[6],
        b[7],
        b[8],
        b[9],
        b[10],
        b[11],
        b[12],
        b[13],
        b[14],
        b[15]
    )
}

// 只在 CPR 确认还没发往上游，且明确是短暂的排队或容量问题时补一次。
// 不重放超时、响应中断、权限拒绝、额度不足或发送状态不明的请求。
fn temporary_admission_failure(e: &PluginFault) -> bool {
    let Some(details) = e.details.as_ref() else {
        return false;
    };
    e.send_state == gateway_plugin_sdk::SendState::NotSent
        && e.code == ErrorCode::Capacity
        && e.http_status.is_none()
        && e.response.is_none()
        && !is_session_restriction_fault(e)
        && details["retry_after_ms"].as_u64().unwrap_or(0) <= 5000
        && matches!(
            details["kind"].as_str(),
            Some(
                "account_capacity_unavailable"
                    | "middleware_capacity_unavailable"
                    | "concurrency_queue_full"
                    | "concurrency_queue_timeout"
                    | "key_concurrency_limited"
                    | "no_available_provider"
            )
        )
}

struct ModelFailure {
    message: &'static str,
    retryable: bool,
}

async fn call_model(
    host: &HostClient,
    id: &str,
    client_key_id: &str,
    model: &str,
    effort: &str,
    prompt: &str,
) -> Result<ModelOutput, ModelFailure> {
    let request = ModelExecuteRequest {
        client_key_id: Some(client_key_id.into()),
        model: model.into(),
        protocol: "openai".into(),
        operation: ModelOperation::Generate,
        provider: Some("openai".into()),
        account_id: Some(id.into()),
        previous_response_id: None,
    };
    let prompt_cache_key = fresh_prompt_cache_key();
    let body = json!({
        "model": model,
        "input": [{"role": "user", "content": [{"type": "input_text", "text": prompt}]}],
        "prompt_cache_key": prompt_cache_key,
        "reasoning": {"effort": effort},
        "stream": true,
        "store": false
    });
    let mut open_stream: Option<String> = None;
    let execution = async {
        let reply = host
            .call(
                MODEL_EXECUTE_STREAM,
                serde_json::to_value(request).map_err(|_| fault("测试请求编码失败"))?,
                serde_json::to_vec(&body).map_err(|_| fault("测试请求编码失败"))?,
            )
            .await
            .map_err(SessionError::into_plugin_fault)?;
        let opened: ModelStreamResult =
            serde_json::from_value(reply.result).map_err(|_| fault("模型响应格式无效"))?;
        open_stream = Some(opened.stream.clone());
        let mut out = ModelOutput {
            answer: String::new(),
            completed: false,
            input_tokens: None,
            output_tokens: None,
            reasoning_tokens: None,
        };
        read_model_stream(host, &opened.stream, &mut out).await?;
        open_stream = None;
        Ok::<ModelOutput, PluginFault>(out)
    };
    let outcome = tokio::time::timeout(std::time::Duration::from_secs(600), execution).await;
    let never_opened = open_stream.is_none();
    if let Some(stream_id) = open_stream {
        close_model_stream(host, stream_id).await;
    }
    match outcome {
        Ok(Ok(out)) => Ok(out),
        Ok(Err(e)) => Err(ModelFailure {
            message: safe_fault_error(&e),
            retryable: never_opened && temporary_admission_failure(&e),
        }),
        Err(_) => Err(ModelFailure {
            message: "测试超时",
            retryable: false,
        }),
    }
}

async fn execute(
    host: &HostClient,
    id: &str,
    config: &Value,
    run_id: &str,
    inspection: bool,
) -> (Value, bool) {
    let mut retryable = false;
    let started = Instant::now();
    let mut result = json!({"run_id":run_id,"time":Utc::now().to_rfc3339(),"model":config["model"],"effort":config["effort"],"ok":false,"status":"failed","attempts":1,"inspection":inspection});
    match call_model(
        host,
        id,
        config["client_key_id"].as_str().unwrap_or(""),
        config["model"].as_str().unwrap_or(""),
        config["effort"].as_str().unwrap_or(""),
        PROMPT,
    )
    .await
    {
        Ok(out) => {
            if let Some(v) = out.input_tokens {
                result["input_tokens"] = v;
            }
            if let Some(v) = out.output_tokens {
                result["output_tokens"] = v;
            }
            if let Some(v) = out.reasoning_tokens {
                result["reasoning_tokens"] = v;
            }
            if out.completed && !out.answer.trim().is_empty() {
                result["status"] = json!("completed");
                result["ok"] = json!(has_standalone_21(&out.answer));
                result["answer"] = json!(out.answer.chars().take(4000).collect::<String>());
            } else {
                result["error"] = json!("模型未返回完整回答");
            }
        }
        Err(failure) => {
            result["error"] = json!(failure.message);
            retryable = failure.retryable;
        }
    }
    result["duration_ms"] = json!(started.elapsed().as_millis() as u64);
    (result, retryable)
}

async fn execute_pelican(
    host: &HostClient,
    id: &str,
    client_key_id: &str,
    model: &str,
    effort: &str,
    variant: &pelican::PelicanVariant,
    run_id: &str,
) -> (Value, Option<String>) {
    let started = Instant::now();
    let now = Utc::now();
    let record_id = now
        .timestamp_nanos_opt()
        .unwrap_or_else(|| now.timestamp_millis() * 1_000_000)
        .to_string();
    let mut result = json!({
        "id": record_id,
        "run_id": run_id,
        "time": now.to_rfc3339(),
        "model": model,
        "effort": effort,
        "variant": variant.id,
        "status": "failed",
        "attempts": 1
    });
    let mut html = None;
    match call_model(host, id, client_key_id, model, effort, variant.prompt).await {
        Ok(out) => {
            if let Some(v) = out.input_tokens {
                result["input_tokens"] = v;
            }
            if let Some(v) = out.output_tokens {
                result["output_tokens"] = v;
            }
            if let Some(v) = out.reasoning_tokens {
                result["reasoning_tokens"] = v;
            }
            if out.completed && !out.answer.trim().is_empty() {
                match variant.page(&out.answer) {
                    Ok(page) => {
                        result["status"] = json!("completed");
                        html = Some(page);
                    }
                    Err(msg) => {
                        result["error"] = json!(msg);
                    }
                }
            } else {
                result["error"] = json!("模型未返回完整回答");
            }
        }
        Err(failure) => {
            result["error"] = json!(failure.message);
        }
    }
    result["duration_ms"] = json!(started.elapsed().as_millis() as u64);
    (result, html)
}

struct AudioOutput {
    request_id: String,
    completed: bool,
    input_tokens: Option<Value>,
    output_tokens: Option<Value>,
    reasoning_tokens: Option<Value>,
}

async fn read_audio_stream(
    host: &HostClient,
    stream_id: &str,
    parser: &mut audio::AudioStreamParser,
) -> Result<(), PluginFault> {
    loop {
        let read_reply = host
            .call(
                MODEL_STREAM_READ,
                serde_json::to_value(ModelStreamReadRequest {
                    stream: stream_id.into(),
                    maximum_bytes: MODEL_STREAM_READ_BYTES,
                })
                .map_err(|_| fault("音频快检请求编码失败"))?,
                Vec::new(),
            )
            .await
            .map_err(SessionError::into_plugin_fault)?;
        let meta: ModelStreamReadResult =
            serde_json::from_value(read_reply.result).map_err(|_| fault("模型响应格式无效"))?;
        if !read_reply.payload.is_empty() {
            let batch = ModelEventBatch::decode(&read_reply.payload)
                .map_err(|_| fault("模型响应格式无效"))?;
            for event in batch.events {
                for fact in event.facts {
                    if let CanonicalEvent::Usage { usage } = fact {
                        parser.input_tokens = Some(json!(usage.input_tokens));
                        parser.output_tokens = Some(json!(usage.output_tokens));
                        parser.reasoning_tokens = Some(json!(usage.reasoning_tokens));
                    }
                }
                if let Some(w) = event.wire {
                    if w.protocol != "openai" {
                        return Err(fault("模型协议无效"));
                    }
                    if !parser.completed {
                        parser.wire(w.payload)?;
                    }
                }
            }
        }
        if meta.end {
            return Ok(());
        }
    }
}

async fn call_audio_model(
    host: &HostClient,
    id: &str,
    client_key_id: &str,
) -> Result<AudioOutput, Result<PluginFault, &'static str>> {
    let request = ModelExecuteRequest {
        client_key_id: Some(client_key_id.into()),
        model: audio::MODEL.into(),
        protocol: "openai".into(),
        operation: ModelOperation::Generate,
        provider: Some("openai".into()),
        account_id: Some(id.into()),
        previous_response_id: None,
    };
    let prompt_cache_key = fresh_prompt_cache_key();
    let body = audio::request_body(&prompt_cache_key);
    let mut open_stream: Option<String> = None;
    let execution = async {
        let reply = host
            .call(
                MODEL_EXECUTE_STREAM,
                serde_json::to_value(request).map_err(|_| fault("音频快检请求编码失败"))?,
                serde_json::to_vec(&body).map_err(|_| fault("音频快检请求编码失败"))?,
            )
            .await
            .map_err(SessionError::into_plugin_fault)?;
        let opened: ModelStreamResult =
            serde_json::from_value(reply.result).map_err(|_| fault("模型响应格式无效"))?;
        open_stream = Some(opened.stream.clone());
        let mut parser = audio::AudioStreamParser::default();
        read_audio_stream(host, &opened.stream, &mut parser).await?;
        open_stream = None;
        Ok::<AudioOutput, PluginFault>(AudioOutput {
            request_id: opened.request_id,
            completed: parser.completed,
            input_tokens: parser.input_tokens,
            output_tokens: parser.output_tokens,
            reasoning_tokens: parser.reasoning_tokens,
        })
    };
    let outcome = tokio::time::timeout(Duration::from_secs(120), execution).await;
    if let Some(stream_id) = open_stream {
        close_model_stream(host, stream_id).await;
    }
    match outcome {
        Ok(Ok(out)) => Ok(out),
        Ok(Err(e)) => Err(Ok(e)),
        Err(_) => Err(Err("测试超时")),
    }
}

async fn execute_audio(
    host: &HostClient,
    id: &str,
    client_key_id: &str,
    run_id: &str,
    inspection: bool,
) -> (Value, Option<&'static str>) {
    let started = Instant::now();
    let mut result = json!({
        "run_id": run_id,
        "time": Utc::now().to_rfc3339(),
        "model": audio::MODEL,
        "effort": audio::EFFORT,
        "sample_id": audio::SAMPLE_ID,
        "status": "failed",
        "ok": false,
        "audio_result": "inconclusive",
        "inspection": inspection
    });
    let mut verdict: Option<&'static str> = None;
    match call_audio_model(host, id, client_key_id).await {
        Ok(out) => {
            if !out.request_id.is_empty() {
                result["request_id"] = json!(out.request_id);
            }
            if let Some(v) = out.input_tokens {
                result["input_tokens"] = v;
            }
            if let Some(v) = out.output_tokens {
                result["output_tokens"] = v;
            }
            if let Some(v) = out.reasoning_tokens {
                result["reasoning_tokens"] = v;
            }
            if out.completed {
                result["status"] = json!("completed");
                result["ok"] = json!(true);
                result["audio_result"] = json!("accepted");
                result["message"] = json!("音频已接受");
                verdict = Some("normal");
            } else {
                result["error"] = json!("音频快检无法判断，未获得完整的能力判定依据");
            }
        }
        Err(Ok(e)) => {
            if audio::is_unsupported_fault(&e) {
                result["status"] = json!("completed");
                result["ok"] = json!(false);
                result["audio_result"] = json!("unsupported");
                result["message"] = json!("上游明确拒绝音频输入（400 · invalid_value · input）");
                verdict = Some("degraded");
            } else {
                result["error"] = json!(safe_fault_error(&e));
            }
        }
        Err(Err(msg)) => {
            result["error"] = json!(msg);
        }
    }
    result["duration_ms"] = json!(started.elapsed().as_millis() as u64);
    (result, verdict)
}

async fn save_audio_result(
    host: &HostClient,
    id: &str,
    summary: Value,
    verdict: Option<&str>,
) -> Result<(), PluginFault> {
    let mut saved_audio = false;
    for _ in 0..5 {
        let (v, mut saved) = get(host, &audio_key(id)).await?;
        merge_history(&mut saved, std::slice::from_ref(&summary));
        match put(host, &audio_key(id), v, saved).await {
            Ok(_) => {
                saved_audio = true;
                break;
            }
            Err(e) if e.code == ErrorCode::Conflict => continue,
            Err(e) => return Err(e),
        }
    }
    if !saved_audio {
        return Err(PluginFault::new(
            ErrorCode::Conflict,
            "音频快检结果保存冲突，请刷新查看记录",
        ));
    }
    if let Some(verdict) = verdict {
        for _ in 0..5 {
            let (v, mut saved) = get(host, &account_key(id)).await?;
            saved["verdict"] = json!(verdict);
            match put(host, &account_key(id), v, saved).await {
                Ok(_) => return Ok(()),
                Err(e) if e.code == ErrorCode::Conflict => continue,
                Err(e) => return Err(e),
            }
        }
        return Err(PluginFault::new(
            ErrorCode::Conflict,
            "账号状态保存冲突，请刷新查看记录",
        ));
    }
    Ok(())
}

fn is_session_restriction_fault(fault: &PluginFault) -> bool {
    let msg = fault.message.to_ascii_lowercase();
    if msg.contains("session restrictions") || msg.contains("migration is disabled") {
        return true;
    }
    fault
        .details
        .as_ref()
        .map(|d| d.to_string().to_ascii_lowercase())
        .is_some_and(|s| s.contains("session restrictions") || s.contains("migration is disabled"))
}

fn safe_fault_error(fault: &PluginFault) -> &'static str {
    if is_session_restriction_fault(fault) {
        return "网关会话绑定限制阻止了本次选号（原会话绑定账号不可用且禁止迁移）";
    }
    match fault.details.as_ref().and_then(|v| v["kind"].as_str()) {
        Some("key_concurrency_limited") => "客户端 Key 并发已满",
        Some(
            "account_capacity_unavailable"
            | "middleware_capacity_unavailable"
            | "concurrency_queue_full"
            | "concurrency_queue_timeout",
        ) => "网关或账号暂时没有空闲并发名额",
        Some("no_available_provider") => "网关暂时无法调度该账号",
        Some("quota_exhausted" | "account_pool_quota_exhausted") => "网关报告账号或账号池额度耗尽",
        Some("policy_denied") => "网关策略拒绝请求，请核对巡检 Key 的分组和模型权限",
        _ => safe_error(fault.code),
    }
}

fn safe_error(code: ErrorCode) -> &'static str {
    match code {
        ErrorCode::Conflict => "账号或配置已变更",
        ErrorCode::Rejected => "账号、Key 或额度不允许本次测试",
        ErrorCode::InvalidInput | ErrorCode::Unsupported => {
            "请求参数或网关约束不受支持，请检查模型、推理强度或网关请求日志"
        }
        ErrorCode::Capacity => "账号并发或限流额度不足，请稍后重试",
        ErrorCode::Timeout => "模型响应超时",
        _ => "模型请求未完成，可在请求记录中查看原因",
    }
}

async fn save_result(
    host: &HostClient,
    id: &str,
    result: Value,
    verdict: Option<&str>,
) -> Result<(), PluginFault> {
    // CAS 冲突只重试状态合并，绝不重复模型请求
    for _ in 0..5 {
        let (v, mut saved) = get(host, &account_key(id)).await?;
        merge_history(&mut saved, std::slice::from_ref(&result));
        if let Some(v) = verdict {
            saved["verdict"] = json!(v);
        }
        match put(host, &account_key(id), v, saved).await {
            Ok(_) => return Ok(()),
            Err(e) if e.code == ErrorCode::Conflict => continue,
            Err(e) => return Err(e),
        }
    }
    Err(PluginFault::new(
        ErrorCode::Conflict,
        "结果保存冲突，请刷新查看记录",
    ))
}

async fn save_pelican_result(
    host: &HostClient,
    id: &str,
    summary: Value,
    html: Option<String>,
) -> Result<(), PluginFault> {
    if let (Some(record_id), Some(page)) = (summary["id"].as_str(), html) {
        let page_key = pelican_page_key(id, record_id);
        let (v, _) = get(host, &page_key).await?;
        put(host, &page_key, v, json!({ "html": page })).await?;
    }
    for _ in 0..5 {
        let (v, mut saved) = get(host, &pelican_key(id)).await?;
        let pruned = merge_pelican_history(&mut saved, std::slice::from_ref(&summary));
        match put(host, &pelican_key(id), v, saved).await {
            Ok(_) => {
                for dropped_id in pruned {
                    delete_key(host, &pelican_page_key(id, &dropped_id)).await?;
                }
                return Ok(());
            }
            Err(e) if e.code == ErrorCode::Conflict => continue,
            Err(e) => return Err(e),
        }
    }
    Err(PluginFault::new(
        ErrorCode::Conflict,
        "结果保存冲突，请刷新查看记录",
    ))
}

pub async fn reconcile(
    host: HostClient,
    cancellation: CallCancellation,
    running: Running,
    queue: Arc<PelicanQueue>,
) -> Result<(), PluginFault> {
    let started = tokio::time::Instant::now();
    let mut pelican_tasks: tokio::task::JoinSet<()> = tokio::task::JoinSet::new();
    let mut first = tokio::task::JoinSet::new();
    let mut regular = tokio::task::JoinSet::new();
    let mut scans = tokio::task::JoinSet::new();
    let mut timers = inspection::Timers::new();
    let mut next_scan = started;
    let mut renew = false;

    let can_accept_work = |started: tokio::time::Instant, host: &HostClient| -> bool {
        if started.elapsed() >= RECONCILE_MAX_RESIDENT {
            return false;
        }
        host.remaining_budget()
            .is_none_or(|rem| rem >= PELICAN_ACCEPT_MIN_BUDGET)
    };

    loop {
        if cancellation.is_cancelled() {
            pelican_tasks.abort_all();
            scans.abort_all();
            first.abort_all();
            regular.abort_all();
            while scans.join_next().await.is_some() {}
            while first.join_next().await.is_some() {}
            while regular.join_next().await.is_some() {}
            while pelican_tasks.join_next().await.is_some() {}
            return Ok(());
        }

        let accepting = !renew && can_accept_work(started, &host);

        if accepting {
            while pelican_tasks.len() < MAX_CONCURRENT_PELICANS
                && pelican_tasks.len() + first.len() + regular.len() < inspection::CAPACITY
            {
                let Some(job) = queue.pop() else {
                    break;
                };
                let task_host = host.clone();
                pelican_tasks.spawn(async move {
                    let _guard = job._guard;
                    let (summary, html) = execute_pelican(
                        &task_host,
                        &job.account_id,
                        &job.client_key_id,
                        &job.model,
                        &job.effort,
                        job.variant,
                        &job.run_id,
                    )
                    .await;
                    let _ = save_pelican_result(&task_host, &job.account_id, summary, html).await;
                });
            }
        }

        let available = inspection::CAPACITY - pelican_tasks.len() - first.len() - regular.len();
        if accepting
            && available > 0
            && scans.is_empty()
            && tokio::time::Instant::now() >= next_scan
        {
            scans.spawn(inspection::scan(
                host.clone(),
                running.clone(),
                std::mem::take(&mut timers),
            ));
        }
        if !accepting
            && pelican_tasks.is_empty()
            && first.is_empty()
            && regular.is_empty()
            && scans.is_empty()
        {
            return Ok(());
        }
        let wait_until = if !accepting {
            tokio::time::Instant::now() + Duration::from_secs(60)
        } else if available == 0 || !scans.is_empty() {
            started + RECONCILE_MAX_RESIDENT
        } else {
            next_scan.min(started + RECONCILE_MAX_RESIDENT)
        };
        tokio::select! {
            biased;
            () = cancellation.cancelled() => {}
            Some(_) = pelican_tasks.join_next() => {}
            Some(_) = first.join_next() => {}
            Some(_) = regular.join_next() => {}
            Some(scan) = scans.join_next() => {
                next_scan = tokio::time::Instant::now() + inspection::POLL;
                let Ok(Ok(mut batch)) = scan else { continue };
                if !can_accept_work(started, &host) { continue; }
                renew = batch.renew;
                next_scan = batch.next;
                timers = std::mem::take(&mut batch.timers);
                let config = std::mem::take(&mut batch.config);
                let kind = inspection::kind(&config);
                for (initial, job) in batch.take_jobs(available, regular.len()) {
                    let id = job.account["account_id"].as_str().unwrap();
                    let Ok(guard) = acquire(running.clone(), id, kind) else { continue };
                    let tasks = if initial { &mut first } else { &mut regular };
                    let task_host = host.clone();
                    let config = config.clone();
                    tasks.spawn(async move {
                        let _guard = guard;
                        let trigger = if initial { Trigger::First } else { Trigger::Scheduled };
                        run_inspection(&task_host, job, config, trigger).await
                    });
                }
            }
            () = queue.notified(), if accepting && available > 0 && pelican_tasks.len() < MAX_CONCURRENT_PELICANS => {}
            () = tokio::time::sleep_until(wait_until) => {}
        }
    }
}

fn in_scope(account: &Value, config: &Value) -> bool {
    account["provider_id"] == "openai" && account["enabled"] == true && in_group(account, config)
}

fn needs_confirmation(current: &Value, next: &Value) -> bool {
    next["sign_out_on_degraded"] == true && current["sign_out_on_degraded"] != true
}

fn should_disable(config: &Value, verdict: Option<&str>, trigger: Trigger) -> bool {
    (trigger.manual() || config["enabled"] == true)
        && config["disable_on_degraded"] == true
        && matches!(config["inspection_mode"].as_str(), Some("candy" | "audio"))
        && verdict == Some("degraded")
}

async fn still_current(
    host: &HostClient,
    id: &str,
    account: &Value,
    config: &Value,
    enabled: bool,
    trigger: Trigger,
) -> Result<(), SkipReason> {
    let check = || async {
        let current = accounts(host).await.map_err(|_| SkipReason::ReadFailed)?;
        let target = current
            .iter()
            .find(|a| a["account_id"] == id)
            .ok_or(SkipReason::AccountMissing)?;
        // 手动巡检不限制自动分组，仍必须复核账号身份和实际启停状态。
        let all_groups = json!({"group_id":""});
        let scope = if trigger.manual() {
            &all_groups
        } else {
            config
        };
        check_target(target, account, scope, enabled)?;

        let (_, stored) = get(host, "settings")
            .await
            .map_err(|_| SkipReason::ReadFailed)?;
        // 只比较生效的配置。原样保存也会增加版本，真正改动仍须中止。
        if settings(stored) != *config {
            return Err(SkipReason::SettingsChanged);
        }
        let (revision, state) = get(host, &account_key(id))
            .await
            .map_err(|_| SkipReason::ReadFailed)?;
        if revision.is_none() || (!trigger.manual() && state["inspection_enabled"] == false) {
            return Err(SkipReason::InspectionOff);
        }
        Ok(())
    };
    // 仅对读取失败完整重读一次。拒绝、换绑和任何有副作用的操作都不重试。
    match check().await {
        Err(SkipReason::ReadFailed) => {
            tokio::time::sleep(Duration::from_millis(200)).await;
            check().await
        }
        result => result,
    }
}

fn device_action(
    config: &Value,
    account: &Value,
    outcome: &scheduling::Outcome,
) -> Option<devices::Outcome> {
    if config["sign_out_on_degraded"] != true || config["disable_on_degraded"] != true {
        return None;
    }
    if *outcome != scheduling::Outcome::Disabled {
        return Some(devices::Outcome::Skipped);
    }
    if account["provider_id"] != "openai" || account["authentication_kind"] != "oauth" {
        return Some(devices::Outcome::Unsupported);
    }
    // 在发出请求之前保存保守状态，中断后不补发登出。
    Some(devices::Outcome::Pending)
}

async fn save_inspection(
    host: &HostClient,
    id: &str,
    cadence: cadence::Cadence,
    finished_at: i64,
    action: Option<&Value>,
) -> Result<(), PluginFault> {
    for _ in 0..5 {
        let (v, mut saved) = get(host, &account_key(id)).await?;
        cadence.schedule(&mut saved, id, finished_at);
        if let Some(action) = action {
            saved["last_disable"] = action.clone();
        }
        match put(host, &account_key(id), v, saved).await {
            Ok(_) => return Ok(()),
            Err(e) if e.code == ErrorCode::Conflict => continue,
            Err(e) => return Err(e),
        }
    }
    Err(PluginFault::new(
        ErrorCode::Conflict,
        "巡检状态保存冲突，请刷新查看账号状态",
    ))
}

// 为手动启停前的记录标明结束时间，防止以后单独停用又显示上次的计时。
async fn close_disable_timer(host: &HostClient, id: &str) -> Result<(), PluginFault> {
    let key = account_key(id);
    let ended_at = Utc::now().to_rfc3339();
    let mut original = None;
    for _ in 0..5 {
        let (v, mut saved) = get(host, &key).await?;
        let record = &saved["last_disable"];
        if record["outcome"] != "disabled"
            || record["sign_out"] != "requested"
            || !record["ended_at"].is_null()
            || original.get_or_insert_with(|| record.clone()) != record
        {
            return Ok(());
        }
        saved["last_disable"]["ended_at"] = json!(ended_at);
        match put(host, &key, v, saved).await {
            Ok(_) => return Ok(()),
            Err(e) if e.code == ErrorCode::Conflict => continue,
            Err(e) => return Err(e),
        }
    }
    Err(PluginFault::new(ErrorCode::Conflict, "计时记录保存冲突"))
}

fn device_record(
    action: &Value,
    outcome: Result<devices::Outcome, SkipReason>,
    now: chrono::DateTime<Utc>,
) -> Value {
    let mut record = action.clone();
    match outcome {
        Ok(status) => {
            record["sign_out"] = json!(status);
            if status == devices::Outcome::Requested && action["outcome"] == "disabled" {
                record["sign_out_requested_at"] = json!(now.to_rfc3339());
            }
        }
        Err(reason) => {
            record["sign_out"] = json!(devices::Outcome::Skipped);
            record["skip_reason"] = json!(reason);
        }
    }
    record
}

async fn save_device_outcome(
    host: &HostClient,
    id: &str,
    action: &Value,
    outcome: Result<devices::Outcome, SkipReason>,
) -> Result<(), PluginFault> {
    // 以宿主确认受理的时刻为准，重试合并记录不应重置计时。
    let record = device_record(action, outcome, Utc::now());
    for _ in 0..5 {
        let (v, mut saved) = get(host, &account_key(id)).await?;
        if saved["last_disable"] != *action {
            return Ok(());
        }
        saved["last_disable"] = record.clone();
        match put(host, &account_key(id), v, saved).await {
            Ok(_) => return Ok(()),
            Err(e) if e.code == ErrorCode::Conflict => continue,
            Err(e) => return Err(e),
        }
    }
    Err(PluginFault::new(ErrorCode::Conflict, "登出结果保存冲突"))
}

async fn run_inspection(
    host: &HostClient,
    job: inspection::Candidate,
    config: Value,
    trigger: Trigger,
) -> Result<Value, PluginFault> {
    let inspection::Candidate {
        account: a,
        revision,
        mut saved,
    } = job;
    let id = a["account_id"].as_str().unwrap();
    let cadence = cadence::Cadence::for_account(&a, &config);
    let mode = config["inspection_mode"].as_str().unwrap_or("candy");
    // 发请求前用当前账号的版本占位。并发冲突或写入失败时，本轮不发请求。
    // 重启或宿主取消任务也不能让同一账号马上再开一轮。
    if settings(get(host, "settings").await?.1) != config || !trigger.allowed_now(&config).await {
        return Err(PluginFault::new(
            ErrorCode::Conflict,
            "巡检设置或时段已变化",
        ));
    }
    cadence.schedule(&mut saved, id, Utc::now().timestamp_millis());
    put(host, &account_key(id), revision, saved).await?;
    // 只处理本轮已保存的判定，普通测试和旧记录不触发停用。
    let mut generated = false;
    let round_verdict = match mode {
        "audio" => {
            let run_id = format!("inspection.audio.{}", Utc::now().timestamp_millis());
            let (mut summary, verdict) = execute_audio(
                host,
                id,
                config["client_key_id"].as_str().unwrap_or(""),
                &run_id,
                true,
            )
            .await;
            summary["manual_inspection"] = json!(trigger.manual());
            save_audio_result(host, id, summary, verdict).await?;
            verdict
        }
        "pelican" => {
            let variant_id = config["pelican_variant"].as_str().unwrap_or("original");
            let variant =
                pelican::find_variant(variant_id).unwrap_or(&pelican::PELICAN_VARIANTS[0]);
            let run_id = format!("inspection.pelican.{}", Utc::now().timestamp_millis());
            let (mut summary, html) = execute_pelican(
                host,
                id,
                config["client_key_id"].as_str().unwrap_or(""),
                config["model"].as_str().unwrap_or(""),
                config["effort"].as_str().unwrap_or("low"),
                variant,
                &run_id,
            )
            .await;
            summary["inspection"] = json!(true);
            summary["manual_inspection"] = json!(trigger.manual());
            generated = summary["status"] == "completed";
            save_pelican_result(host, id, summary, html).await?;
            None
        }
        _ => {
            let max = config["max_tests_per_account"].as_u64().unwrap_or(3);
            let mut verdict = None;
            for n in 0..max {
                let (_, current) = get(host, "settings").await?;
                if settings(current) != config || !trigger.allowed_now(&config).await {
                    // 设置或开放时段在重试期间变化，仍要从本轮结束时计时。
                    break;
                }
                let (mut r, retryable) = execute(
                    host,
                    id,
                    &config,
                    &format!("inspection.{}.{}", Utc::now().timestamp_millis(), n),
                    true,
                )
                .await;
                if trigger == Trigger::First && n == 0 && retryable {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    if still_current(host, id, &a, &config, true, trigger)
                        .await
                        .is_ok()
                        && trigger.allowed_now(&config).await
                    {
                        let run_id = format!("inspection.{}.retry", Utc::now().timestamp_millis());
                        let (mut retry, _) = execute(host, id, &config, &run_id, true).await;
                        retry["attempts"] = json!(2);
                        retry["admission_error"] = r["error"].take();
                        r = retry;
                    }
                }
                r["manual_inspection"] = json!(trigger.manual());
                let pass = r["status"] == "completed" && r["ok"] == true;
                let graded = r["status"] == "completed";
                if pass {
                    verdict = Some("normal");
                } else if graded && n + 1 == max {
                    verdict = Some("degraded");
                }
                save_result(host, id, r, verdict).await?;
                if pass || !graded {
                    break;
                }
            }
            verdict
        }
    };
    let finished_at = Utc::now().timestamp_millis();
    let mut reply = json!({"verdict":round_verdict, "generated":generated, "mode":mode});
    if !should_disable(&config, round_verdict, trigger) {
        save_inspection(host, id, cadence, finished_at, None).await?;
        return Ok(reply);
    }
    // 所有账号操作均在 CAS 重试循环以外，仅处理当前已落库的判定。
    let review = still_current(host, id, &a, &config, true, trigger).await;
    let outcome = match review {
        Ok(()) => scheduling::set_enabled(host, id, false).await,
        Err(_) => scheduling::Outcome::Skipped,
    };
    let sign_out = device_action(&config, &a, &outcome);
    let mut action = json!({"time": Utc::now().to_rfc3339(), "outcome": outcome, "mode": mode});
    if let Err(reason) = review {
        action["skip_reason"] = json!(reason);
    }
    if let Some(status) = sign_out {
        action["sign_out"] = json!(status);
    }
    save_inspection(host, id, cadence, finished_at, Some(&action)).await?;
    if sign_out == Some(devices::Outcome::Pending) {
        let result = devices::sign_out_all(
            host,
            id,
            still_current(host, id, &a, &config, false, trigger),
        )
        .await;
        save_device_outcome(host, id, &action, result).await?;
    }
    reply["action"] = if sign_out == Some(devices::Outcome::Pending) && trigger.manual() {
        get(host, &account_key(id)).await?.1["last_disable"].clone()
    } else {
        action
    };
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn device_timer_requires_a_confirmed_disable_and_sign_out_acknowledgement() {
        use devices::Outcome::*;
        let time = "2026-12-30T09:15:00+00:00";
        let now = "2026-12-30T09:15:13+00:00"
            .parse::<chrono::DateTime<Utc>>()
            .unwrap();
        for mode in ["candy", "audio"] {
            let action = json!({"time":time,"outcome":"disabled","mode":mode,"sign_out":"pending"});
            let saved = device_record(&action, Ok(Requested), now);
            assert_eq!(saved["sign_out_requested_at"], now.to_rfc3339());
            assert_eq!(saved["time"], time);
            assert_eq!(saved["sign_out"], "requested");
            for outcome in [
                Ok(Pending),
                Ok(Skipped),
                Ok(Unsupported),
                Ok(ListFailed),
                Ok(Reauthorize),
                Ok(Rejected),
                Ok(Unconfirmed),
                Err(SkipReason::IdentityChanged),
            ] {
                assert!(
                    device_record(&action, outcome, now)
                        .get("sign_out_requested_at")
                        .is_none()
                );
            }
            let failed = json!({"time":time,"outcome":"unconfirmed","mode":mode});
            assert!(
                device_record(&failed, Ok(Requested), now)
                    .get("sign_out_requested_at")
                    .is_none()
            );
        }
    }

    #[test]
    fn admission_retry_requires_explicit_unsent_capacity_and_no_longer_backoff() {
        let mut e = PluginFault::new(ErrorCode::Capacity, "busy");
        assert!(!temporary_admission_failure(&e));
        e.details = Some(json!({"kind":"quota_exhausted"}));
        assert!(!temporary_admission_failure(&e));
        e.details = Some(json!({"kind":"key_concurrency_limited","retry_after_ms":6000}));
        assert!(!temporary_admission_failure(&e));
        e.details = Some(json!({"kind":"key_concurrency_limited","retry_after_ms":5000}));
        assert!(temporary_admission_failure(&e));
        for state in [
            gateway_plugin_sdk::SendState::Sent,
            gateway_plugin_sdk::SendState::Ambiguous,
        ] {
            e.send_state = state;
            assert!(!temporary_admission_failure(&e));
        }
    }

    #[test]
    fn manual_round_only_bypasses_automatic_timing_and_participation() {
        let mut config = settings(json!({"enabled":false}));
        assert!(should_disable(&config, Some("degraded"), Trigger::Manual));
        assert!(!should_disable(&config, None, Trigger::Manual));
        assert!(!should_disable(&config, Some("normal"), Trigger::Manual));
        config["disable_on_degraded"] = json!(false);
        assert!(!should_disable(&config, Some("degraded"), Trigger::Manual));
    }

    #[test]
    fn scheduling_requires_a_fresh_account_and_an_explicit_change() {
        for enabled in [false, true] {
            let account = json!({"enabled":!enabled,"updated_at_ms":9});
            let mut body = json!({"enabled":enabled,"expected_updated_at_ms":9});
            assert_eq!(requested_change(&body, &account).unwrap(), enabled);
            body["expected_updated_at_ms"] = json!(8);
            assert!(requested_change(&body, &account).is_err());
            body["expected_updated_at_ms"] = json!(9);
            body["enabled"] = json!(!enabled);
            assert!(requested_change(&body, &account).is_err());
            body["enabled"] = json!("false");
            assert!(requested_change(&body, &account).is_err());
        }
    }

    #[test]
    fn upgraded_installations_never_opt_in_implicitly() {
        let legacy = settings(json!({"enabled":true, "client_key_id":"key"}));
        assert_eq!(legacy["sign_out_on_degraded"], false);
        let mut next = legacy.clone();
        next["sign_out_on_degraded"] = json!(true);
        assert!(needs_confirmation(&legacy, &next));
        assert!(!needs_confirmation(&next, &next));
        assert!(!needs_confirmation(&next, &legacy));
        assert!(validate_settings(&next).is_ok());
        next["disable_on_degraded"] = json!(false);
        assert!(validate_settings(&next).is_err());
    }

    #[test]
    fn only_opted_in_successful_oauth_disables_can_sign_out() {
        use scheduling::Outcome::*;
        let mut config = settings(json!({"enabled":true}));
        let mut a = json!({"provider_id":"openai","authentication_kind":"oauth"});
        assert_eq!(device_action(&config, &a, &Disabled), None);
        config["sign_out_on_degraded"] = json!(true);
        for failed in [Skipped, Rejected, Unconfirmed, Enabled] {
            assert_eq!(
                device_action(&config, &a, &failed),
                Some(devices::Outcome::Skipped)
            );
        }
        assert_eq!(
            device_action(&config, &a, &Disabled),
            Some(devices::Outcome::Pending)
        );
        a["authentication_kind"] = json!("api_key");
        assert_eq!(
            device_action(&config, &a, &Disabled),
            Some(devices::Outcome::Unsupported)
        );
    }

    #[test]
    fn only_confirmed_degradation_in_an_enabled_scored_mode_disables() {
        let mut config = settings(json!({"enabled": true}));
        for mode in ["candy", "audio", "pelican"] {
            config["inspection_mode"] = json!(mode);
            assert_eq!(
                should_disable(&config, Some("degraded"), Trigger::Scheduled),
                mode != "pelican"
            );
            assert!(!should_disable(&config, None, Trigger::Scheduled));
            assert!(!should_disable(&config, Some("normal"), Trigger::Scheduled));
        }
        config["inspection_mode"] = json!("candy");
        config["disable_on_degraded"] = json!(false);
        assert!(!should_disable(
            &config,
            Some("degraded"),
            Trigger::Scheduled
        ));
        assert!(!should_disable(
            &settings(json!({})),
            Some("degraded"),
            Trigger::Scheduled
        ));
    }

    #[test]
    fn scope_excludes_disabled_accounts_and_other_groups() {
        let mut config = settings(json!({"group_id":"group-a"}));
        let mut a = json!({"provider_id":"openai", "enabled":true, "group_ids":["group-b"]});
        assert!(!in_scope(&a, &config));
        config["group_id"] = json!("");
        assert!(in_scope(&a, &config));
        a["enabled"] = json!(false);
        assert!(!in_scope(&a, &config));
    }

    #[test]
    fn keeps_original_grading_boundaries() {
        for s in ["21", "答案 **21** 个", "\\boxed{21}", "21个"] {
            assert!(has_standalone_21(s));
        }
        for s in ["121", "210", "35", "二十一", ""] {
            assert!(!has_standalone_21(s));
        }
    }
    #[test]
    fn plus_minutes_are_positive_whole_numbers_and_default_to_thirty() {
        let mut config = settings(json!({"client_key_id":"key"}));
        assert_eq!(config["plus_interval_minutes"], 30);
        for invalid in [
            json!(0),
            json!(-5),
            json!(1.5),
            json!("5"),
            Value::Null,
            json!(4294967296u64),
        ] {
            config["plus_interval_minutes"] = invalid;
            assert!(validate_settings(&config).is_err());
        }
        for minutes in [1, 15, 60, 1440] {
            config["plus_interval_minutes"] = json!(minutes);
            assert!(validate_settings(&config).is_ok());
            assert_eq!(settings(config.clone())["plus_interval_minutes"], minutes);
        }
    }

    #[test]
    fn legacy_intervals_are_replaced_without_changing_retry_limits() {
        for max in [29, 30, 60, 90] {
            let mut s = settings(
                json!({"client_key_id":"key","min_wait_minutes":30,"max_wait_minutes":max}),
            );
            assert_eq!(s["min_wait_minutes"], 30);
            assert_eq!(s["max_wait_minutes"], 60);
            assert_eq!(s["max_tests_per_account"], 3);
            assert!(validate_settings(&s).is_ok());
            s["max_tests_per_account"] = json!(0);
            assert!(validate_settings(&s).is_err());
        }
    }
    #[test]
    fn running_lock_is_mutually_exclusive_across_candy_pelican_and_audio() {
        let running: Running = Default::default();
        let guard = acquire(running.clone(), "acct-1", RunKind::Pelican).unwrap();
        assert!(acquire(running.clone(), "acct-1", RunKind::Scheduling).is_err());
        assert!(acquire(running.clone(), "acct-1", RunKind::Candy).is_err());
        assert!(acquire(running.clone(), "acct-1", RunKind::Audio).is_err());
        drop(guard);
        let guard = acquire(running.clone(), "acct-1", RunKind::Audio).unwrap();
        assert!(acquire(running.clone(), "acct-1", RunKind::Candy).is_err());
        assert!(acquire(running.clone(), "acct-1", RunKind::Pelican).is_err());
        drop(guard);
        assert!(acquire(running, "acct-1", RunKind::Candy).is_ok());
    }
    #[test]
    fn settings_validation_supports_all_three_inspection_modes() {
        for mode in ["candy", "pelican", "audio"] {
            let s = settings(json!({
                "client_key_id": "key-1",
                "inspection_mode": mode,
                "pelican_variant": "all-in-one"
            }));
            assert!(validate_settings(&s).is_ok(), "mode={mode}");
        }
        let audio_without_model = settings(json!({
            "client_key_id": "key-1",
            "inspection_mode": "audio",
            "model": ""
        }));
        assert!(validate_settings(&audio_without_model).is_ok());

        let invalid_mode = settings(json!({
            "client_key_id": "key-1",
            "inspection_mode": "unknown"
        }));
        assert!(validate_settings(&invalid_mode).is_err());

        let invalid_variant = settings(json!({
            "client_key_id": "key-1",
            "inspection_mode": "pelican",
            "pelican_variant": "missing"
        }));
        assert!(validate_settings(&invalid_variant).is_err());
    }
    #[test]
    fn safe_error_maps_specific_fault_codes() {
        assert!(safe_error(ErrorCode::InvalidInput).contains("不受支持"));
        assert!(safe_error(ErrorCode::Unsupported).contains("不受支持"));
        assert!(safe_error(ErrorCode::Capacity).contains("额度不足"));
        assert!(safe_error(ErrorCode::Timeout).contains("超时"));
        assert!(safe_error(ErrorCode::Conflict).contains("已变更"));
        assert!(safe_error(ErrorCode::Rejected).contains("不允许"));

        let session_fault = PluginFault::new(
            ErrorCode::InvalidInput,
            "Gateway session restrictions exclude all eligible accounts.",
        );
        assert!(safe_fault_error(&session_fault).contains("会话绑定限制"));
    }
    #[test]
    fn fresh_prompt_cache_key_is_unique_uuid_v4() {
        let a = fresh_prompt_cache_key();
        let b = fresh_prompt_cache_key();
        assert_ne!(a, b);
        assert_eq!(a.len(), 36);
        let parts: Vec<&str> = a.split('-').collect();
        assert_eq!(parts.len(), 5);
        assert_eq!(parts[0].len(), 8);
        assert_eq!(parts[1].len(), 4);
        assert_eq!(parts[2].len(), 4);
        assert_eq!(parts[3].len(), 4);
        assert_eq!(parts[4].len(), 12);
        assert!(parts[2].starts_with('4'));
        assert!(matches!(parts[3].as_bytes()[0], b'8' | b'9' | b'a' | b'b'));
    }
    #[test]
    fn pelican_queue_holds_guard_until_job_drops() {
        let running: Running = Default::default();
        let queue = PelicanQueue::default();
        let guard = acquire(running.clone(), "acct-1", RunKind::Pelican).unwrap();
        queue.push(PelicanJob {
            account_id: "acct-1".into(),
            client_key_id: "key-1".into(),
            model: "gpt-6.2-sol".into(),
            effort: "low".into(),
            variant: pelican::find_variant("all-in-one").unwrap(),
            run_id: "run-1".into(),
            _guard: guard,
        });
        assert!(acquire(running.clone(), "acct-1", RunKind::Pelican).is_err());
        let popped = queue.pop().unwrap();
        assert_eq!(popped.account_id, "acct-1");
        assert!(acquire(running.clone(), "acct-1", RunKind::Candy).is_err());
        drop(popped);
        assert!(acquire(running, "acct-1", RunKind::Candy).is_ok());
    }
}
