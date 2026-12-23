//! 只用宿主签发的插件身份，执行与账号管理页「停用」相同的单账号操作。
use gateway_plugin_sdk::{
    call::middleware::{MiddlewareHeader, http::Version},
    client::{HostClient, HttpBody, HttpFrame, HttpRequest, HttpResponse},
};
use serde::Serialize;
use serde_json::{Value, json};
use std::time::Duration;

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Disabled,
    Skipped,
    Rejected,
    Unconfirmed,
}

fn request(id: &str) -> HttpRequest {
    HttpRequest {
        settings: Value::Null,
        method: "POST".into(),
        uri: "/api/admin/accounts/batch-update".into(),
        version: Version::Http11,
        headers: vec![MiddlewareHeader {
            name: "content-type".into(),
            value: b"application/json".to_vec(),
        }],
        timeout_ms: Some(10_000),
        body: HttpBody::from_bytes(
            json!({"accountIds": [id], "enabled": false})
                .to_string()
                .into_bytes(),
        ),
    }
}

async fn outcome(mut response: HttpResponse, id: &str) -> Outcome {
    if response.status != 200 {
        let _ = response.body.close().await;
        return match response.status {
            400..=499 => Outcome::Rejected,
            _ => Outcome::Unconfirmed,
        };
    }
    let mut bytes = Vec::new();
    loop {
        match response.body.read().await {
            Ok(Some(HttpFrame::Data(chunk))) if bytes.len() + chunk.len() <= 16 * 1024 => {
                bytes.extend(chunk);
            }
            Ok(Some(HttpFrame::Trailers(_))) => continue,
            Ok(None) => break,
            _ => {
                let _ = response.body.close().await;
                return Outcome::Unconfirmed;
            }
        }
    }
    match serde_json::from_slice::<Value>(&bytes) {
        Ok(v) if v["code"] == 200 && v["data"]["accountIds"] == json!([id]) => Outcome::Disabled,
        _ => Outcome::Unconfirmed,
    }
}

/// 超时无法确定是否已经提交，绝不重发，也不保存宿主原始响应。
pub async fn account(host: &HostClient, id: &str) -> Outcome {
    tokio::time::timeout(Duration::from_secs(15), async {
        match host.dispatch_http(request(id)).await {
            Ok(response) => outcome(response, id).await,
            Err(_) => Outcome::Unconfirmed,
        }
    })
    .await
    .unwrap_or(Outcome::Unconfirmed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn changes_only_one_accounts_enabled_flag() {
        let mut req = request("target");
        assert_eq!(req.method, "POST");
        assert_eq!(req.uri, "/api/admin/accounts/batch-update");
        let Some(HttpFrame::Data(bytes)) = req.body.read().await.unwrap() else {
            panic!()
        };
        assert_eq!(
            serde_json::from_slice::<Value>(&bytes).unwrap(),
            json!({"accountIds": ["target"], "enabled": false})
        );
    }

    #[tokio::test]
    async fn confirms_only_a_success_for_the_exact_target() {
        for (status, code, ids, expected) in [
            (200, 200, json!(["a"]), Outcome::Disabled),
            (200, 200, json!(["a", "b"]), Outcome::Unconfirmed),
            (200, 200, json!(["b"]), Outcome::Unconfirmed),
            (200, 500, json!(["a"]), Outcome::Unconfirmed),
            (403, 200, json!(["a"]), Outcome::Rejected),
            (502, 200, json!(["a"]), Outcome::Unconfirmed),
        ] {
            let body = json!({"code": code, "data": {"accountIds": ids}}).to_string();
            let response = HttpResponse::new(status, HttpBody::from_bytes(body.into_bytes()));
            assert_eq!(outcome(response, "a").await, expected);
        }
    }
}
