//! CPR 登录设备管理。设备列表和操作版本只在当前调用中使用。
use crate::{admin, review::SkipReason};
use gateway_plugin_sdk::{
    call::middleware::http::Version,
    client::{HostClient, HttpBody, HttpRequest},
};
use serde::Serialize;
use serde_json::{Value, json};
use std::{fmt::Write, time::Duration};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Pending,
    Requested,
    Skipped,
    Unsupported,
    ListFailed,
    Reauthorize,
    Rejected,
    Unconfirmed,
}

fn list_request(id: &str) -> HttpRequest {
    let mut uri = String::from("/api/admin/accounts/devices?accountId=");
    for b in id.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            uri.push(b as char);
        } else {
            let _ = write!(uri, "%{b:02X}");
        }
    }
    HttpRequest {
        settings: Value::Null,
        method: "GET".into(),
        uri,
        version: Version::Http11,
        headers: vec![],
        timeout_ms: Some(20_000),
        body: HttpBody::empty(),
    }
}

fn sign_out_request(id: &str, listed: &Value) -> Result<HttpRequest, Outcome> {
    let version = listed["version"]
        .as_str()
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or(Outcome::ListFailed)?;
    if !listed["devices"].is_array() {
        return Err(Outcome::ListFailed);
    }
    Ok(admin::post(
        "/api/admin/accounts/devices/sign-out",
        json!({"accountId":id,"scope":"all","version":version,"confirmed":true}),
        30_000,
    ))
}

fn outcome(data: Result<Value, u16>) -> Outcome {
    match data {
        Ok(data) if data["allRequested"] == true && data["problem"].is_null() => Outcome::Requested,
        Ok(data) => match data["problem"]["code"].as_str() {
            Some("account_changed") => Outcome::Skipped,
            Some("cpr_voided_early") => Outcome::Reauthorize,
            Some("upstream_rejected") => Outcome::Rejected,
            _ => Outcome::Unconfirmed,
        },
        Err(400..=499) => Outcome::Rejected,
        _ => Outcome::Unconfirmed,
    }
}

// 必须先读取本账号的版本，再次复核用户的设置与账号身份，最后只提交一次。
pub async fn sign_out_all(
    host: &HostClient,
    id: &str,
    still_current: impl Future<Output = Result<(), SkipReason>>,
) -> Result<Outcome, SkipReason> {
    let list = async {
        let response = host
            .dispatch_http(list_request(id))
            .await
            .map_err(|_| Outcome::ListFailed)?;
        let data = admin::data(response, 1024 * 1024)
            .await
            .map_err(|_| Outcome::ListFailed)?;
        sign_out_request(id, &data)
    };
    let Ok(Ok(request)) = tokio::time::timeout(Duration::from_secs(25), list).await else {
        return Ok(Outcome::ListFailed);
    };
    still_current.await?;
    Ok(tokio::time::timeout(Duration::from_secs(35), async {
        match host.dispatch_http(request).await {
            Ok(response) => outcome(admin::data(response, 16 * 1024).await),
            Err(_) => Outcome::Unconfirmed,
        }
    })
    .await
    .unwrap_or(Outcome::Unconfirmed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gateway_plugin_sdk::client::{HttpFrame, HttpResponse};

    #[tokio::test]
    async fn requests_only_the_target_and_uses_the_returned_version() {
        let id = "target+a&other=1";
        let get = list_request(id);
        assert_eq!(get.method, "GET");
        assert_eq!(
            get.uri,
            "/api/admin/accounts/devices?accountId=target%2Ba%26other%3D1"
        );
        let version = "d".repeat(64);
        let listed = json!({"version":version,"devices":[{"name":"private"}]});
        let mut request = sign_out_request(id, &listed).unwrap();
        assert_eq!(request.method, "POST");
        assert_eq!(request.uri, "/api/admin/accounts/devices/sign-out");
        let Some(HttpFrame::Data(body)) = request.body.read().await.unwrap() else {
            panic!()
        };
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap(),
            json!({"accountId":id,"version":version,"scope":"all","confirmed":true})
        );
        for invalid in [
            json!({}),
            json!({"version":"invalid","devices":[]}),
            json!({"version":version}),
        ] {
            assert!(sign_out_request(id, &invalid).is_err());
        }
    }

    #[tokio::test]
    async fn only_an_acknowledged_global_request_counts() {
        for (data, expected) in [
            (
                json!({"allRequested":true,"completed":0,"problem":null}),
                Outcome::Requested,
            ),
            (
                json!({"allRequested":false,"completed":1}),
                Outcome::Unconfirmed,
            ),
            (
                json!({"problem":{"code":"upstream_rejected"}}),
                Outcome::Rejected,
            ),
            (
                json!({"problem":{"code":"cpr_voided_early"}}),
                Outcome::Reauthorize,
            ),
            (
                json!({"problem":{"code":"account_changed"}}),
                Outcome::Skipped,
            ),
            (
                json!({"allRequested":true,"problem":{"code":"request_unconfirmed"}}),
                Outcome::Unconfirmed,
            ),
        ] {
            let envelope = json!({"code":200,"data":data});
            let response =
                HttpResponse::new(200, HttpBody::from_bytes(envelope.to_string().into_bytes()));
            assert_eq!(outcome(admin::data(response, 16384).await), expected);
        }
        assert_eq!(outcome(Err(403)), Outcome::Rejected);
        assert_eq!(outcome(Err(502)), Outcome::Unconfirmed);
    }
}
