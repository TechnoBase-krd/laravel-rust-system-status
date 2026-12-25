use std::collections::BTreeMap;

use laravel::Application;
use laravel::console::{Console, command};

use crate::config::settings;
use crate::registry::registry;

/// Show which component every route counts for.
#[command("status:routes")]
async fn routes(
    /// Only the routes of this component.
    #[arg(long)]
    component: Option<String>,
    /// Only the routes that no rule matches.
    #[arg(long)]
    fallback: bool,
    app: &Application,
    console: &mut Console,
) -> laravel::Result<()> {
    let (registry, settings) = (registry().await?, settings());
    let (mut rows, mut totals) = (Vec::new(), BTreeMap::<String, usize>::new());
    for route in app.routes().iter() {
        let counted = registry.component_of(&route.uri).unwrap_or_else(|| "(ignored)".into());
        *totals.entry(counted.clone()).or_default() += 1;
        let is_fallback = settings.fallback.iter().any(|(_, known)| *known == counted);
        if component.as_ref().is_some_and(|only| *only != counted) || (fallback && !is_fallback) {
            continue;
        }
        let methods: Vec<_> = route.methods.iter().map(ToString::to_string).collect();
        rows.push([counted, methods.join("|"), route.uri.clone()]);
    }
    rows.sort_by(|one, other| (&one[0], &one[2]).cmp(&(&other[0], &other[2])));

    console.table(["Component", "Method", "URI"], rows);
    console.table(
        ["Component", "Routes"],
        totals
            .into_iter()
            .map(|(component, count)| [component, count.to_string()]),
    );

    Ok(())
}
