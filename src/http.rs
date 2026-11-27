//! A tiny HTTP abstraction so every network call can be faked in tests.

use std::time::Duration;

use crate::VERSION;

#[derive(Debug, Clone, PartialEq)]
pub struct Response {
    pub status: u16,
    pub body: String,
}

/// Sends one request. `Err` means the request never got an HTTP answer
/// (DNS, refused connection, timeout); HTTP error codes come back as `Ok`.
pub trait Http {
    fn send(&self, method: &str, url: &str, headers: &[(&str, String)], body: Option<&str>, timeout_secs: u64) -> Result<Response, String>;
}

pub fn user_agent() -> String {
    format!("ideaforge/{VERSION} (+https://github.com/munhkuu/ideaforge)")
}

/// The real client, built on `ureq`.
pub struct Ureq;

impl Http for Ureq {
    fn send(&self, method: &str, url: &str, headers: &[(&str, String)], body: Option<&str>, timeout_secs: u64) -> Result<Response, String> {
        let mut req = ureq::request(method, url).timeout(Duration::from_secs(timeout_secs)).set("User-Agent", &user_agent());
        for (k, v) in headers {
            req = req.set(k, v);
        }
        let result = match body {
            Some(b) => req.send_string(b),
            None => req.call(),
        };
        match result {
            Ok(r) => {
                let status = r.status();
                Ok(Response { status, body: r.into_string().map_err(|e| e.to_string())? })
            }
            Err(ureq::Error::Status(status, r)) => Ok(Response { status, body: r.into_string().unwrap_or_default() }),
            Err(ureq::Error::Transport(t)) => Err(t.to_string()),
        }
    }
}

/// A fake client driven by a closure, for tests.
pub struct FnHttp<F>(pub F)
where
    F: Fn(&str, &str, &[(&str, String)], Option<&str>) -> Result<Response, String>;

impl<F> Http for FnHttp<F>
where
    F: Fn(&str, &str, &[(&str, String)], Option<&str>) -> Result<Response, String>,
{
    fn send(&self, method: &str, url: &str, headers: &[(&str, String)], body: Option<&str>, _timeout: u64) -> Result<Response, String> {
        (self.0)(method, url, headers, body)
    }
}

pub fn ok(body: &str) -> Result<Response, String> {
    Ok(Response { status: 200, body: body.to_string() })
}
