use std::process::Command;

#[test]
fn cli_exports_literal_request_and_rejects_bad_method_before_writing() {
    let dir = std::env::temp_dir().join(format!("900api-curl-export-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let collection = dir.join("collection.json");
    let output = dir.join("output.sh");
    let make_collection = |method: &str| {
        serde_json::json!({
            "name": "fixture", "requests": [{
                "name": "ordinary\nsecond line", "method": method,
                "url": "https://example.test/{{name}}", "body": "@ordinary",
                "headers": [{"key": "X-Test", "value": "quote's", "enabled": true}]
            }]
        })
        .to_string()
    };
    std::fs::write(&collection, make_collection("GET")).unwrap();
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_900api"))
            .args([
                "export",
                collection.to_str().unwrap(),
                "--format",
                "curl",
                "--output",
                output.to_str().unwrap(),
            ])
            .output()
            .unwrap()
    };
    assert!(run().status.success());
    let exported = std::fs::read_to_string(&output).unwrap();
    assert!(exported.contains("--url 'https://example.test/{{name}}'"));
    assert!(exported.contains("--header 'X-Test: quote'\\''s'"));
    assert!(exported.contains("--data-raw '@ordinary'"));
    assert!(!exported.contains("second line"));
    std::fs::write(&collection, make_collection("GET\nPOST")).unwrap();
    assert_eq!(run().status.code(), Some(2));
    assert_eq!(std::fs::read_to_string(&output).unwrap(), exported);
    std::fs::remove_dir_all(dir).unwrap();
}
