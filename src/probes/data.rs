use laravel::{db, str};

use super::{Checking, Probe, ProbeResult};

/// Runs `SELECT 1` on a database connection.
#[derive(Default)]
pub struct DatabaseProbe {
    connection: Option<String>,
}

impl DatabaseProbe {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn connection(name: &str) -> Self {
        Self {
            connection: Some(name.into()),
        }
    }
}

impl Probe for DatabaseProbe {
    fn name(&self) -> String {
        match &self.connection {
            Some(name) => format!("Database {name}"),
            None => "Database".into(),
        }
    }

    fn run(&self) -> Checking<'_> {
        Box::pin(async move {
            let connection = match &self.connection {
                Some(name) => db::connection(name)?,
                None => db::default_connection()?,
            };
            let answer = connection.query("SELECT 1").scalar::<i32>().await;

            Ok(match answer {
                Ok(_) => ProbeResult::ok(""),
                Err(_) => ProbeResult::outage("Could not connect to the database"),
            })
        })
    }
}

/// Writes a value to a cache store and reads it back.
#[derive(Default)]
pub struct CacheProbe {
    store: Option<String>,
}

impl CacheProbe {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn store(name: &str) -> Self {
        Self {
            store: Some(name.into()),
        }
    }
}

impl Probe for CacheProbe {
    fn name(&self) -> String {
        match &self.store {
            Some(name) => format!("Cache {name}"),
            None => "Cache".into(),
        }
    }

    fn run(&self) -> Checking<'_> {
        Box::pin(async move {
            let store = crate::support::store(self.store.as_deref())?;
            let (key, value) = (format!("status:probe:{}", str::random(12)), str::random(12));
            let read = async {
                store
                    .put(&key, &value, laravel::time::SignedDuration::from_secs(60))
                    .await?;

                store.pull::<String>(&key).await
            }
            .await;

            Ok(match read {
                Ok(Some(read)) if read == value => ProbeResult::ok(""),
                Ok(_) => ProbeResult::outage("The cache did not return what was stored"),
                Err(_) => ProbeResult::outage("Could not reach the cache"),
            })
        })
    }
}

/// Sends `PING` to Redis.
#[cfg(feature = "redis")]
#[derive(Default)]
pub struct RedisProbe {
    connection: Option<String>,
}

#[cfg(feature = "redis")]
impl RedisProbe {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn connection(name: &str) -> Self {
        Self {
            connection: Some(name.into()),
        }
    }
}

#[cfg(feature = "redis")]
impl Probe for RedisProbe {
    fn name(&self) -> String {
        match &self.connection {
            Some(name) => format!("Redis {name}"),
            None => "Redis".into(),
        }
    }

    fn run(&self) -> Checking<'_> {
        Box::pin(async move {
            use laravel::redis::Commands as _;
            let mut connection = laravel::redis::connection(self.connection.as_deref().unwrap_or("default"))?;

            Ok(match connection.ping().await {
                Ok(_) => ProbeResult::ok(""),
                Err(_) => ProbeResult::outage("Could not connect to Redis"),
            })
        })
    }
}
