use super::*;

#[test]
fn saved_script_keeps_non_strict_global_semantics() {
    let output = run_engine(
        "implicitGlobal = 1 + 2; test('legacy script', implicitGlobal === 3);",
        "{}",
        200,
        "{}",
    )
    .unwrap();
    assert_eq!(output.test_results.len(), 1);
    assert!(output.failure().is_none());
}

#[test]
fn reports_syntax_errors_and_rejects_module_source() {
    for script in ["var x = ;", "import 'example-module';"] {
        let output = run_engine(script, "{}", 200, "{}").unwrap();
        assert!(output.error.unwrap().contains("SyntaxError"));
    }
}

#[test]
fn exposes_response_and_reports_failure() {
    let output = run_engine(
        "if (api900.response.status !== 201) { throw new Error('expected 201'); }",
        "{}",
        200,
        "{}",
    )
    .unwrap();
    assert!(output.error.unwrap().contains("expected 201"));
}

#[test]
fn expired_budget_reports_failure() {
    let output = run_engine_with_limits(
        "test('ordinary', true);",
        "{}",
        200,
        "{}",
        Instant::now(),
        SCRIPT_HEAP_LIMIT,
    )
    .unwrap();
    assert_eq!(output.error.as_deref(), Some(TIME_LIMIT_ERROR));
}

#[test]
fn heap_limit_is_visible_even_if_javascript_catches_the_error() {
    let output = run_engine_with_limits(
        "try { new Uint8Array(1024 * 1024); } catch (error) {}",
        "{}",
        200,
        "{}",
        Instant::now() + SCRIPT_DEADLINE,
        1024 * 1024,
    )
    .unwrap();
    assert_eq!(output.error.as_deref(), Some(MEMORY_LIMIT_ERROR));
}

#[test]
fn result_count_limit_is_visible_even_if_javascript_catches_the_error() {
    let script = format!(
        "for (let i = 0; i < {MAX_TEST_RESULTS}; i++) test('ok', true);
             try {{ test('extra', false); }} catch (error) {{}}"
    );
    let output = run_engine(&script, "{}", 200, "{}").unwrap();
    assert_eq!(output.test_results.len(), MAX_TEST_RESULTS);
    assert_eq!(output.error.as_deref(), Some(TEST_COUNT_ERROR));
    assert!(output.failure().is_some());
}

#[test]
fn repeated_log_entries_stop_at_the_count_limit() {
    let script = format!("for (let i = 0; i <= {MAX_LOGS}; i++) console.info('ready');");
    let output = run_engine(&script, "{}", 200, "{}").unwrap();
    assert_eq!(output.logs.len(), MAX_LOGS);
    assert_eq!(output.error.as_deref(), Some(LOG_COUNT_ERROR));
}

#[test]
fn callback_output_limit_is_a_script_failure() {
    let output = run_engine(
        "test('small callback', () => { console.log('é'.repeat(4500)); return true; });",
        "{}",
        200,
        "{}",
    )
    .unwrap();
    assert!(output.logs.is_empty());
    assert_eq!(output.error.as_deref(), Some(ENTRY_BYTES_ERROR));
}

#[test]
fn logs_and_test_names_share_a_byte_budget() {
    let output = run_engine(
        "const text = 'a'.repeat(7500);
             for (let i = 0; i < 5; i++) console.log(text);
             for (let i = 0; i < 5; i++) test(text, true);",
        "{}",
        200,
        "{}",
    )
    .unwrap();
    assert_eq!(output.logs.len(), 5);
    assert_eq!(output.test_results.len(), 3);
    assert_eq!(output.error.as_deref(), Some(CAPTURE_BYTES_ERROR));
}

#[test]
fn script_globals_expose_only_the_intended_host_api() {
    let output = run_engine(
        "test('host helpers are isolated', typeof __900api_logs === 'undefined' &&
             typeof __900api_results === 'undefined' && typeof require === 'undefined' &&
             typeof fetch === 'undefined' && typeof process === 'undefined' &&
             typeof document === 'undefined' && typeof std === 'undefined' &&
             typeof os === 'undefined');
             test('header data', JSON.parse(api900.response.headers).test === 'present');",
        "{}",
        200,
        r#"{"test":"present"}"#,
    )
    .unwrap();
    assert_eq!(output.test_results.len(), 2);
    assert!(output.failure().is_none());
}

#[test]
fn promise_result_fails_our_synchronous_assertion_contract() {
    let output = run_engine("test('later', async () => false);", "{}", 200, "{}").unwrap();
    assert_eq!(
        output.failure().as_deref(),
        Some("later: assertions must be synchronous")
    );
}

#[test]
fn console_log_is_captured() {
    let output = run_engine(
        "console.log('hello'); console.warn('careful'); console.error('bad');",
        "{}",
        200,
        "{}",
    )
    .unwrap();
    assert!(output.error.is_none());
    assert_eq!(output.logs.len(), 3);
    assert!(output.logs[0].contains("hello"));
    assert!(output.logs[1].starts_with("warn:"));
    assert!(output.logs[2].starts_with("error:"));
}

#[test]
fn passing_test_is_recorded() {
    let output = run_engine(
            "test('status is 200', () => api900.response.status === 200); test('body parses', () => { JSON.parse(api900.response.body); return true; });",
            "{\"ok\":true}",
            200,
            "{}",
        )
        .unwrap();
    assert!(output.error.is_none());
    assert_eq!(output.test_results.len(), 2);
    assert!(output.test_results.iter().all(|result| result.passed));
}

#[test]
fn failing_test_is_recorded() {
    let output = run_engine(
        "test('status is 201', api900.response.status === 201);",
        "{}",
        200,
        "{}",
    )
    .unwrap();
    assert!(output.error.is_none());
    assert_eq!(output.test_results.len(), 1);
    assert!(!output.test_results[0].passed);
}

#[test]
fn throwing_test_body_is_recorded_as_failure() {
    let output = run_engine(
        "test('explodes', () => { throw new Error('boom'); });",
        "{}",
        200,
        "{}",
    )
    .unwrap();
    assert!(output.error.is_none());
    assert_eq!(output.test_results.len(), 1);
    assert!(!output.test_results[0].passed);
}
