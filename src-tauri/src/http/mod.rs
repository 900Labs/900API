use crate::models::{
    BodyType, EnvironmentVariable, GraphQLEnumValue, GraphQLField, GraphQLInputValue,
    GraphQLSchema, GraphQLSchemaType, GraphQLTypeRef, HttpMethod, KeyValue, RequestConfig,
    RequestSettings, ResponseData,
};
use crate::uploads::{safe_field_name, UploadBody};
use reqwest::{cookie::Jar, header, redirect, Client};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};
use thiserror::Error;

pub mod variables;

const GRAPHQL_INTROSPECTION_QUERY: &str = r#"
query IntrospectionQuery {
  __schema {
    queryType { name }
    mutationType { name }
    subscriptionType { name }
    types {
      kind
      name
      description
      fields(includeDeprecated: true) {
        name
        description
        args {
          name
          description
          type { ...TypeRef }
          defaultValue
        }
        type { ...TypeRef }
        isDeprecated
        deprecationReason
      }
      inputFields {
        name
        description
        type { ...TypeRef }
        defaultValue
      }
      interfaces { ...TypeRef }
      enumValues(includeDeprecated: true) {
        name
        description
        isDeprecated
        deprecationReason
      }
      possibleTypes { ...TypeRef }
    }
  }
}

fragment TypeRef on __Type {
  kind
  name
  ofType {
    kind
    name
    ofType {
      kind
      name
      ofType {
        kind
        name
        ofType {
          kind
          name
          ofType {
            kind
            name
            ofType {
              kind
              name
              ofType {
                kind
                name
              }
            }
          }
        }
      }
    }
  }
}
"#;

static SHARED_CLIENT: OnceLock<Result<Client, String>> = OnceLock::new();
static PUBLIC_CLIENT: OnceLock<Result<Client, String>> = OnceLock::new();
static COOKIE_SESSION: LazyLock<Mutex<Arc<CookieSession>>> = LazyLock::new(Mutex::default);

#[derive(Default)]
pub(crate) struct CookieSession {
    jar: Arc<Jar>,
    client: OnceLock<Result<Client, String>>,
}

pub(crate) fn cookie_session() -> Arc<CookieSession> {
    COOKIE_SESSION
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

pub(crate) fn reset_cookie_session() {
    *COOKIE_SESSION.lock().unwrap_or_else(|e| e.into_inner()) = Arc::default();
}

// Reqwest's redirect callback cannot remove arbitrary user-supplied headers.
// Stop at the response instead of replaying them to a different origin.
pub(crate) fn redirect_policy(allow_public_cross_origin: bool) -> redirect::Policy {
    redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() >= 10 {
            return attempt.error("too many redirects");
        }
        let previous = attempt
            .previous()
            .last()
            .expect("redirect has a previous URL");
        let next = attempt.url();
        if !redirect_allowed(previous, next, allow_public_cross_origin) {
            return attempt.stop();
        }
        attempt.follow()
    })
}

fn redirect_allowed(previous: &url::Url, next: &url::Url, public: bool) -> bool {
    !(previous.scheme() == "https" && next.scheme() != "https")
        && (public || previous.origin() == next.origin())
}

fn get_client() -> Result<&'static Client, HttpError> {
    get_default_client(false)
}

fn get_default_client(public: bool) -> Result<&'static Client, HttpError> {
    let cache = if public {
        &PUBLIC_CLIENT
    } else {
        &SHARED_CLIENT
    };
    cache
        .get_or_init(|| {
            Client::builder()
                .redirect(redirect_policy(public))
                .referer(false)
                .danger_accept_invalid_certs(false)
                .pool_idle_timeout(Duration::from_secs(90))
                .pool_max_idle_per_host(20)
                .timeout(Duration::from_secs(120))
                .connect_timeout(Duration::from_secs(30))
                .tcp_nodelay(true)
                .build()
                .map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(|error| HttpError::RequestFailed(format!("Could not build HTTP client: {error}")))
}

impl CookieSession {
    fn client(&self) -> Result<&Client, HttpError> {
        self.client
            .get_or_init(|| {
                Client::builder()
                    .redirect(redirect_policy(false))
                    .referer(false)
                    .cookie_provider(self.jar.clone())
                    .danger_accept_invalid_certs(false)
                    .pool_idle_timeout(Duration::from_secs(90))
                    .pool_max_idle_per_host(20)
                    .timeout(Duration::from_secs(120))
                    .connect_timeout(Duration::from_secs(30))
                    .tcp_nodelay(true)
                    .build()
                    .map_err(|error| error.to_string())
            })
            .as_ref()
            .map_err(|error| {
                HttpError::RequestFailed(format!("Could not build cookie HTTP client: {error}"))
            })
    }
}

fn validate_settings(settings: &RequestSettings) -> Result<(), HttpError> {
    if settings.timeout_ms == 0 || settings.timeout_ms > 600_000 {
        return Err(HttpError::RequestFailed(
            "Request timeout must be between 1 ms and 600000 ms".to_string(),
        ));
    }
    if settings.connect_timeout_ms == 0 || settings.connect_timeout_ms > settings.timeout_ms {
        return Err(HttpError::RequestFailed(
            "Connect timeout must be between 1 ms and the request timeout".to_string(),
        ));
    }
    Ok(())
}

fn build_client_for_request(
    settings: &RequestSettings,
    public: bool,
    cookies: Option<&CookieSession>,
) -> Result<Client, HttpError> {
    validate_settings(settings)?;

    if settings == &RequestSettings::default() {
        return Ok(get_default_client(public)?.clone());
    }

    if !public
        && settings.timeout_ms == RequestSettings::default().timeout_ms
        && settings.connect_timeout_ms == RequestSettings::default().connect_timeout_ms
        && settings.follow_redirects
        && settings.verify_ssl
        && settings.proxy_url.trim().is_empty()
    {
        if let Some(cookies) = cookies {
            return Ok(cookies.client()?.clone());
        }
    }

    let mut builder = Client::builder()
        .redirect(redirect_policy(public))
        .referer(false)
        .pool_idle_timeout(Duration::from_secs(90))
        .pool_max_idle_per_host(20)
        .timeout(Duration::from_millis(settings.timeout_ms))
        .connect_timeout(Duration::from_millis(settings.connect_timeout_ms))
        .danger_accept_invalid_certs(!settings.verify_ssl)
        .tcp_nodelay(true);

    if !settings.follow_redirects {
        builder = builder.redirect(redirect::Policy::none());
    }

    if let Some(cookies) = cookies {
        builder = builder.cookie_provider(cookies.jar.clone());
    }

    let proxy_url = settings.proxy_url.trim();
    if !proxy_url.is_empty() {
        let proxy = reqwest::Proxy::all(proxy_url)
            .map_err(|e| HttpError::RequestFailed(format!("Invalid proxy URL: {}", e)))?;
        builder = builder.proxy(proxy);
    }

    builder.build().map_err(HttpError::Reqwest)
}

#[derive(Debug, Error)]
pub enum HttpError {
    #[error("HTTP client error: {0}")]
    Reqwest(#[from] reqwest::Error),
    #[error("Invalid URL: {0}")]
    InvalidUrl(String),
    #[error("Request failed: {0}")]
    RequestFailed(String),
}

pub async fn send_request(config: &RequestConfig) -> Result<ResponseData, HttpError> {
    send_request_in_session(config, Some(&cookie_session())).await
}

pub(crate) async fn send_request_in_session(
    config: &RequestConfig,
    cookies: Option<&CookieSession>,
) -> Result<ResponseData, HttpError> {
    send_request_with_upload(config, cookies, None).await
}

const MULTIPART_REPLAY_LIMIT: usize = 32 * 1024 * 1024;
static MULTIPART_REPLAY_BUDGET: LazyLock<Arc<tokio::sync::Semaphore>> =
    LazyLock::new(|| Arc::new(tokio::sync::Semaphore::new(64 * 1024 * 1024)));

fn reserve_multipart_replay(
    budget: Arc<tokio::sync::Semaphore>,
    length: usize,
) -> Result<tokio::sync::OwnedSemaphorePermit, HttpError> {
    if length > MULTIPART_REPLAY_LIMIT {
        return Err(HttpError::RequestFailed("Multipart body exceeds the 32 MiB redirect replay limit. Turn off Follow redirects to stream the request.".into()));
    }
    budget.try_acquire_many_owned(length as u32).map_err(|_| {
        HttpError::RequestFailed("Multipart redirect replay memory is busy. Retry or turn off Follow redirects to stream the request.".into())
    })
}

async fn multipart_request(
    request: reqwest::RequestBuilder,
    form: reqwest::multipart::Form,
    follow_redirects: bool,
) -> Result<
    (
        reqwest::RequestBuilder,
        Option<tokio::sync::OwnedSemaphorePermit>,
    ),
    HttpError,
> {
    use http_body_util::BodyExt;

    let (client, request) = request.build_split();
    let mut request = request?;
    // Only the encoder can set the boundary and wire length.
    for name in [
        header::CONTENT_TYPE,
        header::CONTENT_LENGTH,
        header::TRANSFER_ENCODING,
    ] {
        request.headers_mut().remove(name);
    }
    let builder = reqwest::RequestBuilder::from_parts(client, request).multipart(form);
    if !follow_redirects {
        return Ok((builder, None));
    }

    // reqwest cannot replay a streaming body on 307/308. All our parts are
    // in-memory text or known-length files. Reserve the encoded size once
    // and let the existing redirect policy replay those exact bytes.
    let (client, request) = builder.build_split();
    let mut request = request?;
    let invalid_length = || HttpError::RequestFailed("Invalid encoded multipart length".into());
    let length = request
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok()?.parse::<usize>().ok())
        .ok_or_else(invalid_length)?;
    let permit = reserve_multipart_replay(MULTIPART_REPLAY_BUDGET.clone(), length)?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(length).map_err(|_| {
        HttpError::RequestFailed("Not enough memory to follow multipart redirects. Turn off Follow redirects to stream the request.".into())
    })?;
    let mut body = request.body_mut().take().ok_or_else(invalid_length)?;
    while let Some(frame) = body.frame().await {
        let data = frame?.into_data().map_err(|_| invalid_length())?;
        if data.len() > length - bytes.len() {
            return Err(invalid_length());
        }
        bytes.extend_from_slice(&data);
    }
    if bytes.len() != length {
        return Err(invalid_length());
    }
    *request.body_mut() = Some(bytes.into());
    Ok((
        reqwest::RequestBuilder::from_parts(client, request),
        Some(permit),
    ))
}

pub(crate) async fn send_request_with_upload(
    config: &RequestConfig,
    cookies: Option<&CookieSession>,
    upload: Option<UploadBody>,
) -> Result<ResponseData, HttpError> {
    if config.url == "900api://local-example/hello" {
        if upload.is_some() {
            return Err(HttpError::RequestFailed(
                "The local example does not accept uploads".into(),
            ));
        }
        if !matches!(config.method, HttpMethod::GET) {
            return Err(HttpError::RequestFailed(
                "The local example only supports GET".to_string(),
            ));
        }
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(|error| {
                HttpError::RequestFailed(format!("Could not start local example: {error}"))
            })?;
        return send_local_example(listener).await;
    }
    match &upload {
        Some(UploadBody::Binary(_))
            if !matches!(config.body_type, BodyType::None) || !config.body.is_empty() =>
        {
            return Err(HttpError::RequestFailed(
                "A binary upload requires an empty request body configuration".into(),
            ));
        }
        Some(UploadBody::Multipart(_)) if !matches!(config.body_type, BodyType::FormData) => {
            return Err(HttpError::RequestFailed(
                "A multipart upload requires form-data body mode".into(),
            ));
        }
        Some(UploadBody::Multipart(_))
            if matches!(config.auth.auth_type, crate::models::AuthType::AwsSigV4) =>
        {
            return Err(HttpError::RequestFailed(
                "AWS SigV4 is unsupported for multipart file uploads".into(),
            ));
        }
        _ => {}
    }
    // Build URL with query params
    let mut url = url::Url::parse(&config.url)
        .map_err(|e| HttpError::InvalidUrl(format!("{}: {}", e, config.url)))?;

    for param in &config.params {
        if param.enabled && !param.key.is_empty() {
            url.query_pairs_mut().append_pair(&param.key, &param.value);
        }
    }

    let cookies = cookies.filter(|_| config.settings.use_cookie_jar);

    // Only a plain, bodyless GET/HEAD with no user-controlled headers, auth,
    // cookies, query or URL credentials can be replayed across origins.
    let public = upload.is_none()
        && matches!(config.method, HttpMethod::GET | HttpMethod::HEAD)
        && matches!(config.body_type, BodyType::None)
        && !config.settings.use_cookie_jar
        && matches!(config.auth.auth_type, crate::models::AuthType::None)
        && !config
            .headers
            .iter()
            .any(|h| h.enabled && !h.key.is_empty())
        && url.query().is_none()
        && url.username().is_empty()
        && url.password().is_none();
    let client = build_client_for_request(&config.settings, public, cookies)?;

    let method = match config.method {
        HttpMethod::GET => reqwest::Method::GET,
        HttpMethod::POST => reqwest::Method::POST,
        HttpMethod::PUT => reqwest::Method::PUT,
        HttpMethod::PATCH => reqwest::Method::PATCH,
        HttpMethod::DELETE => reqwest::Method::DELETE,
        HttpMethod::HEAD => reqwest::Method::HEAD,
        HttpMethod::OPTIONS => reqwest::Method::OPTIONS,
    };

    let mut request = client.request(method, url.as_str());

    // Apply headers
    let mut header_map = reqwest::header::HeaderMap::new();
    for header in &config.headers {
        if header.enabled && !header.key.is_empty() {
            let name =
                reqwest::header::HeaderName::from_bytes(header.key.as_bytes()).map_err(|e| {
                    HttpError::RequestFailed(format!("Invalid header name '{}': {}", header.key, e))
                })?;
            let value = reqwest::header::HeaderValue::from_str(&header.value).map_err(|e| {
                HttpError::RequestFailed(format!(
                    "Invalid header value for '{}': {}",
                    header.key, e
                ))
            })?;
            header_map.append(name, value);
        }
    }
    if upload.is_some() {
        if header_map.contains_key(header::CONTENT_LENGTH)
            || header_map.contains_key(header::TRANSFER_ENCODING)
        {
            return Err(HttpError::RequestFailed(
                "File uploads manage Content-Length and Transfer-Encoding automatically".into(),
            ));
        }
        if matches!(upload, Some(UploadBody::Multipart(_))) {
            header_map.remove(header::CONTENT_TYPE);
        } else if !header_map.contains_key(header::CONTENT_TYPE) {
            header_map.insert(
                header::CONTENT_TYPE,
                header::HeaderValue::from_static("application/octet-stream"),
            );
        }
        if matches!(config.auth.auth_type, crate::models::AuthType::ApiKey)
            && config.auth.api_key_in != "query"
            && [
                header::CONTENT_TYPE,
                header::CONTENT_LENGTH,
                header::TRANSFER_ENCODING,
            ]
            .iter()
            .any(|name| config.auth.api_key_name.eq_ignore_ascii_case(name.as_str()))
        {
            return Err(HttpError::RequestFailed(
                "An upload framing header cannot contain an API key".into(),
            ));
        }
    }
    request = request.headers(header_map);

    // Apply auth
    let method_str = format!("{:?}", config.method);
    let body_bytes = match &upload {
        Some(UploadBody::Binary(bytes)) => bytes.as_ref(),
        _ => config.body.as_bytes(),
    };
    request = crate::auth::apply_auth(request, &config.auth, url.as_str(), &method_str, body_bytes)
        .map_err(|error| HttpError::RequestFailed(error.to_string()))?;

    // Apply body
    let mut _multipart_replay_permit = None;
    request = match upload {
        Some(UploadBody::Binary(bytes)) => request.body(bytes),
        Some(UploadBody::Multipart(parts)) => {
            let mut form = reqwest::multipart::Form::new();
            for entry in parse_form_fields(&config.body, "multipart form-data")? {
                if !entry.enabled || entry.key.trim().is_empty() {
                    continue;
                }
                if !safe_field_name(&entry.key) {
                    return Err(HttpError::RequestFailed(
                        "Multipart text field names must be nonblank and contain no control characters".into(),
                    ));
                }
                form = form.text(entry.key, entry.value);
            }
            for part in parts {
                let length = part.bytes.len() as u64;
                let file = reqwest::multipart::Part::stream_with_length(part.bytes, length)
                    .file_name(part.name)
                    .mime_str("application/octet-stream")?;
                form = form.part(part.field, file);
            }
            let (builder, permit) =
                multipart_request(request, form, config.settings.follow_redirects).await?;
            _multipart_replay_permit = permit;
            builder
        }
        None => match &config.body_type {
            BodyType::None => request,
            BodyType::Json => {
                if !config.body.trim().is_empty() {
                    serde_json::from_str::<Value>(&config.body).map_err(|error| {
                        HttpError::RequestFailed(format!("Invalid JSON request body: {error}"))
                    })?;
                }
                request
                    .header("Content-Type", "application/json")
                    .body(config.body.clone())
            }
            BodyType::Raw => request.body(config.body.clone()),
            BodyType::FormData => {
                let mut form = reqwest::multipart::Form::new();
                // Parse body as key=value lines or JSON array
                let entries = parse_form_fields(&config.body, "multipart form-data")?;
                for entry in entries
                    .into_iter()
                    .filter(|entry| entry.enabled && !entry.key.trim().is_empty())
                {
                    form = form.text(entry.key, entry.value);
                }
                let (builder, permit) =
                    multipart_request(request, form, config.settings.follow_redirects).await?;
                _multipart_replay_permit = permit;
                builder
            }
            BodyType::XWwwFormUrlencoded => {
                let form_data = parse_form_fields(&config.body, "URL-encoded form")?
                    .into_iter()
                    .filter(|entry| entry.enabled && !entry.key.trim().is_empty())
                    .map(|entry| (entry.key, entry.value))
                    .collect::<Vec<_>>();
                request.form(&form_data)
            }
        },
    };

    let start = Instant::now();
    let response = request.send().await?;
    let elapsed = start.elapsed();

    response_data(response, elapsed).await
}

// The listener and server future are owned by this request, so dropping the request
// future also closes the listener. No user request settings or credentials are used.
async fn send_local_example(listener: tokio::net::TcpListener) -> Result<ResponseData, HttpError> {
    let address = listener.local_addr().map_err(|error| {
        HttpError::RequestFailed(format!("Could not inspect local example listener: {error}"))
    })?;
    let app = axum::Router::new().route(
        "/hello",
        axum::routing::get(|| async {
            axum::Json(serde_json::json!({"example_message": "Hello from 900API", "example_source": "local"}))
        }),
    );
    let client = Client::builder()
        .no_proxy()
        .redirect(redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()?;
    let start = Instant::now();
    let request = async {
        let response = client.get(format!("http://{address}/hello")).send().await?;
        response_data(response, start.elapsed()).await
    };
    let server = async { axum::serve(listener, app).await };
    tokio::select! {
        result = request => result,
        result = server => Err(HttpError::RequestFailed(format!("Local example server stopped: {result:?}"))),
    }
}

async fn response_data(
    response: reqwest::Response,
    elapsed: Duration,
) -> Result<ResponseData, HttpError> {
    let status = response.status().as_u16();
    let status_text = response
        .status()
        .canonical_reason()
        .unwrap_or("")
        .to_string();

    let headers: HashMap<String, String> = response
        .headers()
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();

    let body = read_body_capped(response).await?;
    let size_bytes = body.len();

    Ok(ResponseData {
        status,
        status_text,
        headers,
        body,
        time_ms: elapsed.as_millis() as u64,
        size_bytes,
    })
}

const MAX_RESPONSE_BYTES: usize = 50 * 1024 * 1024;

async fn read_body_capped(response: reqwest::Response) -> Result<String, HttpError> {
    if let Some(length) = response.content_length() {
        if length as usize > MAX_RESPONSE_BYTES {
            return Err(HttpError::RequestFailed(format!(
                "Response body too large: {length} bytes (limit {MAX_RESPONSE_BYTES} bytes)"
            )));
        }
    }
    let mut body = Vec::new();
    let mut response = response;
    while let Some(chunk) = response.chunk().await? {
        if body.len() + chunk.len() > MAX_RESPONSE_BYTES {
            return Err(HttpError::RequestFailed(format!(
                "Response body too large: exceeds the {MAX_RESPONSE_BYTES} byte limit"
            )));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(String::from_utf8_lossy(&body).into_owned())
}

pub(crate) fn parse_form_fields(body: &str, label: &str) -> Result<Vec<KeyValue>, HttpError> {
    if body.trim().is_empty() {
        return Ok(Vec::new());
    }
    serde_json::from_str(body)
        .map_err(|error| HttpError::RequestFailed(format!("Invalid {label} fields: {error}")))
}

pub async fn send_graphql(
    url: &str,
    query: &str,
    variables: &str,
    operation_name: Option<&str>,
    headers: &[KeyValue],
    auth: &crate::models::AuthConfig,
    env_vars: &[EnvironmentVariable],
) -> Result<ResponseData, HttpError> {
    let mut resolver = variables::Resolver::new(env_vars);
    let resolved_url = resolver.resolve(url).map_err(HttpError::RequestFailed)?;

    let client = get_client()?;

    // Parse variables JSON
    let variables_json: serde_json::Value = if variables.trim().is_empty() {
        serde_json::json!({})
    } else {
        serde_json::from_str(variables)
            .map_err(|e| HttpError::RequestFailed(format!("Invalid variables JSON: {}", e)))?
    };

    let mut payload = serde_json::json!({
        "query": query,
        "variables": variables_json,
    });

    if let Some(op) = operation_name {
        if !op.is_empty() {
            payload["operationName"] = serde_json::json!(op);
        }
    }

    let mut request = client
        .post(&resolved_url)
        .header("Content-Type", "application/json")
        .json(&payload);

    // Apply headers
    let mut header_map = reqwest::header::HeaderMap::new();
    let resolved_headers = resolver
        .key_values(headers)
        .map_err(HttpError::RequestFailed)?;
    for header in &resolved_headers {
        if header.enabled && !header.key.is_empty() {
            let name = reqwest::header::HeaderName::from_bytes(header.key.as_bytes()).map_err(
                |error| {
                    HttpError::RequestFailed(format!(
                        "Invalid header name '{}': {}",
                        header.key, error
                    ))
                },
            )?;
            let value = reqwest::header::HeaderValue::from_str(&header.value).map_err(|error| {
                HttpError::RequestFailed(format!(
                    "Invalid header value for '{}': {}",
                    header.key, error
                ))
            })?;
            header_map.append(name, value);
        }
    }
    request = request.headers(header_map);

    // Apply auth
    let payload_str = serde_json::to_string(&payload).map_err(|error| {
        HttpError::RequestFailed(format!("Failed to serialize GraphQL payload: {error}"))
    })?;
    request = crate::auth::apply_auth(request, auth, &resolved_url, "POST", payload_str.as_bytes())
        .map_err(|error| HttpError::RequestFailed(error.to_string()))?;

    let start = Instant::now();
    let response = request.send().await?;
    let elapsed = start.elapsed();

    let status = response.status().as_u16();
    let status_text = response
        .status()
        .canonical_reason()
        .unwrap_or("")
        .to_string();

    let resp_headers: HashMap<String, String> = response
        .headers()
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();

    let body = read_body_capped(response).await?;
    let size_bytes = body.len();

    Ok(ResponseData {
        status,
        status_text,
        headers: resp_headers,
        body,
        time_ms: elapsed.as_millis() as u64,
        size_bytes,
    })
}

pub async fn introspect_graphql_schema(
    url: &str,
    headers: &[KeyValue],
    auth: &crate::models::AuthConfig,
    env_vars: &[EnvironmentVariable],
) -> Result<GraphQLSchema, HttpError> {
    let response = send_graphql(
        url,
        GRAPHQL_INTROSPECTION_QUERY,
        "{}",
        Some("IntrospectionQuery"),
        headers,
        auth,
        env_vars,
    )
    .await?;

    if response.status >= 400 {
        return Err(HttpError::RequestFailed(format!(
            "GraphQL introspection failed with HTTP {} {}",
            response.status, response.status_text
        )));
    }

    parse_graphql_schema_response(&response.body)
}

pub fn parse_graphql_schema_response(body: &str) -> Result<GraphQLSchema, HttpError> {
    let value: Value = serde_json::from_str(body)
        .map_err(|e| HttpError::RequestFailed(format!("Invalid GraphQL JSON response: {}", e)))?;

    if let Some(errors) = value.get("errors").and_then(Value::as_array) {
        if !errors.is_empty() {
            let message = errors
                .iter()
                .filter_map(|error| error.get("message").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("; ");
            return Err(HttpError::RequestFailed(if message.is_empty() {
                "GraphQL introspection returned errors".to_string()
            } else {
                format!("GraphQL introspection returned errors: {}", message)
            }));
        }
    }

    let schema = value
        .pointer("/data/__schema")
        .ok_or_else(|| HttpError::RequestFailed("Missing data.__schema in response".to_string()))?;

    let query_type = schema
        .pointer("/queryType/name")
        .and_then(Value::as_str)
        .map(str::to_string);
    let mutation_type = schema
        .pointer("/mutationType/name")
        .and_then(Value::as_str)
        .map(str::to_string);
    let subscription_type = schema
        .pointer("/subscriptionType/name")
        .and_then(Value::as_str)
        .map(str::to_string);
    let types = schema
        .get("types")
        .and_then(Value::as_array)
        .map(|types| {
            types
                .iter()
                .filter_map(parse_graphql_schema_type)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    Ok(GraphQLSchema {
        query_type,
        mutation_type,
        subscription_type,
        types,
    })
}

fn parse_graphql_schema_type(value: &Value) -> Option<GraphQLSchemaType> {
    Some(GraphQLSchemaType {
        kind: value.get("kind")?.as_str()?.to_string(),
        name: value.get("name")?.as_str()?.to_string(),
        description: optional_string(value.get("description")),
        fields: value
            .get("fields")
            .and_then(Value::as_array)
            .map(|fields| fields.iter().filter_map(parse_graphql_field).collect())
            .unwrap_or_default(),
        input_fields: value
            .get("inputFields")
            .and_then(Value::as_array)
            .map(|fields| {
                fields
                    .iter()
                    .filter_map(parse_graphql_input_value)
                    .collect()
            })
            .unwrap_or_default(),
        enum_values: value
            .get("enumValues")
            .and_then(Value::as_array)
            .map(|values| values.iter().filter_map(parse_graphql_enum_value).collect())
            .unwrap_or_default(),
        possible_types: value
            .get("possibleTypes")
            .and_then(Value::as_array)
            .map(|types| types.iter().filter_map(parse_graphql_type_ref).collect())
            .unwrap_or_default(),
    })
}

fn parse_graphql_field(value: &Value) -> Option<GraphQLField> {
    Some(GraphQLField {
        name: value.get("name")?.as_str()?.to_string(),
        description: optional_string(value.get("description")),
        args: value
            .get("args")
            .and_then(Value::as_array)
            .map(|args| args.iter().filter_map(parse_graphql_input_value).collect())
            .unwrap_or_default(),
        field_type: parse_graphql_type_ref(value.get("type")?)?,
        is_deprecated: value
            .get("isDeprecated")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        deprecation_reason: optional_string(value.get("deprecationReason")),
    })
}

fn parse_graphql_input_value(value: &Value) -> Option<GraphQLInputValue> {
    Some(GraphQLInputValue {
        name: value.get("name")?.as_str()?.to_string(),
        description: optional_string(value.get("description")),
        value_type: parse_graphql_type_ref(value.get("type")?)?,
        default_value: optional_string(value.get("defaultValue")),
    })
}

fn parse_graphql_enum_value(value: &Value) -> Option<GraphQLEnumValue> {
    Some(GraphQLEnumValue {
        name: value.get("name")?.as_str()?.to_string(),
        description: optional_string(value.get("description")),
        is_deprecated: value
            .get("isDeprecated")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        deprecation_reason: optional_string(value.get("deprecationReason")),
    })
}

fn parse_graphql_type_ref(value: &Value) -> Option<GraphQLTypeRef> {
    Some(GraphQLTypeRef {
        kind: value.get("kind")?.as_str()?.to_string(),
        name: optional_string(value.get("name")),
        of_type: value.get("ofType").and_then(|of_type| {
            if of_type.is_null() {
                None
            } else {
                parse_graphql_type_ref(of_type).map(Box::new)
            }
        }),
    })
}

fn optional_string(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_str).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn upload_binary_and_multipart_preserve_wire_bytes() {
        use crate::uploads::UploadPart;
        use axum::{body::Bytes, routing::any, Router};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let app = Router::new().route(
            "/",
            any(|headers: header::HeaderMap, body: Bytes| async move {
                axum::Json(serde_json::json!({
                    "content_type": headers[header::CONTENT_TYPE].to_str().unwrap(),
                    "custom_header": headers["x-fixture"].to_str().unwrap(),
                    "hex": hex::encode(body),
                }))
            }),
        );
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let payload = Bytes::from_static(&[0x00, 0xFF, 0x80, b'\r', b'\n', 0x01]);
        let mut config: RequestConfig = serde_json::from_value(serde_json::json!({
            "url": format!("http://{address}"), "method": "POST", "body_type": "none",
            "headers": [{"key":"x-fixture","value":"test"}]
        }))
        .unwrap();
        let response =
            send_request_with_upload(&config, None, Some(UploadBody::Binary(payload.clone())))
                .await
                .unwrap();
        assert_eq!(response.status, 200);
        let wire: Value = serde_json::from_str(&response.body).unwrap();
        assert_eq!(wire["content_type"], "application/octet-stream");
        assert_eq!(wire["custom_header"], "test");
        assert_eq!(wire["hex"], hex::encode(&payload));

        config.body_type = BodyType::FormData;
        config.body =
            r#"[{"key":"note","value":"fixture"},{"key":"skip","value":"off","enabled":false}]"#
                .into();
        config.headers.push(KeyValue {
            key: "Content-Type".into(),
            value: "invalid/boundary".into(),
            enabled: true,
        });
        let response = send_request_with_upload(
            &config,
            None,
            Some(UploadBody::Multipart(vec![UploadPart {
                field: "attachment".into(),
                name: "fixture.bin".into(),
                bytes: payload.clone(),
            }])),
        )
        .await
        .unwrap();
        assert_eq!(response.status, 200);
        let wire: Value = serde_json::from_str(&response.body).unwrap();
        assert_eq!(wire["custom_header"], "test");
        let boundary = wire["content_type"]
            .as_str()
            .unwrap()
            .strip_prefix("multipart/form-data; boundary=")
            .unwrap();
        let bytes = hex::decode(wire["hex"].as_str().unwrap()).unwrap();
        let expected = [
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"note\"\r\n\r\nfixture\r\n").into_bytes(),
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"attachment\"; filename=\"fixture.bin\"\r\nContent-Type: application/octet-stream\r\n\r\n").into_bytes(),
            payload.to_vec(),
            format!("\r\n--{boundary}--\r\n").into_bytes(),
        ].concat();
        assert_eq!(bytes, expected);
        server.abort();
    }

    #[tokio::test]
    async fn multipart_redirects_replay_the_same_body_and_framing() {
        use crate::uploads::UploadPart;
        use axum::{body::Bytes, http, routing::any, Router};

        let captured = Arc::new(Mutex::new(Vec::new()));
        let app = Router::new().route(
            "/:status",
            any({
                let captured = captured.clone();
                move |method: http::Method,
                      uri: http::Uri,
                      headers: http::HeaderMap,
                      body: Bytes| {
                    let captured = captured.clone();
                    async move {
                        assert!(headers.get_all(http::header::CONTENT_LENGTH).iter().count() <= 1);
                        assert!(headers.get_all(http::header::CONTENT_TYPE).iter().count() <= 1);
                        assert!(!headers.contains_key(http::header::TRANSFER_ENCODING));
                        let content_type = headers.get(http::header::CONTENT_TYPE).cloned();
                        let content_length = headers.get(http::header::CONTENT_LENGTH).cloned();
                        captured
                            .lock()
                            .unwrap()
                            .push((method, content_type, content_length, body));
                        let status = uri.path().trim_start_matches('/');
                        if status == "target" {
                            return (http::StatusCode::OK, [("x-test-target", "ok")]);
                        }
                        (
                            http::StatusCode::from_bytes(status.as_bytes()).unwrap(),
                            [("location", "/target")],
                        )
                    }
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let payload = Bytes::from_static(&[0x00, 0xFE, 0xFF, 0x0D, 0x0A]);
        let make_upload = || {
            Some(UploadBody::Multipart(vec![UploadPart {
                field: "attachment".into(),
                name: "test.bin".into(),
                bytes: payload.clone(),
            }]))
        };
        let mut config: RequestConfig = serde_json::from_value(serde_json::json!({
            "url":base,"method":"POST","body_type":"form_data",
            "body":r#"[{"key":"project","value":"synthetic"}]"#
        }))
        .unwrap();

        for status in [307, 308] {
            config.url = format!("{base}/{status}");
            for upload in [make_upload(), None] {
                let has_file = upload.is_some();
                if !has_file {
                    config.headers = [
                        ("Content-Length", "13"),
                        ("Content-Type", "wrong/boundary"),
                        ("Transfer-Encoding", "chunked"),
                    ]
                    .into_iter()
                    .map(|(key, value)| KeyValue {
                        key: key.into(),
                        value: value.into(),
                        enabled: true,
                    })
                    .collect();
                }
                let response = send_request_with_upload(&config, None, upload)
                    .await
                    .unwrap();
                assert_eq!(response.status, 200);
                config.headers.clear();
                let hits = std::mem::take(&mut *captured.lock().unwrap());
                assert_eq!(hits.len(), 2);
                assert_eq!(hits[0], hits[1], "{status} must replay identical bytes");
                assert_eq!(hits[0].0, http::Method::POST);
                assert!(hits[0]
                    .1
                    .as_ref()
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .starts_with("multipart/form-data; boundary="));
                assert_eq!(
                    hits[0].2.as_ref().unwrap().to_str().unwrap(),
                    hits[0].3.len().to_string()
                );
                assert!(hits[0]
                    .3
                    .windows(b"synthetic".len())
                    .any(|window| window == b"synthetic"));
                assert_eq!(
                    hits[0]
                        .3
                        .windows(payload.len())
                        .any(|window| window == payload.as_ref()),
                    has_file
                );
            }
        }

        for (status, method, redirected_method) in [
            (301, HttpMethod::POST, http::Method::GET),
            (302, HttpMethod::POST, http::Method::GET),
            (303, HttpMethod::POST, http::Method::GET),
            (303, HttpMethod::HEAD, http::Method::HEAD),
        ] {
            config.url = format!("{base}/{status}");
            config.method = method;
            let response = send_request_with_upload(&config, None, make_upload())
                .await
                .unwrap();
            assert_eq!(response.status, 200);
            let hits = std::mem::take(&mut *captured.lock().unwrap());
            assert_eq!(hits.len(), 2);
            assert!(
                !hits[0].3.is_empty(),
                "the initial request has its multipart body"
            );
            assert_eq!(hits[1].0, redirected_method);
            assert!(hits[1].1.is_none());
            assert!(hits[1].3.is_empty(), "{status} must not replay payload");
        }

        config.url = format!("{base}/307");
        config.method = HttpMethod::POST;
        config.settings.follow_redirects = false;
        let response = send_request_with_upload(&config, None, make_upload())
            .await
            .unwrap();
        assert_eq!(response.status, 307);
        let hits = std::mem::take(&mut *captured.lock().unwrap());
        assert_eq!(hits.len(), 1);
        assert!(hits[0]
            .3
            .windows(payload.len())
            .any(|window| window == payload.as_ref()));
        server.abort();
    }

    #[test]
    fn multipart_replay_budget_covers_concurrent_senders_and_is_released() {
        let budget = Arc::new(tokio::sync::Semaphore::new(8));
        let first = reserve_multipart_replay(budget.clone(), 5).unwrap();
        assert!(reserve_multipart_replay(budget.clone(), 4).is_err());
        let second = reserve_multipart_replay(budget.clone(), 3).unwrap();
        drop(first);
        assert!(reserve_multipart_replay(budget.clone(), 5).is_ok());
        drop(second);
    }

    #[tokio::test]
    async fn multipart_replay_limit_rejects_large_text_but_streams_without_redirects() {
        let form =
            || reqwest::multipart::Form::new().text("field", "x".repeat(MULTIPART_REPLAY_LIMIT));
        let error = multipart_request(Client::new().post("http://127.0.0.1"), form(), true)
            .await
            .err()
            .unwrap();
        assert!(error.to_string().contains("redirect replay limit"));
        assert!(
            multipart_request(Client::new().post("http://127.0.0.1"), form(), false)
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn multipart_uses_exact_wire_length_and_only_buffers_for_redirects() {
        for follow in [true, false] {
            for form in [
                reqwest::multipart::Form::new(),
                reqwest::multipart::Form::new().text("note", "line one\nline two"),
            ] {
                let request =
                    multipart_request(Client::new().post("http://127.0.0.1"), form, follow)
                        .await
                        .unwrap()
                        .0
                        .build()
                        .unwrap();
                let wire_length: usize = request.headers()[header::CONTENT_LENGTH]
                    .to_str()
                    .unwrap()
                    .parse()
                    .unwrap();
                let bytes = request.body().unwrap().as_bytes();
                if follow || wire_length == 0 {
                    assert_eq!(bytes.unwrap().len(), wire_length);
                } else {
                    assert!(bytes.is_none());
                }
            }
        }
    }

    #[tokio::test]
    async fn upload_redirect_cannot_send_files_to_another_origin() {
        use axum::{routing::any, Router};
        use std::sync::atomic::{AtomicUsize, Ordering};

        let target = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target_url = format!("http://{}", target.local_addr().unwrap());
        let target_hits = Arc::new(AtomicUsize::new(0));
        let target_app = Router::new().route(
            "/",
            any({
                let target_hits = target_hits.clone();
                move || async move {
                    target_hits.fetch_add(1, Ordering::SeqCst);
                    "target"
                }
            }),
        );
        let target_server =
            tokio::spawn(async move { axum::serve(target, target_app).await.unwrap() });

        let source = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let source_url = format!("http://{}", source.local_addr().unwrap());
        let source_app = Router::new().route(
            "/",
            any(move || async move {
                (
                    axum::http::StatusCode::TEMPORARY_REDIRECT,
                    [("location", target_url)],
                )
            }),
        );
        let source_server =
            tokio::spawn(async move { axum::serve(source, source_app).await.unwrap() });
        let config: RequestConfig = serde_json::from_value(serde_json::json!({
            "url":source_url,"method":"GET","body_type":"none"
        }))
        .unwrap();
        let response = send_request_with_upload(
            &config,
            None,
            Some(UploadBody::Binary(bytes::Bytes::from_static(b"synthetic"))),
        )
        .await
        .unwrap();
        assert_eq!(response.status, 307);
        assert_eq!(target_hits.load(Ordering::SeqCst), 0);
        assert_eq!(
            send_request_in_session(&config, None).await.unwrap().status,
            200
        );
        assert_eq!(target_hits.load(Ordering::SeqCst), 1);
        let multipart_config = RequestConfig {
            body_type: BodyType::FormData,
            ..config
        };
        let response = send_request_with_upload(
            &multipart_config,
            None,
            Some(UploadBody::Multipart(vec![crate::uploads::UploadPart {
                field: "file".into(),
                name: "test.bin".into(),
                bytes: bytes::Bytes::from_static(b"synthetic"),
            }])),
        )
        .await
        .unwrap();
        assert_eq!(response.status, 307);
        assert_eq!(target_hits.load(Ordering::SeqCst), 1);

        source_server.abort();
        target_server.abort();
    }

    #[tokio::test]
    async fn upload_configuration_errors_are_explicit() {
        let mut config: RequestConfig = serde_json::from_value(serde_json::json!({
            "url":"900api://local-example/hello","method":"GET","body_type":"none"
        }))
        .unwrap();
        let result =
            send_request_with_upload(&config, None, Some(UploadBody::Binary(bytes::Bytes::new())))
                .await;
        assert!(result.unwrap_err().to_string().contains("local example"));
        config.url = "http://127.0.0.1:1".into();
        config.body = "not empty".into();
        let result =
            send_request_with_upload(&config, None, Some(UploadBody::Binary(bytes::Bytes::new())))
                .await;
        assert!(result
            .unwrap_err()
            .to_string()
            .contains("empty request body"));
        config.body_type = BodyType::FormData;
        config.auth.auth_type = crate::models::AuthType::AwsSigV4;
        let result =
            send_request_with_upload(&config, None, Some(UploadBody::Multipart(Vec::new()))).await;
        assert!(result.unwrap_err().to_string().contains("AWS SigV4"));
    }

    #[tokio::test]
    async fn private_session_bypasses_and_reset_rotates_cookies() {
        use axum::{routing::get, Router};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let app = Router::new()
            .route(
                "/set",
                get(|| async { ([("set-cookie", "account=one; Path=/")], "ok") }),
            )
            .route(
                "/read",
                get(|headers: axum::http::HeaderMap| async move {
                    headers
                        .get("cookie")
                        .and_then(|value| value.to_str().ok())
                        .unwrap_or_default()
                        .to_owned()
                }),
            );
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let config = |path| -> RequestConfig {
            serde_json::from_value(serde_json::json!({
                "url": format!("{base}/{path}"),
                "method": "GET",
                "body_type": "none",
                "settings": { "use_cookie_jar": true }
            }))
            .unwrap()
        };
        let old = cookie_session();
        let set = config("set");
        let read = config("read");
        send_request_in_session(&set, None).await.unwrap();
        assert_eq!(
            send_request_in_session(&read, Some(&old))
                .await
                .unwrap()
                .body,
            ""
        );
        send_request_in_session(&set, Some(&old)).await.unwrap();
        assert_eq!(
            send_request_in_session(&read, Some(&old))
                .await
                .unwrap()
                .body,
            "account=one"
        );
        assert_eq!(send_request_in_session(&read, None).await.unwrap().body, "");

        reset_cookie_session();
        let fresh = cookie_session();
        assert!(!Arc::ptr_eq(&old, &fresh));
        // A request retaining the old client can finish after the reset.
        send_request_in_session(&set, Some(&old)).await.unwrap();
        assert_eq!(
            send_request_in_session(&read, Some(&fresh))
                .await
                .unwrap()
                .body,
            ""
        );
        server.abort();
    }

    #[test]
    fn redirect_decisions_block_downgrades_and_protect_origins() {
        let secure = url::Url::parse("https://example.test/a").unwrap();
        let same = url::Url::parse("https://example.test/b").unwrap();
        let other = url::Url::parse("https://example.test:444/b").unwrap();
        let downgrade = url::Url::parse("http://example.test/b").unwrap();
        assert!(redirect_allowed(&secure, &same, false));
        assert!(!redirect_allowed(&secure, &other, false));
        assert!(redirect_allowed(&secure, &other, true));
        assert!(!redirect_allowed(&secure, &downgrade, false));
        assert!(!redirect_allowed(&secure, &downgrade, true));
    }

    #[tokio::test]
    async fn redirects_preserve_same_origin_and_stop_sensitive_cross_origin() {
        use axum::{routing::any, Router};
        use std::sync::atomic::{AtomicUsize, Ordering};
        let hits = Arc::new(AtomicUsize::new(0));
        let target = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target_url = format!("http://{}/target", target.local_addr().unwrap());
        let target_hits = hits.clone();
        let target_app = Router::new().route(
            "/target",
            any(move |headers: axum::http::HeaderMap| {
                let target_hits = target_hits.clone();
                async move {
                    target_hits.fetch_add(1, Ordering::SeqCst);
                    assert!(!headers.contains_key("referer"));
                    "ok"
                }
            }),
        );
        let target_task =
            tokio::spawn(async move { axum::serve(target, target_app).await.unwrap() });
        let source = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let source_url = format!("http://{}", source.local_addr().unwrap());
        let app = Router::new()
            .route(
                "/cross",
                any(move || {
                    let url = target_url.clone();
                    async move {
                        (
                            axum::http::StatusCode::TEMPORARY_REDIRECT,
                            [("location", url)],
                        )
                    }
                }),
            )
            .route(
                "/same",
                any(|| async {
                    (
                        axum::http::StatusCode::TEMPORARY_REDIRECT,
                        [("location", "/end")],
                    )
                }),
            )
            .route("/end", any(|| async { "ok" }));
        let source_task = tokio::spawn(async move { axum::serve(source, app).await.unwrap() });
        let mut config: RequestConfig = serde_json::from_value(serde_json::json!({"method":"GET", "url":format!("{source_url}/cross"), "body_type":"none", "headers":[{"key":"x-api-key", "value":"dummy", "enabled":true}]})).unwrap();
        assert_eq!(send_request(&config).await.unwrap().status, 307);
        assert_eq!(hits.load(Ordering::SeqCst), 0);
        config.settings.timeout_ms = 119_000;
        assert_eq!(send_request(&config).await.unwrap().status, 307);
        config.settings.use_cookie_jar = true;
        assert_eq!(send_request(&config).await.unwrap().status, 307);
        config.settings = RequestSettings {
            use_cookie_jar: true,
            ..RequestSettings::default()
        };
        assert_eq!(send_request(&config).await.unwrap().status, 307);
        assert_eq!(hits.load(Ordering::SeqCst), 0);
        config.headers.clear();
        config.auth = serde_json::from_value(serde_json::json!({"auth_type":"api_key", "api_key":"dummy", "api_key_name":"key", "api_key_in":"query"})).unwrap();
        assert_eq!(send_request(&config).await.unwrap().status, 307);
        assert_eq!(hits.load(Ordering::SeqCst), 0);
        config.auth = Default::default();
        config.url = format!("{source_url}/cross?token=dummy");
        assert_eq!(send_request(&config).await.unwrap().status, 307);
        assert_eq!(hits.load(Ordering::SeqCst), 0);
        config.url = format!("{source_url}/same");
        assert_eq!(send_request(&config).await.unwrap().status, 200);
        config.settings.follow_redirects = false;
        assert_eq!(send_request(&config).await.unwrap().status, 307);
        config.settings = RequestSettings::default();
        config.headers.clear();
        config.url = format!("{source_url}/cross");
        assert_eq!(send_request(&config).await.unwrap().status, 200);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        source_task.abort();
        target_task.abort();
    }

    #[tokio::test]
    async fn local_example_serves_real_loopback_and_closes_listener() {
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let address = listener.local_addr().unwrap();
        let response = send_local_example(listener).await.unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(
            serde_json::from_str::<Value>(&response.body).unwrap()["example_source"],
            "local"
        );
        assert!(tokio::net::TcpStream::connect(address).await.is_err());
        tokio::net::TcpListener::bind(address).await.unwrap();
    }

    #[tokio::test]
    async fn cancelling_local_example_closes_listener() {
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let address = listener.local_addr().unwrap();
        let mut request = Box::pin(send_local_example(listener));
        tokio::select! {
            biased;
            result = &mut request => panic!("request unexpectedly finished: {result:?}"),
            _ = tokio::task::yield_now() => {},
        }
        drop(request);
        tokio::net::TcpListener::bind(address).await.unwrap();
    }

    #[tokio::test]
    async fn local_example_ignores_request_credentials_and_rejects_other_methods() {
        let mut config: RequestConfig = serde_json::from_value(serde_json::json!({
            "method": "GET", "url": "900api://local-example/hello", "body_type": "none",
            "headers": [{"key": "bad header", "value": "secret", "enabled": true}],
            "auth": {"auth_type": "bearer", "token": "secret"},
            "settings": {"proxy_url": "invalid proxy", "use_cookie_jar": true}
        }))
        .unwrap();
        assert_eq!(send_request(&config).await.unwrap().status, 200);
        config.method = HttpMethod::POST;
        assert!(send_request(&config)
            .await
            .unwrap_err()
            .to_string()
            .contains("only supports GET"));
    }

    #[test]
    fn test_default_settings_use_shared_client() {
        let client = build_client_for_request(&RequestSettings::default(), false, None);
        assert!(client.is_ok());
    }

    #[test]
    fn test_cookie_settings_use_cookie_client() {
        let settings = RequestSettings {
            use_cookie_jar: true,
            ..RequestSettings::default()
        };
        let client = build_client_for_request(&settings, false, Some(&cookie_session()));
        assert!(client.is_ok());
    }

    #[test]
    fn test_invalid_timeout_is_rejected() {
        let settings = RequestSettings {
            timeout_ms: 0,
            ..RequestSettings::default()
        };
        let err = build_client_for_request(&settings, false, None)
            .unwrap_err()
            .to_string();
        assert!(err.contains("Request timeout"));
    }

    #[test]
    fn test_invalid_proxy_is_rejected() {
        let settings = RequestSettings {
            proxy_url: "not a proxy url".to_string(),
            ..RequestSettings::default()
        };
        let err = build_client_for_request(&settings, false, None)
            .unwrap_err()
            .to_string();
        assert!(err.contains("Invalid proxy URL"));
    }

    #[test]
    fn test_parse_graphql_schema_response() {
        let body = r#"{
          "data": {
            "__schema": {
              "queryType": {"name": "Query"},
              "mutationType": {"name": "Mutation"},
              "subscriptionType": null,
              "types": [
                {
                  "kind": "OBJECT",
                  "name": "Query",
                  "description": "Root query",
                  "fields": [
                    {
                      "name": "country",
                      "description": "Find country",
                      "args": [
                        {
                          "name": "code",
                          "description": "Country code",
                          "type": {
                            "kind": "NON_NULL",
                            "name": null,
                            "ofType": {"kind": "SCALAR", "name": "ID", "ofType": null}
                          },
                          "defaultValue": null
                        }
                      ],
                      "type": {"kind": "OBJECT", "name": "Country", "ofType": null},
                      "isDeprecated": false,
                      "deprecationReason": null
                    }
                  ],
                  "inputFields": null,
                  "interfaces": [],
                  "enumValues": null,
                  "possibleTypes": null
                },
                {
                  "kind": "OBJECT",
                  "name": "Country",
                  "description": null,
                  "fields": [
                    {
                      "name": "name",
                      "description": null,
                      "args": [],
                      "type": {"kind": "SCALAR", "name": "String", "ofType": null},
                      "isDeprecated": false,
                      "deprecationReason": null
                    }
                  ],
                  "inputFields": null,
                  "interfaces": [],
                  "enumValues": null,
                  "possibleTypes": null
                }
              ]
            }
          }
        }"#;

        let schema = parse_graphql_schema_response(body).unwrap();
        assert_eq!(schema.query_type, Some("Query".to_string()));
        assert_eq!(schema.mutation_type, Some("Mutation".to_string()));
        assert_eq!(schema.types.len(), 2);
        assert_eq!(schema.types[0].fields[0].name, "country");
        assert_eq!(
            schema.types[0].fields[0].args[0].value_type.kind,
            "NON_NULL"
        );
    }

    #[test]
    fn test_parse_graphql_schema_response_rejects_errors() {
        let result = parse_graphql_schema_response(
            r#"{"errors":[{"message":"Introspection is disabled"}],"data":null}"#,
        );
        assert!(result.is_err());
        assert!(result
            .unwrap_err()
            .to_string()
            .contains("Introspection is disabled"));
    }
}
