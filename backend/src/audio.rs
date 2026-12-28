//! A1 音频快检探测（移植自 cpr-jzjc）：构造 0.5s 440Hz WAV 探测音频、解析 SSE/WebSocket/400 明确拒收
//! 音频字节与上游原始错误正文绝不写入持久化状态或日志。
use crate::state::fault;
use gateway_plugin_sdk::{PluginFault, SendState, call::model::WirePayload};
use serde_json::{Value, json};
use std::sync::LazyLock;

pub const SAMPLE_ID: &str = "audio-A1";
pub const MODEL: &str = "gpt-6.3-astra";
pub const EFFORT: &str = "low";

const MAX_STREAM_BYTES: usize = 1024 * 1024;
const MAX_ERROR_BODY_BYTES: usize = 65_536;

static WAV_URL: LazyLock<String> = LazyLock::new(|| {
    let wav = build_a1_wav();
    format!("data:audio/wav;base64,{}", encode_base64(&wav))
});

/// 构造 A1 固定探测音频：0.5 秒、440 Hz 正弦波、16 kHz 单声道 PCM16 小端序（16,044 字节）。
pub fn build_a1_wav() -> Vec<u8> {
    let mut wav =
        b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\x3e\0\0\x00\x7d\0\0\x02\0\x10\0data\0\0\0\0"
            .to_vec();
    wav[4..8].copy_from_slice(&16_036u32.to_le_bytes());
    wav[40..44].copy_from_slice(&16_000u32.to_le_bytes());
    for i in 0..8_000 {
        let phase = f64::from(i) * std::f64::consts::TAU * 440.0 / 16_000.0;
        wav.extend_from_slice(&((2_200.0 * phase.sin()) as i16).to_le_bytes());
    }
    wav
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut chunks = input.chunks_exact(3);
    for c in &mut chunks {
        let n = (u32::from(c[0]) << 16) | (u32::from(c[1]) << 8) | u32::from(c[2]);
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        out.push(TABLE[(n & 0x3f) as usize] as char);
    }
    match chunks.remainder() {
        [a] => {
            let n = u32::from(*a) << 16;
            out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push('=');
            out.push('=');
        }
        [a, b] => {
            let n = (u32::from(*a) << 16) | (u32::from(*b) << 8);
            out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
            out.push('=');
        }
        _ => {}
    }
    out
}

pub fn request_body(prompt_cache_key: &str) -> Value {
    json!({
        "model": MODEL,
        "instructions": "Follow the user instructions exactly.",
        "input": [{
            "role": "user",
            "type": "message",
            "content": [
                { "type": "input_text", "text": "Reply only with OK." },
                { "type": "input_audio", "audio_url": WAV_URL.as_str() }
            ]
        }],
        "prompt_cache_key": prompt_cache_key,
        "stream": true,
        "store": false,
        "reasoning": { "effort": EFFORT }
    })
}

pub fn matches_error(error: &Value) -> bool {
    error["code"] == "invalid_value"
        && error["param"] == "input"
        && error["message"] == "Audio input is not supported by this model."
}

/// 严格判定是否为上游已发送且明确返回的 HTTP 400 音频不支持错误。
pub fn is_unsupported_fault(fault: &PluginFault) -> bool {
    if fault.send_state != SendState::Sent || fault.http_status != Some(400) {
        return false;
    }
    // RPC v9 单独传输上游响应字节。只解析有界的 400 正文，不保存原文。
    if let Some(response) = &fault.response {
        if response.status != 400 {
            return false;
        }
        if response.body.len() <= MAX_ERROR_BODY_BYTES
            && let Ok(doc) = serde_json::from_slice::<Value>(&response.body)
            && matches_error(doc.get("error").unwrap_or(&doc))
        {
            return true;
        }
    }
    let Some(details) = &fault.details else {
        return false;
    };
    let provider = &details["provider"];
    let raw = &provider["raw_upstream_error"];
    let body = &provider["response"]["body"];
    [raw, body, &provider["error"], &details["error"]]
        .into_iter()
        .any(|v| {
            let parsed: Option<Value> = match v {
                Value::String(s) if s.len() <= MAX_ERROR_BODY_BYTES => serde_json::from_str(s).ok(),
                Value::Array(bytes) if bytes.len() <= MAX_ERROR_BODY_BYTES => bytes
                    .iter()
                    .map(|n| u8::try_from(n.as_u64()?).ok())
                    .collect::<Option<Vec<_>>>()
                    .and_then(|b| serde_json::from_slice(&b).ok()),
                _ => None,
            };
            let doc = parsed.as_ref().unwrap_or(v);
            matches_error(doc.get("error").unwrap_or(doc))
        })
}

/// 解析 OpenAI Responses 流式 wire 事件（Json / WebSocket / RawSse），
/// 同时覆盖 HTTP 200 后流内返回 400 不支持音频错误与完整 `response.completed` 校验。
#[derive(Default)]
pub struct AudioStreamParser {
    received_bytes: usize,
    pending: Vec<u8>,
    pub completed: bool,
    pub input_tokens: Option<Value>,
    pub output_tokens: Option<Value>,
    pub reasoning_tokens: Option<Value>,
}

impl AudioStreamParser {
    pub fn wire(&mut self, payload: WirePayload) -> Result<(), PluginFault> {
        match payload {
            WirePayload::Json { data, .. } => {
                self.add_bytes(data.to_string().len() + 8)?;
                self.event(data)
            }
            WirePayload::WebSocket { data, message, .. } => {
                self.add_bytes(message.len())?;
                let data = match data {
                    Some(data) => data,
                    None => serde_json::from_slice(&message)
                        .map_err(|_| fault("模型 WebSocket JSON 无效"))?,
                };
                self.event(data)
            }
            WirePayload::RawSse { frame } => self.sse(&frame),
            _ => Err(fault("模型未返回 Responses 事件")),
        }
    }

    fn add_bytes(&mut self, bytes: usize) -> Result<(), PluginFault> {
        self.received_bytes = self.received_bytes.saturating_add(bytes);
        if self.received_bytes > MAX_STREAM_BYTES {
            return Err(fault("模型流响应超过 1 MiB 上限"));
        }
        Ok(())
    }

    fn sse(&mut self, bytes: &[u8]) -> Result<(), PluginFault> {
        self.add_bytes(bytes.len())?;
        self.pending.extend_from_slice(bytes);
        while let Some(end) = self
            .pending
            .windows(2)
            .position(|w| w == b"\n\n")
            .map(|i| (i, 2))
            .into_iter()
            .chain(
                self.pending
                    .windows(4)
                    .position(|w| w == b"\r\n\r\n")
                    .map(|i| (i, 4)),
            )
            .min_by_key(|(i, _)| *i)
        {
            let frame = self.pending.drain(..end.0 + end.1).collect::<Vec<_>>();
            let frame = std::str::from_utf8(&frame).map_err(|_| fault("模型流编码无效"))?;
            let data = frame
                .lines()
                .filter_map(|l| l.strip_prefix("data:").map(str::trim_start))
                .collect::<Vec<_>>()
                .join("\n");
            if !data.is_empty() && data != "[DONE]" {
                let value = serde_json::from_str(&data).map_err(|_| fault("模型流 JSON 无效"))?;
                self.event(value)?;
            }
        }
        Ok(())
    }

    fn event(&mut self, value: Value) -> Result<(), PluginFault> {
        match value["type"].as_str().unwrap_or("") {
            "response.completed" => {
                if !value["response"].is_object()
                    || !value["response"]["error"].is_null()
                    || value["response"]["status"]
                        .as_str()
                        .is_some_and(|s| s != "completed")
                {
                    return Err(fault("音频请求未正常结束"));
                }
                if let Some(usage) = value["response"]["usage"].as_object() {
                    if let Some(v) = usage.get("input_tokens")
                        && !v.is_null()
                    {
                        self.input_tokens = Some(v.clone());
                    }
                    if let Some(v) = usage.get("output_tokens")
                        && !v.is_null()
                    {
                        self.output_tokens = Some(v.clone());
                    }
                    if let Some(v) = usage
                        .get("output_tokens_details")
                        .and_then(|d| d.get("reasoning_tokens"))
                        && !v.is_null()
                    {
                        self.reasoning_tokens = Some(v.clone());
                    }
                }
                self.completed = true;
            }
            "response.incomplete" => {
                return Err(fault("音频请求未完整结束"));
            }
            "response.failed" | "error" => {
                let error = value
                    .get("error")
                    .filter(|e| e.is_object())
                    .or_else(|| value.pointer("/response/error"))
                    .unwrap_or(&value);
                // 仅当流内错误事件显式携带 400 状态码且精确命中音频拒收签名时，才标记为音频不支持。
                let status = [
                    &value["status"],
                    &value["status_code"],
                    &error["status"],
                    &error["status_code"],
                    &value["response"]["status_code"],
                ]
                .into_iter()
                .find_map(Value::as_u64);
                if status == Some(400) && matches_error(error) {
                    let mut rejection = fault("模型不支持音频输入");
                    rejection.http_status = Some(400);
                    rejection.send_state = SendState::Sent;
                    rejection.details = Some(json!({
                        "kind": "invalid_request",
                        "code": "invalid_value",
                        "error": error
                    }));
                    return Err(rejection);
                }
                return Err(fault("模型流返回错误"));
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gateway_plugin_sdk::ErrorCode;

    #[test]
    fn base64_matches_rfc4648_vectors() {
        assert_eq!(encode_base64(b""), "");
        assert_eq!(encode_base64(b"f"), "Zg==");
        assert_eq!(encode_base64(b"fo"), "Zm8=");
        assert_eq!(encode_base64(b"foo"), "Zm9v");
        assert_eq!(encode_base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn a1_wav_header_and_data_url_are_exact() {
        let wav = build_a1_wav();
        assert_eq!(wav.len(), 16_044);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(wav[4..8].try_into().unwrap()), 16_036);
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 16_000);

        let body = request_body("00000000-0000-4000-8000-000000000001");
        assert_eq!(
            body["prompt_cache_key"],
            "00000000-0000-4000-8000-000000000001"
        );
        assert_eq!(body["model"], MODEL);
        assert_eq!(body["reasoning"]["effort"], EFFORT);
        assert_eq!(body["stream"], true);
        assert_eq!(body["store"], false);
        let url = body["input"][0]["content"][1]["audio_url"]
            .as_str()
            .unwrap();
        let b64 = url.strip_prefix("data:audio/wav;base64,").unwrap();
        assert_eq!(b64.len(), 21_392);
    }

    #[test]
    fn rpc_v9_audio_response_requires_a_matching_400_body() {
        let mut f = PluginFault::new(ErrorCode::InvalidInput, "bad request");
        f.http_status = Some(400);
        f.send_state = SendState::Sent;
        f.response = Some(Box::new(gateway_plugin_sdk::FaultResponse {
            status: 400,
            headers: vec![],
            content_type: None,
            body: br#"{"error":{"code":"invalid_value","param":"input","message":"Audio input is not supported by this model."}}"#.to_vec(),
        }));
        assert!(is_unsupported_fault(&f));
        f.response.as_mut().unwrap().status = 503;
        assert!(!is_unsupported_fault(&f));
        f.response.as_mut().unwrap().status = 400;
        f.response
            .as_mut()
            .unwrap()
            .body
            .resize(MAX_ERROR_BODY_BYTES + 1, b' ');
        assert!(!is_unsupported_fault(&f));
        f.response.as_mut().unwrap().body = vec![0xff];
        assert!(!is_unsupported_fault(&f));
    }

    #[test]
    fn direct_400_fault_requires_sent_status_400_and_exact_signature() {
        let raw_err = json!({
            "error": {
                "code": "invalid_value",
                "param": "input",
                "message": "Audio input is not supported by this model."
            }
        })
        .to_string();

        let mut f = PluginFault::new(ErrorCode::InvalidInput, "bad request");
        f.send_state = SendState::Sent;
        f.http_status = Some(400);
        f.details = Some(json!({ "provider": { "raw_upstream_error": raw_err } }));
        assert!(is_unsupported_fault(&f));

        // 字节数组形态也应命中
        let bytes: Vec<u8> = raw_err.as_bytes().to_vec();
        f.details = Some(json!({ "provider": { "response": { "body": bytes } } }));
        assert!(is_unsupported_fault(&f));

        // 未发送不可判定
        f.send_state = SendState::NotSent;
        assert!(!is_unsupported_fault(&f));

        // 非 400 不可判定
        f.send_state = SendState::Sent;
        f.http_status = Some(500);
        assert!(!is_unsupported_fault(&f));

        // 签名不匹配不可判定
        f.http_status = Some(400);
        f.details = Some(json!({
            "error": {
                "code": "invalid_value",
                "param": "model",
                "message": "Audio input is not supported by this model."
            }
        }));
        assert!(!is_unsupported_fault(&f));
    }

    #[test]
    fn stream_parser_detects_sse_400_rejection_across_chunks() {
        let mut parser = AudioStreamParser::default();
        let sse = concat!(
            "event: error\r\n",
            "data: {\"type\":\"error\",\"status\":400,\"error\":",
            "{\"code\":\"invalid_value\",\"param\":\"input\",",
            "\"message\":\"Audio input is not supported by this model.\"}}\r\n\r\n"
        );
        let (left, right) = sse.as_bytes().split_at(45);
        parser
            .wire(WirePayload::RawSse {
                frame: left.to_vec(),
            })
            .unwrap();
        let err = parser
            .wire(WirePayload::RawSse {
                frame: right.to_vec(),
            })
            .unwrap_err();
        assert!(is_unsupported_fault(&err));
    }

    #[test]
    fn stream_parser_rejects_sse_error_without_explicit_400_as_non_unsupported() {
        let mut parser = AudioStreamParser::default();
        let err = parser
            .wire(WirePayload::Json {
                event: Some("error".into()),
                data: json!({
                    "type": "error",
                    "error": {
                        "code": "invalid_value",
                        "param": "input",
                        "message": "Audio input is not supported by this model."
                    }
                }),
                id: None,
                retry: None,
                raw_sse: None,
            })
            .unwrap_err();
        assert!(!is_unsupported_fault(&err));
    }

    #[test]
    fn stream_parser_validates_completed_response_strictly() {
        let mut parser = AudioStreamParser::default();
        parser
            .wire(WirePayload::Json {
                event: Some("response.completed".into()),
                data: json!({
                    "type": "response.completed",
                    "response": {
                        "status": "completed",
                        "error": null,
                        "usage": {
                            "input_tokens": 120,
                            "output_tokens": 4,
                            "output_tokens_details": { "reasoning_tokens": 2 }
                        }
                    }
                }),
                id: None,
                retry: None,
                raw_sse: None,
            })
            .unwrap();
        assert!(parser.completed);
        assert_eq!(parser.input_tokens, Some(json!(120)));
        assert_eq!(parser.output_tokens, Some(json!(4)));
        assert_eq!(parser.reasoning_tokens, Some(json!(2)));

        let mut bad = AudioStreamParser::default();
        assert!(
            bad.wire(WirePayload::Json {
                event: Some("response.completed".into()),
                data: json!({
                    "type": "response.completed",
                    "response": { "status": "failed", "error": null }
                }),
                id: None,
                retry: None,
                raw_sse: None,
            })
            .is_err()
        );
    }
}
