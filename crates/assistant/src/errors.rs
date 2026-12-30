//! What went wrong with the AI provider, in words, without the key.

use spark_ai::AiError;

/// AI errors in words for the UI.
pub fn describe(error: &AiError) -> String {
    match error {
        AiError::Http {
            status: status @ (401 | 403),
            message,
        } => format!("The provider didn't accept the API key (HTTP {status}): {message}"),
        AiError::Http {
            status: 404,
            message,
        } => format!("Not found (HTTP 404). Check the base URL and the model. {message}"),
        AiError::Http {
            status: 429,
            message,
        } => format!("Rate limited or out of credit (HTTP 429): {message}"),
        AiError::Network(e) => {
            // reqwest's own message is generic; the innermost cause says what happened.
            let mut cause: &dyn std::error::Error = e;
            while let Some(next) = cause.source() {
                cause = next;
            }
            let host = e
                .url()
                .and_then(|url| Some(format!("{}{}", url.host_str()?, port_suffix(url.port()))))
                .unwrap_or_else(|| "the AI provider".into());
            format!("Couldn't reach {host}: {cause}")
        }
        other => capitalize(&other.to_string()),
    }
}

fn port_suffix(port: Option<u16>) -> String {
    port.map(|p| format!(":{p}")).unwrap_or_default()
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Some providers echo the key in auth errors; it must not reach the UI.
pub fn redact(message: String, key: Option<&str>) -> String {
    match key {
        Some(key) if key.len() >= 8 && message.contains(key) => message.replace(key, "[API key]"),
        _ => message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_errors_readably_without_the_key() {
        let unauthorized = AiError::Http {
            status: 401,
            message: "Incorrect API key provided: sk-proj-abcdefgh".into(),
        };
        let text = redact(describe(&unauthorized), Some("sk-proj-abcdefgh"));
        assert_eq!(
            text,
            "The provider didn't accept the API key (HTTP 401): Incorrect API key provided: [API key]"
        );
        assert_eq!(
            describe(&AiError::Protocol("model list has no `data` array".into())),
            "Unexpected response from the AI provider: model list has no `data` array"
        );
        assert_eq!(redact("short".into(), Some("abc")), "short");
    }
}
