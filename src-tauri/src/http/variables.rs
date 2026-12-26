use crate::models::{AuthConfig, EnvironmentVariable, KeyValue};
use std::collections::HashMap;

const MAX_EXPANDED_BYTES: usize = 32 * 1024 * 1024;
const MAX_EXPANSION_WORK: usize = 160 * 1024 * 1024;
const LIMIT_ERROR: &str = "Variable expansion exceeds the request byte or work limit";

pub struct Resolver<'a> {
    map: HashMap<&'a str, &'a str>,
    bytes: usize,
    work: usize,
}

impl<'a> Resolver<'a> {
    pub fn new(variables: &'a [EnvironmentVariable]) -> Self {
        Self {
            map: variables
                .iter()
                .filter(|v| v.enabled)
                .map(|v| (v.key.as_str(), v.value.as_str()))
                .collect(),
            bytes: 0,
            work: 0,
        }
    }

    pub fn resolve(&mut self, input: &str) -> Result<String, String> {
        if input.len() > MAX_EXPANDED_BYTES.saturating_sub(self.bytes) {
            return Err(LIMIT_ERROR.into());
        }
        let mut result = input.to_string();
        for _ in 0..5 {
            self.work = self.work.checked_add(result.len()).ok_or(LIMIT_ERROR)?;
            if self.work > MAX_EXPANSION_WORK {
                return Err(LIMIT_ERROR.into());
            }
            let mut out = String::new();
            let mut tail = result.as_str();
            let mut changed = false;
            while let Some(open) = tail.find("{{") {
                let Some(close) = tail[open + 2..].find("}}") else {
                    break;
                };
                let end = open + 2 + close + 2;
                let value = self.map.get(tail[open + 2..end - 2].trim()).copied();
                let segment = value.unwrap_or(&tail[open..end]);
                let needed = out
                    .len()
                    .checked_add(open)
                    .and_then(|n| n.checked_add(segment.len()))
                    .ok_or(LIMIT_ERROR)?;
                if needed > MAX_EXPANDED_BYTES.saturating_sub(self.bytes) {
                    return Err(LIMIT_ERROR.into());
                }
                out.push_str(&tail[..open]);
                out.push_str(segment);
                tail = &tail[end..];
                changed |= value.is_some();
            }
            if tail.len()
                > MAX_EXPANDED_BYTES
                    .saturating_sub(self.bytes)
                    .saturating_sub(out.len())
            {
                return Err(LIMIT_ERROR.into());
            }
            out.push_str(tail);
            result = out;
            if !changed {
                break;
            }
        }
        self.bytes += result.len();
        Ok(result)
    }

    pub fn key_values(&mut self, items: &[KeyValue]) -> Result<Vec<KeyValue>, String> {
        items
            .iter()
            .map(|kv| {
                Ok(KeyValue {
                    key: self.resolve(&kv.key)?,
                    value: self.resolve(&kv.value)?,
                    enabled: kv.enabled,
                })
            })
            .collect()
    }

    pub fn auth(&mut self, auth: &AuthConfig) -> Result<AuthConfig, String> {
        let mut resolved = auth.clone();
        resolved.username = self.resolve(&auth.username)?;
        resolved.password = self.resolve(&auth.password)?;
        resolved.token = self.resolve(&auth.token)?;
        resolved.api_key = self.resolve(&auth.api_key)?;
        resolved.api_key_name = self.resolve(&auth.api_key_name)?;
        resolved.api_key_in = self.resolve(&auth.api_key_in)?;
        resolved.oauth2_access_token = self.resolve(&auth.oauth2_access_token)?;
        resolved.oauth2_token_type = self.resolve(&auth.oauth2_token_type)?;
        resolved.oauth2_refresh_token = self.resolve(&auth.oauth2_refresh_token)?;
        resolved.oauth1_consumer_key = self.resolve(&auth.oauth1_consumer_key)?;
        resolved.oauth1_consumer_secret = self.resolve(&auth.oauth1_consumer_secret)?;
        resolved.oauth1_token = self.resolve(&auth.oauth1_token)?;
        resolved.oauth1_token_secret = self.resolve(&auth.oauth1_token_secret)?;
        resolved.aws_access_key_id = self.resolve(&auth.aws_access_key_id)?;
        resolved.aws_secret_access_key = self.resolve(&auth.aws_secret_access_key)?;
        resolved.aws_region = self.resolve(&auth.aws_region)?;
        resolved.aws_service = self.resolve(&auth.aws_service)?;
        resolved.hawk_id = self.resolve(&auth.hawk_id)?;
        resolved.hawk_key = self.resolve(&auth.hawk_key)?;
        resolved.hawk_algorithm = self.resolve(&auth.hawk_algorithm)?;
        Ok(resolved)
    }
}

#[cfg(test)]
fn resolve_variables(input: &str, vars: &[EnvironmentVariable]) -> String {
    Resolver::new(vars).resolve(input).unwrap()
}
#[cfg(test)]
fn resolve_key_values(items: &[KeyValue], vars: &[EnvironmentVariable]) -> Vec<KeyValue> {
    Resolver::new(vars).key_values(items).unwrap()
}
#[cfg(test)]
fn resolve_auth_config(auth: &AuthConfig, vars: &[EnvironmentVariable]) -> AuthConfig {
    Resolver::new(vars).auth(auth).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expansion_limits_bytes_and_cumulative_work() {
        let vars = vec![EnvironmentVariable {
            key: "x".into(),
            value: "x".repeat(1024 * 1024),
            enabled: true,
        }];
        let mut resolver = Resolver::new(&vars);
        assert!(resolver.resolve(&"{{x}}".repeat(33)).is_err());
        let mut resolver = Resolver::new(&vars);
        for _ in 0..32 {
            assert!(resolver.resolve("{{x}}").is_ok());
        }
        assert!(resolver.resolve("x").is_err());
    }

    #[test]
    fn test_simple_resolution() {
        let vars = vec![EnvironmentVariable {
            key: "baseUrl".to_string(),
            value: "https://api.example.com".to_string(),
            enabled: true,
        }];
        let result = resolve_variables("{{baseUrl}}/users", &vars);
        assert_eq!(result, "https://api.example.com/users");
    }

    #[test]
    fn test_no_variables() {
        let result = resolve_variables("https://example.com", &[]);
        assert_eq!(result, "https://example.com");
    }

    #[test]
    fn test_multiple_variables() {
        let vars = vec![
            EnvironmentVariable {
                key: "host".to_string(),
                value: "api.example.com".to_string(),
                enabled: true,
            },
            EnvironmentVariable {
                key: "port".to_string(),
                value: "8080".to_string(),
                enabled: true,
            },
        ];
        let result = resolve_variables("https://{{host}}:{{port}}/api", &vars);
        assert_eq!(result, "https://api.example.com:8080/api");
    }

    #[test]
    fn test_disabled_variable_not_resolved() {
        let vars = vec![EnvironmentVariable {
            key: "secret".to_string(),
            value: "hidden".to_string(),
            enabled: false,
        }];
        let result = resolve_variables("{{secret}}", &vars);
        assert_eq!(result, "{{secret}}");
    }

    #[test]
    fn test_nested_variables() {
        let vars = vec![
            EnvironmentVariable {
                key: "domain".to_string(),
                value: "example.com".to_string(),
                enabled: true,
            },
            EnvironmentVariable {
                key: "baseUrl".to_string(),
                value: "https://{{domain}}".to_string(),
                enabled: true,
            },
        ];
        let result = resolve_variables("{{baseUrl}}/api", &vars);
        assert_eq!(result, "https://example.com/api");
    }

    #[test]
    fn test_variable_in_header_value() {
        let vars = vec![EnvironmentVariable {
            key: "token".to_string(),
            value: "abc123".to_string(),
            enabled: true,
        }];
        let items = vec![KeyValue {
            key: "Authorization".to_string(),
            value: "Bearer {{token}}".to_string(),
            enabled: true,
        }];
        let resolved = resolve_key_values(&items, &vars);
        assert_eq!(resolved[0].value, "Bearer abc123");
    }

    #[test]
    fn test_variable_in_auth_token() {
        let vars = vec![EnvironmentVariable {
            key: "token".to_string(),
            value: "abc123".to_string(),
            enabled: true,
        }];
        let token_placeholder = format!("{{{{{}}}}}", "token");
        let auth = AuthConfig {
            token: token_placeholder,
            ..AuthConfig::default()
        };
        let resolved = resolve_auth_config(&auth, &vars);
        assert_eq!(resolved.token, "abc123");
    }

    #[test]
    fn test_unresolved_variable_preserved() {
        let result = resolve_variables("{{unknown}}/path", &[]);
        assert_eq!(result, "{{unknown}}/path");
    }
}
