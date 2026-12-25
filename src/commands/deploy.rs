use laravel::console::{Console, command};

use super::{or_dash, parse_time};
use crate::models::StatusDeploy;
use crate::services::deploys::{self, NewDeploy};
use crate::support::time;

/// Record a deploy: a line on the charts, and incidents that start soon after name it.
#[command("status:deploy")]
async fn deploy(
    /// The version or tag. Read from git when it is left out.
    release: Option<String>,
    /// The commit. Read from git when it is left out.
    #[arg(long)]
    commit: Option<String>,
    /// A short note, such as "New checkout".
    #[arg(long)]
    note: Option<String>,
    /// Who deployed. The user of the system when it is left out.
    #[arg(long)]
    by: Option<String>,
    /// When, such as "2026-12-25 14:05". Now when it is left out.
    #[arg(long)]
    at: Option<String>,
    /// List the last deploys.
    #[arg(long)]
    list: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    if list {
        return show(console).await;
    }

    let (version, detected) = if release.is_some() && commit.is_some() {
        (None, None)
    } else {
        deploys::detect().await
    };
    let Some(version) = release.or(version) else {
        console.error("No version was given and git has none. Run `status:deploy 1.8.2`.");
        return Ok(1);
    };
    let deploy = deploys::record(NewDeploy {
        version,
        commit: commit.or(detected),
        note,
        deployed_by: by.or_else(|| std::env::var("USER").ok()),
        deployed_at: at.as_deref().map(parse_time).transpose()?,
    })
    .await?;
    console.info(format!(
        "Deploy {} recorded at {}.",
        deploy.label(),
        time::second(deploy.deployed_at)
    ));

    Ok(0)
}

async fn show(console: &mut Console) -> laravel::Result<u8> {
    let deploys = StatusDeploy::query()
        .order_by(StatusDeploy::deployed_at.desc())
        .order_by(StatusDeploy::id.desc())
        .limit(20)
        .get()
        .await?;
    if deploys.is_empty() {
        console.line("No deploys recorded yet.");
        return Ok(0);
    }

    console.table(
        ["ID", "Version", "Deployed at", "By", "Note", "Worse after"],
        deploys.iter().map(|deploy| {
            let worse: Vec<_> = deploy
                .comparison
                .iter()
                .flat_map(|comparison| comparison.iter())
                .map(|item| item.component.clone())
                .collect();
            let worse = match (deploy.compared_at, worse.is_empty()) {
                (None, _) => "—".to_owned(),
                (_, true) => "no".to_owned(),
                _ => worse.join(", "),
            };

            [
                deploy.id.to_string(),
                deploy.label(),
                time::minute(deploy.deployed_at),
                or_dash(deploy.deployed_by.clone()),
                deploy.note.clone().unwrap_or_default(),
                worse,
            ]
        }),
    );

    Ok(0)
}
