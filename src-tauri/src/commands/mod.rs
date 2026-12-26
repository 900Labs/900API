use crate::db::Database;
use crate::export;
use crate::http;
use crate::import;
use crate::models::{
    AuthConfig, Collection, Environment, EnvironmentVariable, GraphQLSchema, HistoryEntry,
    KeyValue, RequestConfig, ResponseData, ResponseExample, SavedRequest,
};
use crate::scripting::ScriptOutput;
use crate::test_runner::TestRuns;
use crate::uploads::{PreparedUpload, UploadInput, UploadMode, UploadStore};
use crate::AppState;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

#[tauri::command]
pub fn get_app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

// A prepared request is claimed exactly once. Removing its entry is the
// linearization point for cancellation or completion.
#[derive(Default)]
pub struct RestRequests(std::sync::Mutex<std::collections::HashMap<String, RestEntry>>);

struct RestEntry {
    sender: tokio::sync::oneshot::Sender<()>,
    receiver: Option<tokio::sync::oneshot::Receiver<()>>,
    token: std::sync::Arc<()>,
}

struct RestClaim<'a> {
    requests: &'a RestRequests,
    id: String,
    token: std::sync::Arc<()>,
}

impl RestRequests {
    fn prepare(&self, id: String) -> Result<(), String> {
        let mut requests = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if id.is_empty() || requests.contains_key(&id) {
            return Err("Invalid or already prepared request ID".into());
        }
        let (sender, receiver) = tokio::sync::oneshot::channel();
        requests.insert(
            id,
            RestEntry {
                sender,
                receiver: Some(receiver),
                token: std::sync::Arc::new(()),
            },
        );
        Ok(())
    }

    fn claim(
        &self,
        id: &str,
    ) -> Result<(RestClaim<'_>, tokio::sync::oneshot::Receiver<()>), String> {
        let mut requests = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let entry = requests
            .get_mut(id)
            .ok_or("Request was canceled or not prepared")?;
        let receiver = entry.receiver.take().ok_or("Request ID already claimed")?;
        Ok((
            RestClaim {
                requests: self,
                id: id.into(),
                token: entry.token.clone(),
            },
            receiver,
        ))
    }

    fn cancel_all(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    fn cancel(&self, id: &str) -> bool {
        let entry = self.0.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
        if let Some(entry) = entry {
            let _ = entry.sender.send(());
            true
        } else {
            false
        }
    }
}

impl RestClaim<'_> {
    fn finish(&self) -> bool {
        let mut requests = self.requests.0.lock().unwrap_or_else(|e| e.into_inner());
        if requests
            .get(&self.id)
            .is_some_and(|entry| std::sync::Arc::ptr_eq(&entry.token, &self.token))
        {
            requests.remove(&self.id);
            true
        } else {
            false
        }
    }
}

impl Drop for RestClaim<'_> {
    fn drop(&mut self) {
        self.finish();
    }
}

#[tauri::command]
pub fn prepare_rest_request(
    state: tauri::State<'_, AppState>,
    request_id: String,
) -> Result<(), String> {
    let _guard = state.db.lock().unwrap_or_else(|e| e.into_inner());
    state.rest_requests.prepare(request_id)
}

#[tauri::command]
pub fn cancel_rest_request(state: tauri::State<'_, AppState>, request_id: String) -> bool {
    state.rest_requests.cancel(&request_id)
}

#[tauri::command]
pub async fn send_request(
    state: tauri::State<'_, AppState>,
    config: RequestConfig,
    environment_variables: Option<Vec<EnvironmentVariable>>,
    request_id: Option<String>,
    private_session: Option<bool>,
    upload: Option<UploadInput>,
) -> Result<ResponseData, String> {
    let private = private_session.unwrap_or(false);
    let multipart_upload = upload
        .as_ref()
        .is_some_and(|upload| matches!(upload.mode, UploadMode::Multipart));
    let has_upload = upload.is_some();
    let (claimed, history_generation, cookies, upload) = {
        let _guard = state.db.lock().unwrap_or_else(|e| e.into_inner());
        let claimed = request_id
            .as_deref()
            .map(|id| state.rest_requests.claim(id))
            .transpose()?;
        let upload = upload
            .map(|upload| {
                state
                    .uploads
                    .resolve(upload, environment_variables.as_deref().unwrap_or_default())
            })
            .transpose()?;
        (
            claimed,
            history_generation(&state.history_generation, private || has_upload),
            (!private && config.settings.use_cookie_jar).then(http::cookie_session),
            upload,
        )
    };
    let request_snapshot = history_generation
        .map(|_| serde_json::to_string(&config).unwrap_or_else(|_| "{}".to_string()));

    // Resolve environment variables if provided
    let resolved_config = if let Some(vars) = &environment_variables {
        let url = http::variables::resolve_variables(&config.url, vars);
        let headers = http::variables::resolve_key_values(&config.headers, vars);
        let params = http::variables::resolve_key_values(&config.params, vars);
        let body = if multipart_upload {
            resolve_upload_text_fields(&config.body, vars)?
        } else if has_upload {
            config.body.clone()
        } else {
            http::variables::resolve_variables(&config.body, vars)
        };
        let auth = http::variables::resolve_auth_config(&config.auth, vars);
        RequestConfig {
            url,
            headers,
            params,
            body,
            auth,
            ..config
        }
    } else {
        config
    };

    let response = send_rest(&resolved_config, claimed, cookies.as_deref(), upload).await?;

    if let Some(snapshot) = request_snapshot {
        record_history(
            &state.db,
            &state.history_generation,
            history_generation,
            |db| {
                let _ = db.add_history_with_snapshot(
                    &resolved_config.method.to_string(),
                    &resolved_config.url,
                    response.status,
                    response.time_ms,
                    response.size_bytes,
                    &snapshot,
                );
            },
        );
    }

    Ok(response)
}

fn resolve_upload_text_fields(
    body: &str,
    variables: &[EnvironmentVariable],
) -> Result<String, String> {
    let fields =
        http::parse_form_fields(body, "multipart form-data").map_err(|error| error.to_string())?;
    let resolved = http::variables::resolve_key_values(&fields, variables);
    serde_json::to_string(&resolved).map_err(|error| error.to_string())
}

async fn send_rest(
    resolved_config: &RequestConfig,
    claimed: Option<(RestClaim<'_>, tokio::sync::oneshot::Receiver<()>)>,
    cookies: Option<&http::CookieSession>,
    upload: Option<PreparedUpload>,
) -> Result<ResponseData, String> {
    let send = async {
        if let Some(PreparedUpload { body, mut reset }) = upload {
            tokio::select! {
                biased;
                _ = reset.changed() => Err("Request canceled".into()),
                result = http::send_request_with_upload(resolved_config, cookies, Some(body)) => result.map_err(|error| error.to_string()),
            }
        } else {
            http::send_request_in_session(resolved_config, cookies)
                .await
                .map_err(|error| error.to_string())
        }
    };
    if let Some((claim, mut canceled)) = claimed {
        let result = tokio::select! {
            biased;
            _ = &mut canceled => return Err("Request canceled".into()),
            result = send => result,
        };
        if !claim.finish() {
            return Err("Request canceled".into());
        }
        result
    } else {
        send.await
    }
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn send_graphql(
    state: tauri::State<'_, AppState>,
    url: String,
    query: String,
    variables: String,
    operation_name: Option<String>,
    headers: Vec<KeyValue>,
    auth: AuthConfig,
    environment_variables: Option<Vec<EnvironmentVariable>>,
    private_session: Option<bool>,
) -> Result<ResponseData, String> {
    let history_generation =
        history_generation(&state.history_generation, private_session.unwrap_or(false));
    let env_vars = environment_variables.unwrap_or_default();

    let response = http::send_graphql(
        &url,
        &query,
        &variables,
        operation_name.as_deref(),
        &headers,
        &auth,
        &env_vars,
    )
    .await
    .map_err(|e| e.to_string())?;

    record_history(
        &state.db,
        &state.history_generation,
        history_generation,
        |db| {
            let _ = db.add_history(
                "POST",
                &url,
                response.status,
                response.time_ms,
                response.size_bytes,
            );
        },
    );

    Ok(response)
}

fn history_generation(current: &AtomicU64, private: bool) -> Option<u64> {
    (!private).then(|| current.load(Ordering::Acquire))
}

fn record_history(
    db: &Mutex<Option<Database>>,
    current: &AtomicU64,
    request_generation: Option<u64>,
    write: impl FnOnce(&Database),
) {
    let Some(generation) = request_generation else {
        return;
    };
    let guard = db.lock().unwrap_or_else(|e| e.into_inner());
    // Reset increments the generation while holding this same database lock.
    if current.load(Ordering::Acquire) == generation {
        if let Some(db) = guard.as_ref() {
            write(db);
        }
    }
}

#[tauri::command]
pub fn reset_private_session(
    state: tauri::State<'_, AppState>,
    clear_history: bool,
) -> Result<(), String> {
    reset_session(
        &state.db,
        &state.history_generation,
        &state.rest_requests,
        &state.test_runs,
        &state.uploads,
        clear_history,
    )
}

fn reset_session(
    db: &Mutex<Option<Database>>,
    generation: &AtomicU64,
    rest_requests: &RestRequests,
    test_runs: &TestRuns,
    uploads: &UploadStore,
    clear_history: bool,
) -> Result<(), String> {
    let guard = db.lock().unwrap_or_else(|e| e.into_inner());
    // Fence the old session even when history deletion fails. Report that error to the caller.
    rest_requests.cancel_all();
    test_runs.cancel_all();
    uploads.reset();
    http::reset_cookie_session();
    generation.fetch_add(1, Ordering::Release);
    if clear_history {
        let db = guard.as_ref().ok_or("Database not initialized")?;
        db.clear_history().map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub async fn introspect_graphql_schema(
    url: String,
    headers: Vec<KeyValue>,
    auth: AuthConfig,
    environment_variables: Option<Vec<EnvironmentVariable>>,
) -> Result<GraphQLSchema, String> {
    let env_vars = environment_variables.unwrap_or_default();
    http::introspect_graphql_schema(&url, &headers, &auth, &env_vars)
        .await
        .map_err(|e| e.to_string())
}

pub(crate) fn with_db<F, T>(state: &tauri::State<'_, AppState>, f: F) -> Result<T, String>
where
    F: FnOnce(&Database) -> Result<T, crate::db::DbError>,
{
    let guard = state.db.lock().unwrap_or_else(|e| e.into_inner());
    match *guard {
        Some(ref db) => f(db).map_err(|e| e.to_string()),
        None => Err("Database not initialized".to_string()),
    }
}

fn portable_collection(
    db: &Database,
    collection_id: &str,
) -> Result<api900_core::format::CollectionFile, crate::db::DbError> {
    let collection = db.get_collection(collection_id)?;
    let requests = db.list_requests(collection_id)?;
    let mut response_examples = std::collections::HashMap::new();
    for request in &requests {
        response_examples.insert(request.id.clone(), db.list_response_examples(&request.id)?);
    }
    export::collection_to_file(&collection, &requests, &response_examples)
        .map_err(|error| crate::db::DbError::NotFound(error.to_string()))
}

#[tauri::command]
pub fn list_collections(state: tauri::State<'_, AppState>) -> Result<Vec<Collection>, String> {
    with_db(&state, |db| db.list_collections())
}

#[tauri::command]
pub fn create_collection(
    state: tauri::State<'_, AppState>,
    name: String,
    description: Option<String>,
    parent_id: Option<String>,
) -> Result<Collection, String> {
    with_db(&state, |db| {
        db.create_collection_with_parent(&name, description.as_deref(), parent_id.as_deref())
    })
}

#[tauri::command]
pub fn update_collection(
    state: tauri::State<'_, AppState>,
    id: String,
    name: String,
    description: Option<String>,
) -> Result<(), String> {
    with_db(&state, |db| {
        db.update_collection(&id, &name, description.as_deref())
    })
}

#[tauri::command]
pub fn move_collection(
    state: tauri::State<'_, AppState>,
    id: String,
    parent_id: Option<String>,
) -> Result<(), String> {
    with_db(&state, |db| db.move_collection(&id, parent_id.as_deref()))
}

#[tauri::command]
pub fn delete_collection(state: tauri::State<'_, AppState>, id: String) -> Result<(), String> {
    with_db(&state, |db| db.delete_collection(&id))
}

#[tauri::command]
pub fn list_environments(state: tauri::State<'_, AppState>) -> Result<Vec<Environment>, String> {
    with_db(&state, |db| db.list_environments())
}

#[tauri::command]
pub fn create_environment(
    state: tauri::State<'_, AppState>,
    name: String,
) -> Result<Environment, String> {
    with_db(&state, |db| db.create_environment(&name))
}

#[tauri::command]
pub fn delete_environment(state: tauri::State<'_, AppState>, id: String) -> Result<(), String> {
    with_db(&state, |db| db.delete_environment(&id))
}

#[tauri::command]
pub fn list_history(
    state: tauri::State<'_, AppState>,
    limit: Option<u32>,
) -> Result<Vec<HistoryEntry>, String> {
    with_db(&state, |db| db.list_history(limit.unwrap_or(100)))
}

#[tauri::command]
pub fn clear_history(state: tauri::State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |db| db.clear_history())
}

#[tauri::command]
pub fn list_request_summaries(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<crate::models::RequestSummary>, String> {
    with_db(&state, |db| db.list_request_summaries())
}

#[tauri::command]
pub fn get_saved_request(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<SavedRequest, String> {
    with_db(&state, |db| db.get_saved_request(&id))
}

#[tauri::command]
pub fn list_requests(
    state: tauri::State<'_, AppState>,
    collection_id: String,
) -> Result<Vec<SavedRequest>, String> {
    with_db(&state, |db| db.list_requests(&collection_id))
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn create_request(
    state: tauri::State<'_, AppState>,
    collection_id: String,
    name: String,
    method: String,
    url: String,
    headers: String,
    params: String,
    body_type: String,
    body: String,
    auth_type: String,
    auth_config: String,
    pre_request_script: Option<String>,
    test_script: Option<String>,
    settings: Option<String>,
) -> Result<SavedRequest, String> {
    with_db(&state, |db| {
        db.create_request_with_settings(
            &collection_id,
            &name,
            &method,
            &url,
            &headers,
            &params,
            &body_type,
            &body,
            &auth_type,
            &auth_config,
            pre_request_script.as_deref().unwrap_or(""),
            test_script.as_deref().unwrap_or(""),
            settings.as_deref().unwrap_or("{}"),
        )
    })
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn update_request(
    state: tauri::State<'_, AppState>,
    id: String,
    name: String,
    method: String,
    url: String,
    headers: String,
    params: String,
    body_type: String,
    body: String,
    auth_type: String,
    auth_config: String,
    pre_request_script: Option<String>,
    test_script: Option<String>,
    settings: Option<String>,
) -> Result<(), String> {
    with_db(&state, |db| {
        db.update_request_with_settings(
            &id,
            &name,
            &method,
            &url,
            &headers,
            &params,
            &body_type,
            &body,
            &auth_type,
            &auth_config,
            pre_request_script.as_deref().unwrap_or(""),
            test_script.as_deref().unwrap_or(""),
            settings.as_deref().unwrap_or("{}"),
        )
    })
}

#[tauri::command]
pub fn delete_request(state: tauri::State<'_, AppState>, id: String) -> Result<(), String> {
    with_db(&state, |db| db.delete_request(&id))
}

#[tauri::command]
pub fn list_response_examples(
    state: tauri::State<'_, AppState>,
    request_id: String,
) -> Result<Vec<ResponseExample>, String> {
    with_db(&state, |db| db.list_response_examples(&request_id))
}

#[tauri::command]
pub fn create_response_example(
    state: tauri::State<'_, AppState>,
    request_id: String,
    name: String,
    response: ResponseData,
) -> Result<ResponseExample, String> {
    let headers = serde_json::to_string(&response.headers).map_err(|e| e.to_string())?;
    with_db(&state, |db| {
        db.create_response_example(
            &request_id,
            &name,
            response.status,
            &response.status_text,
            &headers,
            &response.body,
            response.time_ms,
            response.size_bytes,
        )
    })
}

#[tauri::command]
pub fn delete_response_example(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    with_db(&state, |db| db.delete_response_example(&id))
}

#[tauri::command]
pub fn move_request(
    state: tauri::State<'_, AppState>,
    id: String,
    collection_id: String,
) -> Result<(), String> {
    with_db(&state, |db| db.move_request(&id, &collection_id))
}

#[tauri::command]
pub fn update_environment(
    state: tauri::State<'_, AppState>,
    id: String,
    variables: String,
) -> Result<(), String> {
    with_db(&state, |db| db.update_environment(&id, &variables))
}

#[tauri::command]
pub async fn export_collection(
    state: tauri::State<'_, AppState>,
    collection_id: String,
    path: String,
) -> Result<(), String> {
    let target = validate_user_file_path(&path)?;
    let json = with_db(&state, |db| {
        let portable = portable_collection(db, &collection_id)?;
        api900_core::format::to_pretty_json(&portable)
            .map_err(|error| crate::db::DbError::Serialization(error.to_string()))
    })?;
    tokio::task::spawn_blocking(move || {
        std::fs::write(&target, json).map_err(|error| crate::db::DbError::Io(error.to_string()))
    })
    .await
    .map_err(|error| format!("Export task failed: {error}"))?
    .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn export_openapi(
    state: tauri::State<'_, AppState>,
    collection_id: String,
    path: String,
) -> Result<(), String> {
    let target = validate_user_file_path(&path)?;
    let (collection, requests) = with_db(&state, |db| {
        let collections = db.list_collections()?;
        let collection = collections
            .into_iter()
            .find(|c| c.id == collection_id)
            .ok_or_else(|| crate::db::DbError::NotFound(format!("Collection {}", collection_id)))?;
        let requests = db.list_requests(&collection.id)?;
        Ok((collection, requests))
    })?;
    tokio::task::spawn_blocking(move || {
        export::export_openapi_collection(&collection, &requests, &target)
            .map_err(|error| crate::db::DbError::Io(error.to_string()))
    })
    .await
    .map_err(|error| format!("Export task failed: {error}"))?
    .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn import_collection_file(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<Collection, String> {
    let source = validate_user_file_path(&path)?;
    let imported = tokio::task::spawn_blocking(move || {
        export::import_collection(&source).map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| format!("Import task failed: {error}"))??;
    with_db(&state, |db| db.import_collection_file(&imported))
}

#[tauri::command]
pub async fn run_test_script(
    script: String,
    response_body: String,
    response_status: u16,
    response_headers: String,
) -> Result<ScriptOutput, String> {
    crate::scripting::run_test_script(&script, &response_body, response_status, &response_headers)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn ws_connect(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    id: String,
    url: String,
) -> Result<(), String> {
    crate::websocket::connect_websocket(app, state.ws_manager.clone(), id, url)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn ws_send(
    state: tauri::State<'_, AppState>,
    id: String,
    message: String,
) -> Result<(), String> {
    crate::websocket::send_websocket_message(&state.ws_manager, &id, message)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn ws_disconnect(state: tauri::State<'_, AppState>, id: String) -> Result<(), String> {
    crate::websocket::disconnect_websocket(&state.ws_manager, &id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn ws_get_state(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<crate::websocket::WsConnectionState, String> {
    crate::websocket::get_websocket_state(&state.ws_manager, &id).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn sse_connect(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    id: String,
    url: String,
    headers: Vec<KeyValue>,
) -> Result<(), String> {
    crate::sse::connect_sse(app, state.sse_manager.clone(), id, url, headers)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn sse_disconnect(state: tauri::State<'_, AppState>, id: String) -> Result<(), String> {
    crate::sse::disconnect_sse(&state.sse_manager, &id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn sse_get_state(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<crate::sse::SseConnectionState, String> {
    crate::sse::get_sse_state(&state.sse_manager, &id).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn send_grpc(
    address: String,
    service_method: String,
    body_hex: String,
    headers: Vec<KeyValue>,
    use_tls: bool,
) -> Result<crate::grpc::GrpcResponse, String> {
    crate::grpc::send_grpc_unary(&address, &service_method, &body_hex, &headers, use_tls)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn mock_start(
    state: tauri::State<'_, AppState>,
    config: crate::mock::MockServerConfig,
) -> Result<(), String> {
    crate::mock::start_mock_server(state.mock_manager.clone(), config)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn mock_stop(state: tauri::State<'_, AppState>, port: u16) -> Result<(), String> {
    crate::mock::stop_mock_server(&state.mock_manager, port).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn mock_get_state(
    state: tauri::State<'_, AppState>,
    port: u16,
) -> Result<crate::mock::MockServerState, String> {
    crate::mock::get_mock_server_state(&state.mock_manager, port).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn mock_list_servers(state: tauri::State<'_, AppState>) -> Vec<u16> {
    crate::mock::list_mock_servers(&state.mock_manager)
}

#[tauri::command]
pub fn sync_set_config(
    state: tauri::State<'_, AppState>,
    config: crate::sync::SyncConfig,
) -> Result<(), String> {
    state
        .sync_manager
        .set_config(config)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn sync_get_config(state: tauri::State<'_, AppState>) -> Option<crate::sync::SyncConfig> {
    state.sync_manager.get_config()
}

#[tauri::command]
pub fn sync_export_collection(
    state: tauri::State<'_, AppState>,
    collection_id: String,
) -> Result<String, String> {
    let collection = with_db(&state, |db| portable_collection(db, &collection_id))?;
    state
        .sync_manager
        .export_collection(&collection)
        .map(|p| p.to_string_lossy().to_string())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn sync_import_collection(
    state: tauri::State<'_, AppState>,
    name: String,
) -> Result<Collection, String> {
    let imported = state
        .sync_manager
        .import_collection(&name)
        .map_err(|e| e.to_string())?;
    with_db(&state, |db| db.import_collection_file(&imported))
}

#[tauri::command]
pub fn sync_list_collections(state: tauri::State<'_, AppState>) -> Result<Vec<String>, String> {
    state
        .sync_manager
        .list_collections()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn sync_git_init(state: tauri::State<'_, AppState>) -> Result<(), String> {
    let manager = state.sync_manager.clone();
    tokio::task::spawn_blocking(move || manager.git_init())
        .await
        .map_err(|error| format!("Git task failed: {error}"))?
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn sync_git_status(
    state: tauri::State<'_, AppState>,
) -> Result<crate::sync::GitStatus, String> {
    let manager = state.sync_manager.clone();
    tokio::task::spawn_blocking(move || manager.git_status())
        .await
        .map_err(|error| format!("Git task failed: {error}"))?
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn sync_git_commit(
    state: tauri::State<'_, AppState>,
    message: String,
) -> Result<(), String> {
    let manager = state.sync_manager.clone();
    tokio::task::spawn_blocking(move || manager.git_commit(&message))
        .await
        .map_err(|error| format!("Git task failed: {error}"))?
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn sync_git_pull(state: tauri::State<'_, AppState>) -> Result<String, String> {
    let manager = state.sync_manager.clone();
    tokio::task::spawn_blocking(move || manager.git_pull())
        .await
        .map_err(|error| format!("Git task failed: {error}"))?
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn sync_git_push(state: tauri::State<'_, AppState>) -> Result<String, String> {
    let manager = state.sync_manager.clone();
    tokio::task::spawn_blocking(move || manager.git_push())
        .await
        .map_err(|error| format!("Git task failed: {error}"))?
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn run_test_suite(
    state: tauri::State<'_, AppState>,
    suite: crate::test_runner::TestSuite,
    environment_variables: Option<Vec<crate::models::EnvironmentVariable>>,
) -> Result<crate::test_runner::TestSuiteResult, String> {
    let env_vars = environment_variables.unwrap_or_default();
    let mut cancellation = subscribe_test_run(&state.db, &state.test_runs);
    crate::test_runner::run_test_suite(&suite, &env_vars, &mut cancellation).await
}

#[tauri::command]
pub async fn run_test_suites(
    state: tauri::State<'_, AppState>,
    suites: Vec<crate::test_runner::TestSuite>,
    environment_variables: Option<Vec<crate::models::EnvironmentVariable>>,
) -> Result<crate::test_runner::TestRunResult, String> {
    let env_vars = environment_variables.unwrap_or_default();
    let mut cancellation = subscribe_test_run(&state.db, &state.test_runs);
    crate::test_runner::run_test_suites(suites, &env_vars, &mut cancellation).await
}

fn subscribe_test_run(
    db: &Mutex<Option<Database>>,
    test_runs: &TestRuns,
) -> tokio::sync::watch::Receiver<()> {
    // Register the run on the same side of the session reset as its other state.
    let _guard = db.lock().unwrap_or_else(|e| e.into_inner());
    test_runs.subscribe()
}

#[tauri::command]
pub fn generate_collection_docs(
    state: tauri::State<'_, AppState>,
    collection_id: String,
) -> Result<crate::docs::ApiDoc, String> {
    let db_lock = state.db.lock().unwrap_or_else(|e| e.into_inner());
    let db = db_lock.as_ref().ok_or("Database not initialized")?;
    crate::docs::generate_collection_docs(db, &collection_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn generate_all_docs(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<crate::docs::ApiDoc>, String> {
    let db_lock = state.db.lock().unwrap_or_else(|e| e.into_inner());
    let db = db_lock.as_ref().ok_or("Database not initialized")?;
    crate::docs::generate_all_docs(db).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn docs_to_markdown(doc: crate::docs::ApiDoc) -> String {
    crate::docs::docs_to_markdown(&doc)
}

#[tauri::command]
pub fn docs_to_html(doc: crate::docs::ApiDoc) -> String {
    crate::docs::docs_to_html(&doc)
}

#[tauri::command]
pub fn validate_user_file_path(path: &str) -> Result<std::path::PathBuf, String> {
    let target = std::path::Path::new(path);

    if !target.is_absolute() {
        return Err("Path must be absolute".to_string());
    }

    if target
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err("Path traversal is not allowed".to_string());
    }

    let home = dirs::home_dir()
        .ok_or_else(|| "Could not determine home directory".to_string())?
        .canonicalize()
        .map_err(|e| format!("Could not resolve home directory: {}", e))?;

    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let parent = parent.canonicalize().map_err(|e| {
        format!(
            "Parent directory does not exist or is not accessible: {}",
            e
        )
    })?;

    if !parent.starts_with(&home) {
        return Err(format!("Path '{}' is outside the allowed directory", path));
    }

    let file_name = target
        .file_name()
        .ok_or_else(|| "Path must include a file name".to_string())?;
    let safe_target = parent.join(file_name);

    if let Ok(metadata) = std::fs::symlink_metadata(&safe_target) {
        if metadata.file_type().is_symlink() {
            return Err("Refusing to access a symbolic link path".to_string());
        }
    }

    Ok(safe_target)
}

#[tauri::command]
pub async fn write_text_file(path: String, content: String) -> Result<(), String> {
    let target = validate_user_file_path(&path)?;
    tokio::task::spawn_blocking(move || std::fs::write(&target, content))
        .await
        .map_err(|error| format!("Write task failed: {error}"))?
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn plugin_list(state: tauri::State<'_, AppState>) -> Vec<crate::plugins::Plugin> {
    state.plugin_manager.list_plugins()
}

#[tauri::command]
pub fn plugin_get(state: tauri::State<'_, AppState>, id: String) -> Option<crate::plugins::Plugin> {
    state.plugin_manager.get_plugin(&id)
}

#[tauri::command]
pub fn plugin_install(
    state: tauri::State<'_, AppState>,
    manifest: crate::plugins::PluginManifest,
) -> Result<crate::plugins::Plugin, String> {
    state
        .plugin_manager
        .install_plugin(manifest)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn plugin_uninstall(state: tauri::State<'_, AppState>, id: String) -> Result<(), String> {
    state
        .plugin_manager
        .uninstall_plugin(&id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn plugin_enable(state: tauri::State<'_, AppState>, id: String) -> Result<(), String> {
    state
        .plugin_manager
        .enable_plugin(&id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn plugin_disable(state: tauri::State<'_, AppState>, id: String) -> Result<(), String> {
    state
        .plugin_manager
        .disable_plugin(&id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn plugin_update_config(
    state: tauri::State<'_, AppState>,
    id: String,
    config: std::collections::HashMap<String, String>,
) -> Result<(), String> {
    state
        .plugin_manager
        .update_plugin_config(&id, config)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn team_list_workspaces(state: tauri::State<'_, AppState>) -> Vec<crate::team::Workspace> {
    state.team_manager.list_workspaces()
}

#[tauri::command]
pub fn team_get_workspace(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Option<crate::team::Workspace> {
    state.team_manager.get_workspace(&id)
}

#[tauri::command]
pub fn team_create_workspace(
    state: tauri::State<'_, AppState>,
    name: String,
    description: Option<String>,
    owner: crate::team::TeamMember,
) -> Result<crate::team::Workspace, String> {
    state
        .team_manager
        .create_workspace(&name, description.as_deref(), owner)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn team_delete_workspace(state: tauri::State<'_, AppState>, id: String) -> Result<(), String> {
    state
        .team_manager
        .delete_workspace(&id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn team_add_member(
    state: tauri::State<'_, AppState>,
    workspace_id: String,
    member: crate::team::TeamMember,
) -> Result<(), String> {
    state
        .team_manager
        .add_member(&workspace_id, member)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn team_remove_member(
    state: tauri::State<'_, AppState>,
    workspace_id: String,
    member_id: String,
) -> Result<(), String> {
    state
        .team_manager
        .remove_member(&workspace_id, &member_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn team_update_member_role(
    state: tauri::State<'_, AppState>,
    workspace_id: String,
    member_id: String,
    role: crate::team::TeamRole,
) -> Result<(), String> {
    state
        .team_manager
        .update_member_role(&workspace_id, &member_id, role)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn team_get_activity(
    state: tauri::State<'_, AppState>,
    workspace_id: String,
    limit: Option<usize>,
) -> Vec<crate::team::ActivityEvent> {
    state
        .team_manager
        .get_activity(&workspace_id, limit.unwrap_or(50))
}

#[tauri::command]
pub fn team_share_collection(
    state: tauri::State<'_, AppState>,
    workspace_id: String,
    collection_id: String,
) -> Result<(), String> {
    state
        .team_manager
        .share_collection(&workspace_id, &collection_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn team_unshare_collection(
    state: tauri::State<'_, AppState>,
    workspace_id: String,
    collection_id: String,
) -> Result<(), String> {
    state
        .team_manager
        .unshare_collection(&workspace_id, &collection_id)
        .map_err(|e| e.to_string())
}

#[derive(serde::Serialize)]
pub struct PostmanEnvironment {
    id: String,
    name: String,
}

#[derive(serde::Serialize)]
pub struct PostmanImportResult {
    #[serde(flatten)]
    collection: Collection,
    environment: Option<PostmanEnvironment>,
    request_count: usize,
    warnings: Vec<String>,
}

#[tauri::command]
pub async fn import_postman(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<PostmanImportResult, String> {
    let source = validate_user_file_path(&path)?;
    let imported = tokio::task::spawn_blocking(move || {
        import::import_postman_details(&source).map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| format!("Import task failed: {error}"))??;
    let variables = if imported.variables.is_empty() {
        None
    } else {
        Some(serde_json::to_string(&imported.variables).map_err(|e| e.to_string())?)
    };
    let (collection, environment) = with_db(&state, |db| {
        db.import_requests_with_environment(
            &imported.name,
            imported.description.as_deref(),
            &imported.requests,
            variables.as_deref(),
        )
    })?;
    Ok(PostmanImportResult {
        collection,
        environment: environment.map(|env| PostmanEnvironment {
            id: env.id,
            name: env.name,
        }),
        request_count: imported.requests.len(),
        warnings: imported.warnings,
    })
}

#[tauri::command]
pub async fn import_openapi(
    state: tauri::State<'_, AppState>,
    path: String,
) -> Result<Collection, String> {
    let source = validate_user_file_path(&path)?;
    let (name, description, requests) = tokio::task::spawn_blocking(move || {
        import::import_openapi_collection(&source).map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| format!("Import task failed: {error}"))??;

    with_db(&state, |db| {
        db.import_requests_collection(&name, description.as_deref(), &requests)
    })
}

#[cfg(test)]
mod rest_cancel_tests {
    use super::*;

    #[tokio::test]
    async fn private_session_reset_cancels_active_test_runs_and_skips_queued_suites() {
        use crate::test_runner::{run_test_suite, run_test_suites, TestRequest, TestSuite};
        use axum::{routing::get, Router};
        use std::{sync::Arc, time::Duration};
        use tokio::{sync::mpsc, time::timeout};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let release_first = Arc::new(tokio::sync::Notify::new());
        let queued_hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (started, mut starts) = mpsc::unbounded_channel();
        let router = Router::new()
            .route(
                "/hold",
                get({
                    let release_first = release_first.clone();
                    move || async move {
                        let _ = started.send(());
                        release_first.notified().await;
                        "first"
                    }
                }),
            )
            .route(
                "/queued",
                get({
                    let queued_hits = queued_hits.clone();
                    move || async move {
                        queued_hits.fetch_add(1, Ordering::SeqCst);
                        "queued"
                    }
                }),
            );
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

        let suite = |route: &str| TestSuite {
            id: route.into(),
            name: route.into(),
            request: TestRequest {
                method: "GET".into(),
                url: format!("{base}/{route}"),
                headers: vec![],
                params: vec![],
                body_type: "none".into(),
                body: String::new(),
                auth: AuthConfig::default(),
            },
            assertions: vec![],
            pre_request_script: String::new(),
            test_script: String::new(),
        };
        let db = Database::open(std::path::Path::new(":memory:")).unwrap();
        let db = Mutex::new(Some(db));
        let test_runs = TestRuns::default();
        let mut batch_cancellation = subscribe_test_run(&db, &test_runs);
        let mut single_cancellation = subscribe_test_run(&db, &test_runs);
        let batch = vec![suite("hold"), suite("queued")];
        let single = suite("hold");
        let batch_task =
            tokio::spawn(async move { run_test_suites(batch, &[], &mut batch_cancellation).await });
        let single_task =
            tokio::spawn(
                async move { run_test_suite(&single, &[], &mut single_cancellation).await },
            );
        let wait = Duration::from_secs(5);
        for _ in 0..2 {
            assert_eq!(timeout(wait, starts.recv()).await.unwrap(), Some(()));
        }

        reset_session(
            &db,
            &AtomicU64::default(),
            &RestRequests::default(),
            &test_runs,
            &UploadStore::default(),
            true,
        )
        .unwrap();
        // Both client futures must complete as canceled while the server is still held.
        assert_eq!(
            timeout(wait, batch_task)
                .await
                .unwrap()
                .unwrap()
                .unwrap_err(),
            "Test run canceled"
        );
        assert_eq!(
            timeout(wait, single_task)
                .await
                .unwrap()
                .unwrap()
                .unwrap_err(),
            "Test run canceled"
        );
        release_first.notify_waiters();
        assert_eq!(queued_hits.load(Ordering::SeqCst), 0);

        let mut cancellation = subscribe_test_run(&db, &test_runs);
        let result = timeout(
            wait,
            run_test_suites(vec![suite("queued")], &[], &mut cancellation),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!((result.total, result.passed), (1, 1));
        assert_eq!(queued_hits.load(Ordering::SeqCst), 1);
        server.abort();
    }

    #[test]
    fn history_error_does_not_leave_private_work_running() {
        let db = Mutex::new(None);
        let generation = AtomicU64::default();
        let requests = RestRequests::default();
        requests.prepare("queued".into()).unwrap();
        let runs = TestRuns::default();
        let previous = subscribe_test_run(&db, &runs);
        let result = reset_session(
            &db,
            &generation,
            &requests,
            &runs,
            &UploadStore::default(),
            true,
        );
        assert_eq!(result.unwrap_err(), "Database not initialized");
        assert!(previous.has_changed().unwrap());
        assert!(requests.claim("queued").is_err());
        assert_eq!(generation.load(Ordering::Acquire), 1);
    }

    #[test]
    fn private_session_skips_history_and_reset_fences_late_writes() {
        let db = Database::open(std::path::Path::new(":memory:")).unwrap();
        let db = Mutex::new(Some(db));
        let generation = AtomicU64::default();
        let requests = RestRequests::default();
        let normal = history_generation(&generation, false);
        let private = history_generation(&generation, true);
        let rest = |db: &Database| {
            db.add_history_with_snapshot(
                "GET",
                "https://example.test/normal",
                200,
                1,
                2,
                r#"{"url":"https://example.test/normal"}"#,
            )
            .unwrap();
        };
        let graphql = |db: &Database| {
            db.add_history("POST", "https://example.test/graphql", 200, 1, 2)
                .unwrap();
        };
        let history = || {
            db.lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .list_history(100)
                .unwrap()
        };

        record_history(&db, &generation, normal, rest);
        record_history(&db, &generation, private, rest);
        record_history(&db, &generation, private, graphql);
        assert_eq!(history().len(), 1);
        assert!(history()[0].request_snapshot.contains("/normal"));

        requests.prepare("queued".into()).unwrap();
        requests.prepare("active".into()).unwrap();
        let (claim, mut canceled) = requests.claim("active").unwrap();
        reset_session(
            &db,
            &generation,
            &requests,
            &TestRuns::default(),
            &UploadStore::default(),
            false,
        )
        .unwrap();
        assert!(requests.claim("queued").is_err());
        assert!(canceled
            .try_recv()
            .is_err_and(|error| { error == tokio::sync::oneshot::error::TryRecvError::Closed }));
        assert!(!claim.finish());
        record_history(&db, &generation, normal, rest);
        record_history(&db, &generation, normal, graphql);
        assert_eq!(history().len(), 1);

        record_history(
            &db,
            &generation,
            history_generation(&generation, false),
            graphql,
        );
        assert_eq!(history().len(), 2);
        reset_session(
            &db,
            &generation,
            &requests,
            &TestRuns::default(),
            &UploadStore::default(),
            true,
        )
        .unwrap();
        assert!(history().is_empty());
    }

    #[test]
    fn upload_text_variables_are_resolved_without_breaking_json() {
        let variables = [EnvironmentVariable {
            key: "value".into(),
            value: String::from("quotes \" and newline\n"),
            enabled: true,
        }];
        let payload = resolve_upload_text_fields(
            r#"[{"key":"file-description","value":"{{value}}"}]"#,
            &variables,
        )
        .unwrap();
        let fields = http::parse_form_fields(&payload, "multipart form-data").unwrap();
        assert_eq!(fields[0].value, variables[0].value);
    }

    #[tokio::test]
    async fn upload_send_without_request_id_stops_after_session_reset() {
        let config: RequestConfig = serde_json::from_value(serde_json::json!({
            "url":"http://127.0.0.1:1","method":"POST","body_type":"none"
        }))
        .unwrap();
        let (generation, reset) = tokio::sync::watch::channel(0);
        let upload = PreparedUpload {
            body: crate::uploads::UploadBody::Binary(bytes::Bytes::from_static(b"synthetic")),
            reset,
        };
        generation.send_replace(1);
        let error = send_rest(&config, None, None, Some(upload))
            .await
            .unwrap_err();
        assert_eq!(error, "Request canceled");
    }

    #[test]
    fn cancel_before_claim_and_duplicate_claim_are_safe() {
        let requests = RestRequests::default();
        requests.prepare("one".into()).unwrap();
        assert!(requests.prepare("one".into()).is_err());
        assert!(requests.cancel("one"));
        assert!(requests.claim("one").is_err());
        requests.prepare("two".into()).unwrap();
        let (claim, _) = requests.claim("two").unwrap();
        assert!(requests.claim("two").is_err());
        assert!(claim.finish());
        assert!(!requests.cancel("two"));
        assert!(requests.0.lock().unwrap().is_empty());
    }

    #[test]
    fn old_claim_cannot_remove_reused_id() {
        let requests = RestRequests::default();
        requests.prepare("id".into()).unwrap();
        let (claim, _) = requests.claim("id").unwrap();
        assert!(requests.cancel("id"));
        requests.prepare("id".into()).unwrap();
        drop(claim);
        assert!(requests.cancel("id"));
    }

    #[tokio::test]
    async fn cancellation_interrupts_body_and_cleans_up() {
        use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let mut socket = BufReader::new(socket);
            let mut line = String::new();
            loop {
                line.clear();
                assert!(socket.read_line(&mut line).await.unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
            }
            socket
                .get_mut()
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\npartial")
                .await
                .unwrap();
            ready_tx.send(()).unwrap();
            let mut byte = [0; 1];
            tokio::time::timeout(std::time::Duration::from_secs(3), socket.read(&mut byte))
                .await
                .unwrap()
        });
        let requests = RestRequests::default();
        requests.prepare("body".into()).unwrap();
        let claim = requests.claim("body").unwrap();
        let config: RequestConfig = serde_json::from_value(serde_json::json!({
            "method": "GET", "url": format!("http://{addr}/"), "body_type": "none"
        }))
        .unwrap();
        let (result, ()) = tokio::join!(send_rest(&config, Some(claim), None, None), async {
            ready_rx.await.unwrap();
            assert!(requests.cancel("body"));
        });
        assert!(result.is_err());
        let closed = server.await.unwrap();
        assert!(
            matches!(closed, Ok(0))
                || closed.is_err_and(|e| e.kind() == std::io::ErrorKind::ConnectionReset)
        );
        assert!(requests.0.lock().unwrap().is_empty());
    }
}
