use crate::http::variables::Resolver;
use crate::models::{AuthConfig, AuthType, EnvironmentVariable, KeyValue, RequestConfig};

pub(super) fn rest_snapshot(
    config: &RequestConfig,
    variables: &[EnvironmentVariable],
) -> Result<(String, String), String> {
    let mut resolver = Resolver::new(variables);
    let mut snapshot = config.clone();
    snapshot.url = scrub_url(&config.url, &config.auth, &mut resolver)?;
    snapshot.settings.proxy_url = scrub_url(
        &config.settings.proxy_url,
        &AuthConfig::default(),
        &mut resolver,
    )?;
    let auth_name = api_key_name(&config.auth, "header", &mut resolver)?;
    scrub_rows(&mut snapshot.headers, &auth_name, &mut resolver)?;
    let auth_name = api_key_name(&config.auth, "query", &mut resolver)?;
    scrub_rows(&mut snapshot.params, &auth_name, &mut resolver)?;
    scrub_auth(&mut snapshot.auth);
    let json = serde_json::to_string(&snapshot).unwrap_or_else(|_| "{}".into());
    Ok((snapshot.url, json))
}

pub(super) fn request_url(
    url: &str,
    auth: &AuthConfig,
    variables: &[EnvironmentVariable],
) -> Result<String, String> {
    scrub_url(url, auth, &mut Resolver::new(variables))
}

fn scrub_url(url: &str, auth: &AuthConfig, resolver: &mut Resolver<'_>) -> Result<String, String> {
    let url = strip_userinfo(url);
    let (url, _) = url.split_once('#').unwrap_or((&url, ""));
    let Some((prefix, query)) = url.split_once('?') else {
        return Ok(url.to_owned());
    };

    let auth_name = api_key_name(auth, "query", resolver)?;
    let mut kept = Vec::new();
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if !is_sensitive(&decode_query_component(key), &auth_name, resolver)?
            || is_template(&decode_query_component(value))
        {
            kept.push(pair);
        }
    }
    let query = kept.join("&");
    if query.is_empty() {
        Ok(prefix.to_owned())
    } else {
        Ok(format!("{prefix}?{query}"))
    }
}

fn decode_query_component(component: &str) -> String {
    // Prepending a fixed key lets the form parser decode both names and values.
    url::form_urlencoded::parse(format!("x={component}").as_bytes())
        .next()
        .map(|(_, value)| value.into_owned())
        .unwrap_or_default()
}

fn api_key_name(
    auth: &AuthConfig,
    location: &str,
    resolver: &mut Resolver<'_>,
) -> Result<String, String> {
    if !matches!(auth.auth_type, AuthType::ApiKey) {
        return Ok(String::new());
    }
    let key_in = resolver.resolve(&auth.api_key_in)?;
    if (key_in == "query") == (location == "query") {
        resolver.resolve(&auth.api_key_name)
    } else {
        Ok(String::new())
    }
}

fn scrub_rows(
    rows: &mut [KeyValue],
    auth_name: &str,
    resolver: &mut Resolver<'_>,
) -> Result<(), String> {
    for row in rows {
        if is_sensitive(&row.key, auth_name, resolver)? && !is_header_template(&row.value) {
            row.value.clear();
            row.enabled = false;
        }
    }
    Ok(())
}

fn is_sensitive(key: &str, auth_name: &str, resolver: &mut Resolver<'_>) -> Result<bool, String> {
    let resolved = resolver.resolve(key)?;
    let equals_auth = !auth_name.is_empty() && resolved.eq_ignore_ascii_case(auth_name);
    let key = resolved
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase();
    Ok(equals_auth
        || matches!(
            key.as_str(),
            "authorization"
                | "proxyauthorization"
                | "auth"
                | "cookie"
                | "setcookie"
                | "key"
                | "code"
                | "sig"
                | "clientassertion"
                | "jwt"
                | "session"
                | "credential"
                | "xamzcredential"
                | "ocpapimsubscriptionkey"
                | "xgoogcredential"
                | "xauth"
        )
        || [
            "token",
            "apikey",
            "secret",
            "password",
            "signature",
            "subscriptionkey",
        ]
        .iter()
        .any(|suffix| key.ends_with(suffix)))
}

fn scrub_auth(auth: &mut AuthConfig) {
    for value in [
        &mut auth.username,
        &mut auth.password,
        &mut auth.token,
        &mut auth.api_key,
        &mut auth.oauth2_access_token,
        &mut auth.oauth2_refresh_token,
        &mut auth.oauth1_consumer_key,
        &mut auth.oauth1_consumer_secret,
        &mut auth.oauth1_token,
        &mut auth.oauth1_token_secret,
        &mut auth.aws_access_key_id,
        &mut auth.aws_secret_access_key,
        &mut auth.hawk_id,
        &mut auth.hawk_key,
    ] {
        if !is_template(value) {
            value.clear();
        }
    }
}

fn is_header_template(value: &str) -> bool {
    if is_template(value) {
        return true;
    }
    value.trim().split_once(' ').is_some_and(|(scheme, token)| {
        ["bearer", "basic"]
            .iter()
            .any(|known| scheme.eq_ignore_ascii_case(known))
            && is_template(token)
    })
}

fn is_template(value: &str) -> bool {
    value
        .trim()
        .strip_prefix("{{")
        .and_then(|value| value.strip_suffix("}}"))
        .is_some_and(|name| !name.trim().is_empty() && !name.contains(['{', '}']))
}

fn strip_userinfo(url: &str) -> String {
    // Work on the unevaluated string so {{variables}} do not get URL-encoded.
    let url = url.trim().replace(['\r', '\n', '\t'], "");
    let start = url
        .find("://")
        .filter(|&scheme| !url[..scheme].contains(['/', '?', '#', '@']))
        .map_or_else(
            || if url.starts_with("//") { 2 } else { 0 },
            |scheme| scheme + 3,
        );
    let start = start + url[start..].len() - url[start..].trim_start_matches(['/', '\\']).len();
    let end = url[start..]
        .find(['/', '\\', '?', '#'])
        .map_or(url.len(), |offset| start + offset);
    let Some(at) = url[start..end].rfind('@') else {
        return url;
    };
    let at = start + at;
    let userinfo = &url[start..at];
    if userinfo.split(':').all(is_template) {
        return url;
    }
    format!("{}{}", &url[..start], &url[at + 1..])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use serde_json::json;
    use std::{path::Path, sync::atomic::AtomicU64, sync::Mutex};

    #[test]
    fn history_credential_templates_survive_without_recording_literal_credentials() {
        let config: RequestConfig = serde_json::from_value(json!({
            "method": "POST",
            "url": "https://literal-user:literal-pass@{{host}}/v1?token=literal-token&filter={{filter}}&%61pi_key=literal-query&client_key=literal-custom&access_token={{session}}#literal-fragment",
            "headers": [
                {"key":"Authorization","value":"literal-auth","enabled":true},
                {"key":"{{cookie_name}}","value":"literal-cookie","enabled":true},
                {"key":"X-API-Key","value":"{{key}}","enabled":true}
            ],
            "params": [
                {"key":"client_key","value":"literal-param","enabled":true},
                {"key":"signature","value":"literal-signature","enabled":true},
                {"key":"query","value":"{{search}}","enabled":true}
            ],
            "body_type": "json",
            "body": "{\"filter\": \"{{search}}\"}",
            "auth": {
                "auth_type":"api_key",
                "api_key_in":"query",
                "api_key_name":"{{auth_field}}",
                "api_key":"literal-key",
                "password":"{{password}}",
                "oauth1_consumer_secret":"literal-oauth"
            },
            "settings":{"proxy_url":"http://literal-proxy:literal-password@example.com:8080"}
        }))
        .unwrap();
        let variables = [
            EnvironmentVariable {
                key: "cookie_name".into(),
                value: "Cookie".into(),
                enabled: true,
            },
            EnvironmentVariable {
                key: "auth_field".into(),
                value: "client_key".into(),
                enabled: true,
            },
            EnvironmentVariable {
                key: "host".into(),
                value: "expanded-secret.test".into(),
                enabled: true,
            },
        ];
        let (url, snapshot) = rest_snapshot(&config, &variables).unwrap();
        assert_eq!(
            url,
            "https://{{host}}/v1?filter={{filter}}&access_token={{session}}"
        );
        assert!(!snapshot.contains("literal-"));
        assert!(!snapshot.contains("expanded-secret"));
        let replay: RequestConfig = serde_json::from_str(&snapshot).unwrap();
        assert_eq!(replay.url, url);
        assert_eq!(replay.body, config.body);
        assert_eq!(replay.auth.password, "{{password}}");
        assert!(replay.auth.api_key.is_empty());
        assert_eq!(replay.settings.proxy_url, "http://example.com:8080");
        assert!(!replay.headers[0].enabled && replay.headers[0].value.is_empty());
        assert!(!replay.headers[1].enabled && replay.headers[1].value.is_empty());
        assert_eq!(replay.headers[2].value, "{{key}}");
        assert!(!replay.params[0].enabled && replay.params[0].value.is_empty());
        assert!(!replay.params[1].enabled && replay.params[1].value.is_empty());
        assert_eq!(replay.params[2].value, "{{search}}");

        let graphql_url = request_url(
            "{{graphql_base}}/graphql?%74oken=literal-graphql&operation={{operation}}",
            &AuthConfig::default(),
            &[],
        )
        .unwrap();
        assert_eq!(
            graphql_url,
            "{{graphql_base}}/graphql?operation={{operation}}"
        );
    }

    #[test]
    fn history_credential_clear_fences_late_normal_and_private_records() {
        use super::super::{clear_history_and_fence, history_generation, record_history};

        let db = Mutex::new(Some(Database::open(Path::new(":memory:")).unwrap()));
        let current = AtomicU64::default();
        let normal = history_generation(&current, false);
        let private = history_generation(&current, true);
        let write = |db: &Database| {
            db.add_history("GET", "https://safe.test", 200, 1, 0)
                .unwrap()
        };
        let count = || {
            db.lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .list_history(100)
                .unwrap()
                .len()
        };

        record_history(&db, &current, normal, write);
        record_history(&db, &current, private, |_| {
            panic!("private history must skip the writer")
        });
        assert_eq!(count(), 1);
        clear_history_and_fence(&db, &current).unwrap();
        record_history(&db, &current, normal, |_| {
            panic!("old history must skip the writer")
        });
        assert_eq!(count(), 0);
        record_history(&db, &current, history_generation(&current, false), write);
        assert_eq!(count(), 1);
    }
}
