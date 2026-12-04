use http_body_util::BodyExt;
use reqwest::header::HeaderMap;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use thiserror::Error;

const GRPC_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_GRPC_RESPONSE_BYTES: usize = 50 * 1024 * 1024;
const GRPC_STATUS_UNKNOWN: i32 = 2;

#[derive(Debug, Error)]
pub enum GrpcError {
    #[error("gRPC error: {0}")]
    Http(String),
    #[error("Invalid hex input: {0}")]
    InvalidHex(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GrpcResponse {
    pub status: u16,
    pub grpc_status: i32,
    pub grpc_message: String,
    pub body_hex: String,
    pub body_size: usize,
    pub time_ms: u64,
    pub headers: HashMap<String, String>,
    pub trailers: HashMap<String, String>,
}

pub async fn send_grpc_unary(
    address: &str,
    service_method: &str,
    body_hex: &str,
    headers: &[crate::models::KeyValue],
    use_tls: bool,
) -> Result<GrpcResponse, GrpcError> {
    let protobuf_bytes = decode_hex(body_hex)?;

    // Build gRPC framed message: [compressed(1)] [length(4 BE)] [message]
    let mut framed = Vec::with_capacity(5 + protobuf_bytes.len());
    framed.push(0u8); // not compressed
    framed.extend_from_slice(&(protobuf_bytes.len() as u32).to_be_bytes());
    framed.extend_from_slice(&protobuf_bytes);

    // Build URL
    let scheme = if use_tls { "https" } else { "http" };
    let path = if service_method.starts_with('/') {
        service_method.to_string()
    } else {
        format!("/{}", service_method)
    };
    let url = format!("{}://{}{}", scheme, address, path);

    // Build headers
    let mut header_map = HeaderMap::new();
    header_map.insert(
        reqwest::header::CONTENT_TYPE,
        reqwest::header::HeaderValue::from_static("application/grpc"),
    );
    header_map.insert(
        reqwest::header::TE,
        reqwest::header::HeaderValue::from_static("trailers"),
    );

    for h in headers {
        if h.enabled && !h.key.is_empty() {
            if let (Ok(name), Ok(value)) = (
                reqwest::header::HeaderName::from_bytes(h.key.as_bytes()),
                reqwest::header::HeaderValue::from_str(&h.value),
            ) {
                header_map.append(name, value);
            }
        }
    }

    let client_builder = reqwest::Client::builder()
        .redirect(crate::http::redirect_policy(false))
        .referer(false)
        .danger_accept_invalid_certs(false)
        .timeout(GRPC_TIMEOUT);
    let client = if use_tls {
        client_builder.build()
    } else {
        client_builder.http2_prior_knowledge().build()
    }
    .map_err(|e| GrpcError::Http(e.to_string()))?;
    let start = Instant::now();
    let response = client
        .post(&url)
        .headers(header_map)
        .body(framed)
        .send()
        .await
        .map_err(|e| GrpcError::Http(e.to_string()))?;
    let elapsed = start.elapsed();
    let status = response.status().as_u16();
    let resp_headers = headers_to_map(response.headers());
    if let Some(length) = response.content_length() {
        if length > MAX_GRPC_RESPONSE_BYTES as u64 {
            return Err(GrpcError::Http(format!(
                "gRPC response body too large: {length} bytes (limit {MAX_GRPC_RESPONSE_BYTES})"
            )));
        }
    }
    let mut body: reqwest::Body = response.into();
    let mut body_bytes = Vec::new();
    let mut trailers = None;
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|e| GrpcError::Http(e.to_string()))?;
        match frame.into_data() {
            Ok(data) => {
                if data.len() > MAX_GRPC_RESPONSE_BYTES - body_bytes.len() {
                    return Err(GrpcError::Http(format!("gRPC response body too large: exceeds {MAX_GRPC_RESPONSE_BYTES} byte limit")));
                }
                body_bytes.extend_from_slice(&data);
            }
            Err(frame) => {
                if let Ok(values) = frame.into_trailers() {
                    trailers = Some(headers_to_map(&values));
                }
            }
        }
    }
    let (grpc_status, grpc_message, message_bytes) =
        interpret_response(status, &resp_headers, trailers.as_ref(), &body_bytes);
    Ok(GrpcResponse {
        status,
        grpc_status,
        grpc_message,
        body_hex: encode_hex(&message_bytes),
        body_size: message_bytes.len(),
        time_ms: elapsed.as_millis() as u64,
        headers: resp_headers,
        trailers: trailers.unwrap_or_default(),
    })
}

fn headers_to_map(headers: &HeaderMap) -> HashMap<String, String> {
    headers
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
        .collect()
}

// A valid message frame alone does not prove success: final status is required.
fn interpret_response(
    status: u16,
    headers: &HashMap<String, String>,
    trailers: Option<&HashMap<String, String>>,
    body: &[u8],
) -> (i32, String, Vec<u8>) {
    if status != 200 {
        return (
            grpc_status_for_http_status(status),
            format!("HTTP {status}: gRPC call failed"),
            body.to_vec(),
        );
    }

    let status_fields = trailers.unwrap_or(headers);
    let grpc_status = status_fields
        .get("grpc-status")
        .and_then(|value| value.parse::<i32>().ok())
        .filter(|value| (0..=16).contains(value));
    if let Some(code) = grpc_status.filter(|code| *code != 0) {
        return (
            code,
            status_fields
                .get("grpc-message")
                .map(|value| {
                    percent_encoding::percent_decode_str(value)
                        .decode_utf8()
                        .map(|message| message.into_owned())
                        .unwrap_or_else(|_| value.clone())
                })
                .unwrap_or_default(),
            body.to_vec(),
        );
    }

    let message = if body.len() >= 5 {
        let len = u32::from_be_bytes([body[1], body[2], body[3], body[4]]) as usize;
        if body[0] == 0 && body.len() - 5 == len {
            Some(body[5..].to_vec())
        } else {
            None
        }
    } else {
        None
    };
    match (grpc_status, message) {
        (Some(0), Some(message)) => (0, String::new(), message),
        (_, Some(message)) => (
            GRPC_STATUS_UNKNOWN,
            "gRPC status missing or invalid".to_string(),
            message,
        ),
        _ => (
            GRPC_STATUS_UNKNOWN,
            "Invalid or unsupported unary gRPC response frame".to_string(),
            body.to_vec(),
        ),
    }
}

fn grpc_status_for_http_status(status: u16) -> i32 {
    match status {
        400 => 13,                   // INTERNAL
        401 => 16,                   // UNAUTHENTICATED
        403 => 7,                    // PERMISSION_DENIED
        404 => 12,                   // UNIMPLEMENTED
        429 | 502 | 503 | 504 => 14, // UNAVAILABLE
        _ => GRPC_STATUS_UNKNOWN,
    }
}

fn decode_hex(hex: &str) -> Result<Vec<u8>, GrpcError> {
    let hex = hex.trim().replace([' ', '\n', '\r'], "");
    if hex.is_empty() {
        return Ok(Vec::new());
    }
    hex::decode(&hex).map_err(|e| GrpcError::InvalidHex(e.to_string()))
}

fn encode_hex(bytes: &[u8]) -> String {
    hex::encode(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn response_requires_a_valid_status_and_unary_frame() {
        let frame = [0, 0, 0, 0, 1, 42];
        let mut headers = HashMap::new();
        assert_eq!(interpret_response(200, &headers, None, &frame).0, 2);
        headers.insert("grpc-status".into(), "0".into());
        assert_eq!(
            interpret_response(200, &headers, None, &frame),
            (0, String::new(), vec![42])
        );
        assert_eq!(
            interpret_response(200, &HashMap::new(), Some(&headers), &frame),
            (0, String::new(), vec![42])
        );
        assert_eq!(
            interpret_response(200, &headers, None, &[0, 0, 0, 0, 2, 42]).0,
            2
        );
        assert_eq!(
            interpret_response(200, &headers, None, &[1, 0, 0, 0, 1, 42]).0,
            2
        );
        assert_eq!(interpret_response(200, &headers, None, &[]).0, 2);
        assert_eq!(interpret_response(503, &headers, None, &frame).0, 14);
        headers.insert("grpc-status".into(), "7".into());
        assert_eq!(interpret_response(200, &headers, None, &[]).0, 7);
    }

    #[test]
    fn trailers_override_headers_and_messages_are_decoded() {
        let frame = [0, 0, 0, 0, 1, 42];
        let headers = HashMap::from([("grpc-status".into(), "0".into())]);
        let mut trailers = HashMap::new();
        assert_eq!(
            interpret_response(200, &headers, Some(&trailers), &frame).0,
            2
        );
        trailers.insert("grpc-status".into(), "7".into());
        trailers.insert("grpc-message".into(), "No%20access%3A%20%E2%98%83".into());
        assert_eq!(
            interpret_response(200, &headers, Some(&trailers), &frame).1,
            "No access: ☃"
        );
        trailers.insert("grpc-message".into(), "bad%FF%ZZ".into());
        assert_eq!(
            interpret_response(200, &headers, Some(&trailers), &frame).1,
            "bad%FF%ZZ"
        );
        trailers.insert("grpc-status".into(), "invalid".into());
        assert_eq!(
            interpret_response(200, &headers, Some(&trailers), &frame).0,
            2
        );
    }

    #[tokio::test]
    async fn loopback_http2_reads_final_trailers() {
        use bytes::Bytes;
        use hyper::{body::Frame, service::service_fn};
        use hyper_util::rt::TokioExecutor;
        use hyper_util::rt::TokioIo;
        use std::convert::Infallible;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for code in ["0", "7", "missing", "invalid", "headers"] {
                let (stream, _) = listener.accept().await.unwrap();
                tokio::spawn(async move {
                    let service = service_fn(move |_request| async move {
                        let mut trailers = HeaderMap::new();
                        if code != "missing" {
                            trailers.insert("grpc-status", code.parse().unwrap());
                        }
                        trailers.insert("grpc-message", "denied".parse().unwrap());
                        let frames: Vec<Result<Frame<Bytes>, Infallible>> = if code == "headers" {
                            vec![]
                        } else {
                            vec![
                                Ok(Frame::data(Bytes::from_static(&[0, 0, 0, 0, 1, 42]))),
                                Ok(Frame::trailers(trailers)),
                            ]
                        };
                        let mut response = hyper::Response::new(http_body_util::StreamBody::new(
                            futures_util::stream::iter(frames),
                        ));
                        if code == "headers" {
                            response
                                .headers_mut()
                                .insert("grpc-status", "7".parse().unwrap());
                        }
                        Ok::<_, Infallible>(response)
                    });
                    hyper::server::conn::http2::Builder::new(TokioExecutor::new())
                        .serve_connection(TokioIo::new(stream), service)
                        .await
                        .unwrap();
                });
            }
        });
        for (code, expected) in [
            ("0", 0),
            ("7", 7),
            ("missing", 2),
            ("invalid", 2),
            ("headers", 7),
        ] {
            let response = send_grpc_unary(&address.to_string(), "test/Call", "", &[], false)
                .await
                .unwrap();
            assert_eq!(response.grpc_status, expected, "{code}");
            if code == "0" {
                assert_eq!(response.body_hex, "2a");
            }
            if code == "7" {
                assert_eq!(response.grpc_message, "denied");
                assert_eq!(response.trailers.get("grpc-status").unwrap(), "7");
            }
        }
        server.await.unwrap();
    }

    #[test]
    fn test_decode_hex_empty() {
        assert!(decode_hex("").unwrap().is_empty());
    }

    #[test]
    fn test_decode_hex_valid() {
        let result = decode_hex("48656c6c6f").unwrap();
        assert_eq!(result, b"Hello");
    }

    #[test]
    fn test_decode_hex_with_spaces() {
        let result = decode_hex("48 65 6c 6c 6f").unwrap();
        assert_eq!(result, b"Hello");
    }

    #[test]
    fn test_decode_hex_invalid() {
        assert!(decode_hex("xyz").is_err());
    }

    #[test]
    fn test_encode_hex() {
        assert_eq!(encode_hex(b"Hello"), "48656c6c6f");
    }

    #[test]
    fn test_roundtrip() {
        let original = "deadbeef";
        let bytes = decode_hex(original).unwrap();
        let encoded = encode_hex(&bytes);
        assert_eq!(encoded, original);
    }
}
