use laravel::Error;
use laravel::db::DatabaseError;
use laravel::http::client;

/// What kind of failure it was. The page and the alerts never show the message, which can hold a
/// secret.
pub fn name(error: &Error) -> &'static str {
    if error.downcast_ref::<DatabaseError>().is_some() {
        return "database error";
    }

    match error.downcast_ref::<client::Error>() {
        Some(client::Error::Connection(_)) => "connection failed",
        Some(client::Error::Status(_)) => "unexpected response",
        Some(_) => "request failed",
        None => "error",
    }
}
