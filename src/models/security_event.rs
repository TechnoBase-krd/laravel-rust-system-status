use laravel::db::Json;
use laravel::model::model;
use laravel::time::Timestamp;
use serde_json::{Map, Value};

use crate::{SecurityCategory, Severity, texts};

/// One finding: a rule that an address, an account, a signal or a user crossed.
#[model]
pub struct StatusSecurityEvent {
    pub id: i64,
    pub category: SecurityCategory,
    #[column("type")]
    pub kind: String,
    #[default]
    pub severity: Severity,
    pub rule: Option<String>,
    pub ip: Option<String>,
    /// A masked account, a user ("Sara #12") or the last path.
    pub subject: Option<String>,
    pub country: Option<String>,
    #[default]
    pub hits: i64,
    pub window_minutes: Option<i64>,
    pub max: Option<i64>,
    pub details: Option<Json<Map<String, Value>>>,
    pub detected_at: Timestamp,
    pub last_seen_at: Timestamp,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl StatusSecurityEvent {
    pub fn is_critical(&self) -> bool {
        self.severity == Severity::Critical
    }

    pub fn detail(&self, name: &str) -> Option<String> {
        match self.details.as_ref()?.get(name)? {
            Value::Null | Value::Array(_) | Value::Object(_) => None,
            Value::String(text) => Some(text.clone()),
            other => Some(other.to_string()),
        }
    }

    /// One sentence, such as "34 denied requests (401, 403, 419) from 203.0.113.9 in 5 min".
    pub fn describe(&self) -> String {
        texts::text_with(&self.text_key(), &self.values())
    }

    pub fn describe_in_english(&self) -> String {
        texts::english(&self.text_key(), &self.values())
    }

    /// A Font Awesome icon.
    pub fn icon(&self) -> &'static str {
        if self.rule.as_deref() == Some("token.created") {
            return "fa-key";
        }

        match (self.kind.as_str(), self.category) {
            ("scanner_critical" | "injection_critical", _) => "fa-skull-crossbones",
            ("honeypot" | "honeypot_field" | "canary", _) => "fa-spider",
            ("impossible_travel" | "session_country_change", _) => "fa-plane-departure",
            ("record_access", _) => "fa-database",
            ("distributed", _) => "fa-network-wired",
            (_, SecurityCategory::Login) => "fa-user-lock",
            (_, SecurityCategory::Signal) => "fa-coins",
            (_, SecurityCategory::Action) => "fa-user-shield",
            ("scanner", _) => "fa-bug",
            ("injection", _) => "fa-syringe",
            ("scanner_tools", _) => "fa-robot",
            ("rate_limited", _) => "fa-gauge-high",
            _ => "fa-shield-halved",
        }
    }

    fn text_key(&self) -> String {
        let key = format!("status_security_{}", self.kind);
        // A change that the application reports has its own sentence...
        if let (true, Some(rule)) = (self.kind == "action", &self.rule) {
            let own = format!("{key}_{}", rule.replace('.', "_"));
            if texts::find(&own).is_some() {
                return own;
            }
        }
        if texts::find(&key).is_some() {
            return key;
        }
        if self.kind.ends_with("_critical") {
            return "status_security_critical".into();
        }

        format!("status_security_{}", self.category.key())
    }

    fn values(&self) -> Vec<(&str, String)> {
        let number = |value: Option<i64>| value.map(|value| value.to_string());
        let text = |value: &Option<String>| value.clone().unwrap_or_else(|| "?".into());
        let mut values = vec![
            ("status", self.detail("status").unwrap_or_default()),
            ("ips", self.detail("ips").unwrap_or_default()),
            ("hits", self.hits.to_string()),
            (
                "minutes",
                number(self.window_minutes)
                    .or_else(|| self.detail("minutes"))
                    .unwrap_or_default(),
            ),
            ("max", number(self.max).unwrap_or_default()),
            ("ip", text(&self.ip)),
            ("subject", text(&self.subject)),
            ("rule", self.rule.clone().unwrap_or_else(|| self.kind.clone())),
            ("country", text(&self.country)),
        ];
        for name in self.details.iter().flat_map(|details| details.keys()) {
            if !values.iter().any(|(known, _)| known == name)
                && let Some(value) = self.detail(name)
            {
                values.push((name, value));
            }
        }

        values
    }
}
