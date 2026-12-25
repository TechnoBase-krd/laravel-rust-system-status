use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use laravel::http::Request;

/// Who is asking, and what they may do.
#[derive(Clone, Debug, Default)]
pub struct StatusUser {
    /// What tells users apart, such as `admin:12`.
    pub key: String,
    /// The name on the incidents they post.
    pub name: String,
    pub can_view: bool,
    /// Post incidents, schedule maintenance and unblock addresses.
    pub can_manage: bool,
    /// Whether their sign-ins are checked for a new country or address.
    pub watched: bool,
}

type Answer<'a> = Pin<Box<dyn Future<Output = laravel::Result<Option<StatusUser>>> + Send + 'a>>;

pub(crate) type Access = Arc<dyn for<'a> Fn(&'a Request) -> Answer<'a> + Send + Sync>;

/// An `async fn(&Request) -> laravel::Result<Option<StatusUser>>`.
pub trait AccessRule<'a>: Send + Sync {
    #[doc(hidden)]
    fn ask(&self, request: &'a Request) -> Answer<'a>;
}

impl<'a, F, Fut> AccessRule<'a> for F
where
    F: Fn(&'a Request) -> Fut + Send + Sync,
    Fut: Future<Output = laravel::Result<Option<StatusUser>>> + Send + 'a,
{
    fn ask(&self, request: &'a Request) -> Answer<'a> {
        Box::pin(self(request))
    }
}
