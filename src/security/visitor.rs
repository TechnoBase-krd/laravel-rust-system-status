//! The visitor of the current request, for code that has no request at hand.

use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};

use laravel::http::Request;

use crate::StatusUser;
use crate::config::settings;

/// The route that the request matched.
#[derive(Clone, Debug)]
pub struct Matched {
    pub uri: String,
    pub params: Vec<String>,
}

/// What a finished request is judged by.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    pub matched: Option<Matched>,
    pub user: Option<StatusUser>,
    pub session: Option<String>,
    /// The honeypot field of the form has a value.
    pub field_filled: bool,
    /// Canary secrets in the body.
    pub canaries: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Visitor {
    pub ip: IpAddr,
    /// The visitor according to Cloudflare.
    connecting_ip: Option<String>,
    pub country: Option<String>,
    seen: Arc<Mutex<Seen>>,
}

tokio::task_local! {
    static CURRENT: Visitor;
}

impl Visitor {
    pub fn of(request: &Request) -> Self {
        let settings = settings();
        let header = settings.security.logins.country_header.as_deref();

        Self {
            ip: request.ip().to_canonical(),
            connecting_ip: request.header("cf-connecting-ip").map(str::to_owned),
            country: header.and_then(|name| country(request.header(name)?)),
            seen: Arc::default(),
        }
    }

    /// `None` in a job and in a command, so their calls don't count against this server.
    pub fn current() -> Option<Self> {
        CURRENT.try_with(Clone::clone).ok()
    }

    pub async fn scope<T>(self, future: impl Future<Output = T>) -> T {
        CURRENT.scope(self, future).await
    }

    pub fn note(&self, change: impl FnOnce(&mut Seen)) {
        change(&mut self.seen.lock().unwrap_or_else(PoisonError::into_inner));
    }

    pub fn seen(&self) -> Seen {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Cloudflare names another address: this one is a proxy that isn't trusted yet.
    pub fn is_a_proxy(&self) -> bool {
        self.connecting_ip
            .as_deref()
            .and_then(|ip| ip.trim().parse::<IpAddr>().ok())
            .is_some_and(|ip| ip.to_canonical() != self.ip)
    }
}

/// Cloudflare sends XX for an unknown country and T1 for Tor.
fn country(value: &str) -> Option<String> {
    let value = value.trim().to_uppercase();
    let is_code = value.len() == 2 && value.bytes().all(|byte| byte.is_ascii_uppercase());

    (is_code && value != "XX").then_some(value)
}
