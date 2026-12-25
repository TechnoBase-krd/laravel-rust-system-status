use std::collections::HashMap;

use laravel::db::Json;
use laravel::model::model;
use laravel::time::Timestamp;

/// Planned work. Its components show "Maintenance" between the two times.
#[model]
pub struct StatusMaintenance {
    pub id: i64,
    pub title: String,
    pub message: Option<String>,
    pub components: Json<Vec<String>>,
    pub starts_at: Timestamp,
    pub ends_at: Timestamp,
    pub announced_at: Option<Timestamp>,
    pub ended_at: Option<Timestamp>,
    pub created_by: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl StatusMaintenance {
    pub fn covers(&self, component: &str) -> bool {
        self.components.iter().any(|covered| covered == component)
    }

    pub fn is_active(&self, at: Timestamp) -> bool {
        self.starts_at <= at && self.ends_at > at
    }

    /// The first active window of each component.
    pub async fn active_by_component(at: Timestamp) -> laravel::Result<HashMap<String, Self>> {
        let active = Self::query()
            .filter(Self::starts_at.le(at) & Self::ends_at.gt(at))
            .order_by(Self::starts_at)
            .get()
            .await?;

        let mut by_component = HashMap::new();
        for window in active {
            for component in window.components.iter() {
                by_component.entry(component.clone()).or_insert_with(|| window.clone());
            }
        }

        Ok(by_component)
    }
}
