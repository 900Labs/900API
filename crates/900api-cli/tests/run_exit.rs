use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::thread;

fn temp_collection_path(label: &str) -> PathBuf {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("900api-cli-{label}-{unique}.json"))
}

fn run_http_case(status_line: &str, test_script: &str, label: &str) -> Option<Output> {
    run_http_case_with_length(status_line, test_script, label, 11)
}

fn run_http_case_with_length(
    status_line: &str,
    test_script: &str,
    label: &str,
    advertised_length: usize,
) -> Option<Output> {
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            eprintln!("Loopback bind is not permitted in this test environment; test skipped");
            return None;
        }
        Err(error) => panic!("Could not start loopback test server: {error}"),
    };
    let address = listener.local_addr().unwrap();
    let status_line = status_line.to_string();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buffer = [0_u8; 2048];
        let _ = stream.read(&mut buffer);
        let response = format!(
            "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {advertised_length}\r\nConnection: close\r\n\r\n{{\"ok\":true}}"
        );
        stream.write_all(response.as_bytes()).unwrap();
    });

    let collection = serde_json::json!({
        "schema": api900_core::format::COLLECTION_SCHEMA,
        "name": "CLI exit test",
        "requests": [{
            "name": "HTTP request",
            "method": "GET",
            "url": format!("http://{address}/health"),
            "body_type": "none",
            "test_script": test_script
        }]
    });
    let path = temp_collection_path(label);
    std::fs::write(&path, serde_json::to_vec_pretty(&collection).unwrap()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_900api"))
        .args(["run", path.to_str().unwrap()])
        .output()
        .unwrap();

    server.join().unwrap();
    let _ = std::fs::remove_file(path);
    Some(output)
}

#[test]
fn scriptless_run_still_fails_on_truncated_response() {
    // The server promises 12 bytes and closes after sending 11.
    let Some(output) = run_http_case_with_length("200 OK", "", "truncated", 12) else {
        return;
    };

    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stdout).contains("Could not read response body"));
}

#[test]
fn failing_saved_script_returns_exit_one_for_http_200() {
    let Some(output) = run_http_case(
        "200 OK",
        "throw new Error('deliberate failure')",
        "script-failure",
    ) else {
        return;
    };

    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stdout).contains("Test script failed"));
}

#[test]
fn failed_post_response_assertion_returns_exit_one_for_http_200() {
    let Some(output) = run_http_case(
        "200 OK",
        "test('status is 201', api900.response.status === 201);",
        "failed-post-assertion",
    ) else {
        return;
    };

    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stdout)
        .contains("Test script failed: status is 201: assertion failed"));
}

#[test]
fn passing_post_response_assertion_returns_exit_zero() {
    let Some(output) = run_http_case(
        "200 OK",
        "test('status and body match', () => api900.response.status === 200 && JSON.parse(api900.response.body).ok);",
        "passed-post-assertion",
    ) else {
        return;
    };

    assert_eq!(output.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed, 0 failed"));
}

#[test]
fn failed_pre_request_assertion_stops_the_http_request() {
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            eprintln!("Loopback bind is not permitted in this test environment; test skipped");
            return;
        }
        Err(error) => panic!("Could not start loopback test server: {error}"),
    };
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let collection = serde_json::json!({
        "name": "Pre-request assertion",
        "requests": [{
            "name": "Local request",
            "method": "GET",
            "url": format!("http://{address}/health"),
            "pre_request_script": "test('preflight result', () => false);",
            "settings": { "timeout_ms": 250 }
        }]
    });
    let path = temp_collection_path("failed-pre-assertion");
    std::fs::write(&path, serde_json::to_vec(&collection).unwrap()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_900api"))
        .args(["run", path.to_str().unwrap(), "--reporter", "json"])
        .output()
        .unwrap();
    std::fs::remove_file(path).unwrap();

    assert_eq!(output.status.code(), Some(1));
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result[0]["passed"], false);
    assert_eq!(result[0]["status"], 0);
    assert_eq!(
        result[0]["error"],
        "Pre-request script failed: preflight result: assertion failed"
    );
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn non_success_http_status_returns_exit_one() {
    let Some(output) = run_http_case("500 Internal Server Error", "", "http-failure") else {
        return;
    };

    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stdout).contains("Expected 2xx, got 500"));
}

#[test]
fn unknown_reporter_returns_exit_two_before_file_access() {
    let output = Command::new(env!("CARGO_BIN_EXE_900api"))
        .args(["run", "missing-collection.json", "--reporter", "tap"])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("invalid value 'tap'"));
}

#[test]
fn invalid_request_configuration_returns_exit_two() {
    let collection = serde_json::json!({
        "schema": api900_core::format::COLLECTION_SCHEMA,
        "name": "Invalid request configuration",
        "requests": [{
            "name": "Invalid URL",
            "method": "GET",
            "url": "not a valid URL",
            "body_type": "none"
        }]
    });
    let path = temp_collection_path("invalid-config");
    std::fs::write(&path, serde_json::to_vec_pretty(&collection).unwrap()).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_900api"))
        .args(["run", path.to_str().unwrap()])
        .output()
        .unwrap();

    let _ = std::fs::remove_file(path);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("Invalid request configuration for 'Invalid URL'"));
}

#[test]
fn oversized_variable_expansion_fails_before_network() {
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => return,
        Err(error) => panic!("Could not start loopback test server: {error}"),
    };
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let collection = serde_json::json!({"name":"budget", "requests":[{
        "name":"oversized", "method":"POST", "url":format!("http://{address}/"),
        "body_type":"raw", "body":"{{large}}".repeat(34_000)
    }]});
    let path = temp_collection_path("expansion-budget");
    let env_path = temp_collection_path("expansion-env");
    std::fs::write(&path, serde_json::to_vec(&collection).unwrap()).unwrap();
    std::fs::write(
        &env_path,
        serde_json::to_vec(&serde_json::json!([
            {"key":"large", "value":"x".repeat(1024), "enabled":true}
        ]))
        .unwrap(),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_900api"))
        .args([
            "run",
            path.to_str().unwrap(),
            "--environment",
            env_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    std::fs::remove_file(path).unwrap();
    std::fs::remove_file(env_path).unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("Variable expansion exceeds"));
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn oversized_response_fails_without_reading_unbounded_body() {
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => return,
        Err(error) => panic!("Could not start loopback test server: {error}"),
    };
    let address = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buffer = [0_u8; 2048];
        let _ = stream.read(&mut buffer);
        let total = 50 * 1024 * 1024 + 1;
        let header =
            format!("HTTP/1.1 200 OK\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n");
        stream.write_all(header.as_bytes()).unwrap();
        let block = [b'x'; 65536];
        let mut remaining = total;
        while remaining > 0 {
            let count = remaining.min(block.len());
            if stream.write_all(&block[..count]).is_err() {
                break;
            }
            remaining -= count;
        }
    });
    let collection = serde_json::json!({"name":"response budget", "requests":[{
        "name":"oversized", "method":"GET", "url":format!("http://{address}/")
    }]});
    let path = temp_collection_path("response-budget");
    std::fs::write(&path, serde_json::to_vec(&collection).unwrap()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_900api"))
        .args(["run", path.to_str().unwrap()])
        .output()
        .unwrap();
    server.join().unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stdout)
        .contains("Response body exceeds the 50 MiB decoded limit"));
}
