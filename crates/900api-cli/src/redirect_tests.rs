use super::*;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};

fn read_headers(stream: &mut TcpStream) -> String {
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut reader = BufReader::new(stream);
    let mut headers = String::new();
    loop {
        let line_start = headers.len();
        assert_ne!(reader.read_line(&mut headers).unwrap(), 0);
        if &headers[line_start..] == "\r\n" {
            return headers;
        }
    }
}

fn request() -> RequestItem {
    serde_json::from_value(
        serde_json::json!({"name":"test", "method":"GET", "url":"http://example.test/"}),
    )
    .unwrap()
}

#[test]
fn public_classification_excludes_possible_sensitive_data() {
    let mut r = request();
    let clean = reqwest::Url::parse(&r.url).unwrap();
    assert!(is_public_request(&r, &clean));
    for url in ["http://user@example.com/", "http://example.test/?q=1"] {
        assert!(!is_public_request(&r, &reqwest::Url::parse(url).unwrap()));
    }
    r.method = "POST".into();
    assert!(!is_public_request(&r, &clean));
    r.method = "GET".into();
    r.auth_type = "bearer".into();
    assert!(!is_public_request(&r, &clean));
    r.auth_type = "none".into();
    r.body_type = "raw".into();
    assert!(!is_public_request(&r, &clean));
    r.body_type = "none".into();
    r.headers =
        serde_json::from_value(serde_json::json!([{"key":"X-Test","value":"v","enabled":true}]))
            .unwrap();
    assert!(!is_public_request(&r, &clean));
    r.headers.clear();
    r.params = serde_json::from_value(serde_json::json!([{"key":"q","value":"v","enabled":true}]))
        .unwrap();
    assert!(!is_public_request(&r, &clean));
}

#[tokio::test]
async fn redirect_follows_only_public_cross_origin_without_referer() {
    for public in [false, true] {
        let target = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = TcpListener::bind("127.0.0.1:0").unwrap();
        let destination = target.local_addr().unwrap();
        let source = origin.local_addr().unwrap();
        let thread = std::thread::spawn(move || {
            let (mut stream, _) = origin.accept().unwrap();
            read_headers(&mut stream);
            write!(stream, "HTTP/1.1 302 Found\r\nLocation: http://{destination}/next\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
            if public {
                let (mut stream, _) = target.accept().unwrap();
                assert!(!read_headers(&mut stream)
                    .to_ascii_lowercase()
                    .contains("referer:"));
                stream
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .unwrap();
            }
        });
        let client = reqwest::Client::builder()
            .referer(false)
            .redirect(redirect_policy(public))
            .build()
            .unwrap();
        let response = client
            .get(format!("http://{source}/"))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status().as_u16(), if public { 200 } else { 302 });
        thread.join().unwrap();
    }
}
