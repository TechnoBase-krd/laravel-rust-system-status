use laravel::mail::{self, Message};
use laravel::testing::prelude::*;

use crate::common::{check, create, freeze, probe_answers};

async fn a_bad_day(app: &Application) -> laravel::Result<()> {
    freeze(app);
    probe_answers("database", "outage").await?;
    check(app, 4).await;
    probe_answers("database", "ok").await?;
    check(app, 6).await;

    Ok(())
}

#[laravel::test(app = create)]
async fn the_report_comes_as_a_page_a_table_and_a_pdf(app: Application) -> laravel::Result<()> {
    a_bad_day(&app).await?;
    let get = async |file: &str| {
        app.get(format!("/system-status/reports/{file}"))
            .header("x-role", "viewer")
            .await
    };

    get("2026-12.html")
        .await
        .assert_ok()
        .assert_see("Uptime report")
        .assert_see("December 2026")
        .assert_see("Database")
        .assert_see_html("2026-11.html");
    let csv = get("2026-12.csv").await;
    csv.assert_ok().assert_see("2026-12,platform,database,");
    let pdf = get("2026-12.pdf").await;
    pdf.assert_ok().assert_download("uptime-2026-12.pdf");
    assert!(pdf.bytes().starts_with(b"%PDF-"));
    get("2026-13.html").await.assert_not_found();
    get("2026-12.doc").await.assert_not_found();

    Ok(())
}

#[laravel::test(app = create)]
async fn the_command_prints_and_mails_the_report(app: Application) -> laravel::Result<()> {
    a_bad_day(&app).await?;
    let mail = mail::fake();

    app.command("status:report")
        .await
        .assert_successful()
        .assert_output_contains("Database");
    app.command("status:report --month 2026-12 --format html --mail boss@example.com")
        .await
        .assert_successful();
    assert_eq!(mail.sent::<Message>().len(), 1);
    app.command("status:report --month nonsense").await.assert_failed();

    Ok(())
}
