//! A response as the text a tab shows: the status line, the headers, the
//! body (JSON laid out, a binary body by its size), then the time and the
//! size. The words are WEEP's own.

use crate::send::{Body, Response};
use std::time::Duration;

/// JSON text laid out two spaces a level, if it is JSON. Keys keep their
/// order and numbers their digits: only the blanks between tokens change.
pub fn pretty_json(text: &str) -> Option<String> {
    serde_json::from_str::<serde::de::IgnoredAny>(text).ok()?;
    let mut out = String::with_capacity(text.len() * 2);
    let mut depth = 0usize;
    let mut chars = text.chars().peekable();
    let indent = |out: &mut String, depth: usize| {
        out.push('\n');
        for _ in 0..depth {
            out.push_str("  ");
        }
    };
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                out.push(c);
                let mut escaped = false;
                for s in chars.by_ref() {
                    out.push(s);
                    if escaped {
                        escaped = false;
                    } else if s == '\\' {
                        escaped = true;
                    } else if s == '"' {
                        break;
                    }
                }
            }
            '{' | '[' => {
                while chars.peek().is_some_and(|n| n.is_whitespace()) {
                    chars.next();
                }
                let close = if c == '{' { '}' } else { ']' };
                if chars.peek() == Some(&close) {
                    chars.next();
                    out.push(c);
                    out.push(close);
                } else {
                    out.push(c);
                    depth += 1;
                    indent(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                indent(&mut out, depth);
                out.push(c);
            }
            ',' => {
                out.push(c);
                indent(&mut out, depth);
            }
            ':' => out.push_str(": "),
            c if c.is_whitespace() => {}
            c => out.push(c),
        }
    }
    Some(out)
}

/// `0 bytes`, `1 byte`, `1.5 KB`, `2.0 MB`.
pub fn size_words(bytes: u64) -> String {
    match bytes {
        1 => "1 byte".into(),
        0..=1023 => format!("{bytes} bytes"),
        1024..=1_048_575 => format!("{:.1} KB", bytes as f64 / 1024.0),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

/// `12 ms`, `1.25 s`.
pub fn time_words(time: Duration) -> String {
    if time < Duration::from_secs(1) {
        format!("{} ms", time.as_millis())
    } else {
        format!("{:.2} s", time.as_secs_f64())
    }
}

/// The response as text.
pub fn shown(response: &Response) -> String {
    let mut out = String::new();
    for url in &response.redirects {
        out.push_str(&format!("Redirected from {url}\n"));
    }
    out.push_str(&format!("{} {}", response.version, response.status));
    if !response.reason.is_empty() {
        out.push(' ');
        out.push_str(&response.reason);
    }
    out.push('\n');
    for (name, value) in &response.headers {
        out.push_str(&format!("{name}: {value}\n"));
    }
    out.push('\n');
    match &response.body {
        Body::Empty => {}
        Body::Text { text, json } => {
            let laid = json.then(|| pretty_json(text)).flatten();
            let text = laid.as_deref().unwrap_or(text);
            out.push_str(text);
            if !text.ends_with('\n') {
                out.push('\n');
            }
            out.push('\n');
        }
        Body::Binary { len } => {
            out.push_str(&format!(
                "(a binary body of {}, not shown)\n\n",
                size_words(*len)
            ));
        }
    }
    if response.truncated {
        out.push_str(&format!(
            "(the body is cut at {})\n",
            size_words(response.size)
        ));
    }
    out.push_str(&format!(
        "{}, {}\n",
        time_words(response.elapsed),
        size_words(response.size)
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_is_laid_out_without_changing_a_token() {
        assert_eq!(
            pretty_json(r#"{"b":1,"a":[1.50,{"x":"a,b:{}\"]"}],"e":{},"l":[ ],"n":null,"big":123456789012345678901234567890}"#)
                .unwrap(),
            "{\n  \"b\": 1,\n  \"a\": [\n    1.50,\n    {\n      \"x\": \"a,b:{}\\\"]\"\n    }\n  ],\n  \"e\": {},\n  \"l\": [],\n  \"n\": null,\n  \"big\": 123456789012345678901234567890\n}"
        );
        assert_eq!(pretty_json("  7 ").unwrap(), "7");
        assert_eq!(pretty_json("{\n  \"a\": 1\n}").unwrap(), "{\n  \"a\": 1\n}");
        assert!(pretty_json("{").is_none());
        assert!(pretty_json("plain").is_none());
    }

    #[test]
    fn a_response_as_text() {
        let mut response = Response {
            version: "HTTP/1.1".into(),
            status: 200,
            reason: "OK".into(),
            headers: vec![("content-type".into(), "application/json".into())],
            body: Body::Text {
                text: "{\"a\":1}".into(),
                json: true,
            },
            elapsed: Duration::from_millis(12),
            size: 7,
            truncated: false,
            redirects: vec!["http://a/".into()],
        };
        assert_eq!(
            shown(&response),
            "Redirected from http://a/\nHTTP/1.1 200 OK\ncontent-type: application/json\n\n{\n  \"a\": 1\n}\n\n12 ms, 7 bytes\n"
        );
        response.redirects.clear();
        response.body = Body::Binary { len: 2048 };
        response.size = 2048;
        response.elapsed = Duration::from_millis(1250);
        response.truncated = true;
        assert_eq!(
            shown(&response),
            "HTTP/1.1 200 OK\ncontent-type: application/json\n\n(a binary body of 2.0 KB, not shown)\n\n(the body is cut at 2.0 KB)\n1.25 s, 2.0 KB\n"
        );
        response.body = Body::Empty;
        response.truncated = false;
        response.size = 0;
        response.status = 204;
        response.reason = "No Content".into();
        assert!(shown(&response).ends_with("\n\n1.25 s, 0 bytes\n"));
        assert_eq!(size_words(1), "1 byte");
        assert_eq!(size_words(3 * 1_048_576), "3.0 MB");
    }
}
