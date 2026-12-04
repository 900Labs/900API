//! POSIX shell cURL export. Inputs remain literal shell arguments.

pub(crate) struct Header<'a> {
    pub key: &'a str,
    pub value: &'a str,
}

pub(crate) struct Request<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub headers: Vec<Header<'a>>,
    pub body: &'a str,
}

fn token(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

pub(crate) fn render(request: &Request<'_>) -> Result<String, &'static str> {
    if !token(request.method) {
        return Err("invalid HTTP method");
    }
    if request.url.contains('\0') || request.body.contains('\0') {
        return Err("URL or body contains NUL");
    }
    let mut command = format!(
        "curl --disable --globoff --proto '=http,https' --request {} --url {}",
        quote(request.method),
        quote(request.url)
    );
    for header in &request.headers {
        if !token(header.key) || header.value.bytes().any(|b| matches!(b, 0 | b'\r' | b'\n')) {
            return Err("invalid HTTP header");
        }
        command.push_str(&format!(
            " --header {}",
            quote(&format!("{}: {}", header.key, header.value))
        ));
    }
    if !request.body.is_empty() {
        command.push_str(&format!(" --data-raw {}", quote(request.body)));
    }
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::process::Command;

    #[test]
    #[cfg(unix)]
    fn preserves_literal_arguments_in_posix_shell() {
        let req = Request {
            method: "M'CUSTOM",
            url: "https://example.test/{{name}}?q='value'",
            headers: vec![Header {
                key: "X-Test",
                value: "a'b; value",
            }],
            body: "@ordinary 'text'\nline",
        };
        let output = render(&req).unwrap();
        let script = format!("curl() {{ printf '%s\\n' \"$@\"; }}\n{}", output);
        let result = Command::new("sh").arg("-c").arg(script).output().unwrap();
        assert!(result.status.success());
        assert_eq!(String::from_utf8(result.stdout).unwrap(), "--disable\n--globoff\n--proto\n=http,https\n--request\nM'CUSTOM\n--url\nhttps://example.test/{{name}}?q='value'\n--header\nX-Test: a'b; value\n--data-raw\n@ordinary 'text'\nline\n");
    }

    #[test]
    fn rejects_invalid_method_header_and_nul() {
        let mut req = Request {
            method: "GET\nPOST",
            url: "https://example.test",
            headers: vec![],
            body: "",
        };
        assert!(render(&req).is_err());
        req.method = "GET";
        req.headers.push(Header {
            key: "@file",
            value: "v",
        });
        assert!(render(&req).is_err());
        req.headers = vec![Header {
            key: "X-Test",
            value: "value\r\nOther: value",
        }];
        assert!(render(&req).is_err());
        req.headers.clear();
        req.body = "a\0b";
        assert!(render(&req).is_err());
    }
}
