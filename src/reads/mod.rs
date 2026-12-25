//! What the page, the API and the reports show.

pub mod component;
pub mod finding;
mod pdf;
pub mod report;
pub mod summary;
mod timeline;

use laravel::prelude::*;

/// The time that the bars cover.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, Enum)]
pub enum Range {
    #[serde(rename = "1h")]
    Hour,
    #[serde(rename = "24h")]
    Day,
    #[serde(rename = "7d")]
    Week,
    #[default]
    #[serde(rename = "90d")]
    Quarter,
}

impl Range {
    pub const ALL: [Self; 4] = [Self::Hour, Self::Day, Self::Week, Self::Quarter];

    pub fn key(self) -> &'static str {
        match self {
            Self::Hour => "1h",
            Self::Day => "24h",
            Self::Week => "7d",
            Self::Quarter => "90d",
        }
    }
}

fn round(value: f64, places: i32) -> f64 {
    let factor = 10_f64.powi(places);

    (value * factor).round() / factor
}

/// A missing record is a 404.
fn or_404<T>(record: Option<T>) -> laravel::Result<T> {
    record.or_abort(404)
}
