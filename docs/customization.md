# Access, look and translations

[← Back to README](../README.md) · [All docs](README.md)

---

## Access

The page shows details of your infrastructure, so it is closed until you say who may open it:

```rust
status.access(status_user);

async fn status_user(request: &Request) -> laravel::Result<Option<StatusUser>> {
    let Some(admin) = request.user::<Admin>().await? else {
        return Ok(None);                                   // a guest: goes to login_url
    };

    Ok(Some(StatusUser {
        key: format!("admin:{}", admin.id),                // tells users apart
        name: admin.name.clone(),                          // shown on the incidents they post
        can_view: admin.can("view-system-status"),         // your own check; without it 403
        can_manage: admin.can("manage-system-status"),     // incidents, maintenance, unblocking
        watched: true,                                     // check their sign-ins (security)
    }))
}
```

The function runs inside the `web` middleware, so the session and its user are there. Users without
`can_manage` see the page but not the buttons, and the write routes answer 403.

## Look

**Brand colours** with a small stylesheet:

```rust
status.extra_css = vec!["/css/status.css".into()];
```

```css
.sst {
    --sst-accent: #0f766e;     /* numbers, selected range */
    --sst-ok: #16a34a;
    --sst-degraded: #f59e0b;
    --sst-partial: #f97316;
    --sst-major: #dc2626;
    --sst-radius: .5rem;
}
```

The name in the top bar is `brand` (`APP_NAME`). The back button goes to the previous page of the
application, or to `back_url`.

The page is a complete HTML page of its own. It needs nothing from your front end, and it keeps working
when your front end is broken.

## Translations

The crate has every text of the page in English, Arabic (`ar`) and Central Kurdish (`ckb`, also as
`ku`), and shows Arabic and Kurdish from right to left. The language is the one of the request, so set it
in your middleware as for your own pages.

Your labels are translated by your application: the key is the English text.

```json
{
    "Payment gateway": "بوابة الدفع",
    "Integrations": "التكاملات"
}
```

A label without a translation is shown in English, and `status:doctor` lists it. Alerts, webhooks and the
PDF report are always in English.

## Claude Code skill

The crate ships a [Claude Code](https://claude.com/claude-code) skill that teaches the assistant how the
status page works in your application: where components live, how to add a probe or a signal, maintenance
windows, incidents, alerts, and the rules (read-only probes, no secrets in messages).

```sh
cargo run -- status:skill                              # .claude/skills/system-status/SKILL.md
cargo run -- status:skill --path .agents/skills        # another folder of skills
cargo run -- status:skill --force                      # update it after an upgrade
```

Fill in its last section, *This application*, with your components and probes, and commit it. `--force`
replaces the rest and keeps that section.
