//! 仅通过宿主内部管理路由发送请求。不记录或回传上游响应和凭据。
use gateway_plugin_sdk::{
    call::middleware::{MiddlewareHeader, http::Version},
    client::{HttpBody, HttpFrame, HttpRequest, HttpResponse},
};
use serde_json::Value;

pub fn post(path: &'static str, body: Value, timeout_ms: u64) -> HttpRequest {
    HttpRequest {
        settings: Value::Null,
        method: "POST".into(),
        uri: path.into(),
        version: Version::Http11,
        headers: vec![MiddlewareHeader {
            name: "content-type".into(),
            value: b"application/json".to_vec(),
        }],
        timeout_ms: Some(timeout_ms),
        body: HttpBody::from_bytes(body.to_string().into_bytes()),
    }
}

pub async fn data(mut response: HttpResponse, limit: usize) -> Result<Value, u16> {
    let status = response.status;
    if status != 200 {
        let _ = response.body.close().await;
        return Err(status);
    }
    let mut bytes = Vec::new();
    loop {
        match response.body.read().await {
            Ok(Some(HttpFrame::Data(chunk))) if chunk.len() <= limit - bytes.len() => {
                bytes.extend(chunk)
            }
            Ok(Some(HttpFrame::Trailers(_))) => continue,
            Ok(None) => break,
            _ => {
                let _ = response.body.close().await;
                return Err(status);
            }
        }
    }
    let mut envelope: Value = serde_json::from_slice(&bytes).map_err(|_| status)?;
    if envelope["code"] != 200 || !envelope["data"].is_object() {
        return Err(status);
    }
    Ok(envelope["data"].take())
}
