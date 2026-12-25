use std::path::PathBuf;

use laravel::console::{Console, command};
use laravel::mail::{self, Attachment, Message};

use super::or_dash;
use crate::config::settings;
use crate::engine::rollup::month_of;
use crate::reads::report::{month_before, parse_month, report};
use crate::support::time;

/// Uptime per component in one month against its target.
#[command("status:report")]
async fn monthly_report(
    /// The month as YYYY-MM. This month when it is left out.
    #[arg(long)]
    month: Option<String>,
    /// Report on last month.
    #[arg(long)]
    previous: bool,
    /// table, csv, html or pdf.
    #[arg(long, default_value = "table")]
    format: String,
    /// Write the report to this file.
    #[arg(long)]
    output: Option<PathBuf>,
    /// Mail it to this address. May be repeated.
    #[arg(long)]
    mail: Vec<String>,
    /// Mail it to `reports.mail_to`.
    #[arg(long)]
    send: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    let this_month = month_of(time::today());
    let month = parse_month(month.as_deref().unwrap_or(&this_month));
    let Some(month) = month else {
        console.error("Write the month as `--month 2026-12`.");
        return Ok(1);
    };
    let month = if previous { month_before(time::today()) } else { month };
    let settings = settings();
    let mut to = mail;
    if send {
        to.extend(settings.reports.mail_to.iter().cloned());
    }
    let format = if format == "table" && !to.is_empty() {
        settings.reports.format.clone()
    } else {
        format
    };

    let report = report(month).await?;
    let average = or_dash(report.average_uptime);
    let content = match format.as_str() {
        "table" => {
            console.table(
                [
                    "Group",
                    "Component",
                    "Uptime",
                    "Target",
                    "Outage min",
                    "Maintenance min",
                    "Incidents",
                ],
                report.components.iter().map(|line| {
                    let target = line.target.map(|target| {
                        let mark = if line.met == Some(false) { "✗" } else { "✓" };

                        format!("{target}% {mark}")
                    });

                    [
                        line.group_english.clone(),
                        line.english.clone(),
                        or_dash(line.uptime.map(|uptime| format!("{uptime}%"))),
                        or_dash(target),
                        line.outage_minutes.to_string(),
                        line.maintenance_minutes.to_string(),
                        line.incidents.to_string(),
                    ]
                }),
            );
            console.line(format!(
                "Average uptime: {average}%. Components below their target: {}.",
                report.missed
            ));

            return Ok(0);
        }
        "csv" => report.csv().into_bytes(),
        "html" => report.html(false)?.render()?.to_string().into_bytes(),
        "pdf" => report.pdf(),
        _ => {
            console.error("Unknown format. Use table, csv, html or pdf.");
            return Ok(1);
        }
    };

    if let Some(file) = &output {
        std::fs::write(file, &content)?;
        console.info(format!("Written to {}.", file.display()));
    } else if to.is_empty() {
        if format == "pdf" {
            console.error("Name a file for the PDF with `--output`.");
            return Ok(1);
        }
        console.line(String::from_utf8_lossy(&content));
    }
    if !to.is_empty() {
        let label = &report.month_english;
        mail::to(&to)
            .send(
                Message::new()
                    .subject(format!("{} Uptime report {label}", settings.alerts.prefix).trim())
                    .text(format!(
                        "Uptime report for {label}.\nAverage uptime: {average}%.\nComponents below their target: {}.",
                        report.missed
                    ))
                    .attach(Attachment::from_bytes(
                        content,
                        format!("uptime-{}.{format}", report.month),
                    )),
            )
            .await?;
        console.info(format!("Sent to {}.", to.join(", ")));
    }

    Ok(0)
}
