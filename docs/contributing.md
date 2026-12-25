# Upgrading and contributing

[← Back to README](../README.md) · [All docs](README.md)

---

## Upgrading

```sh
cargo update -p laravel-rust-system-status
cargo run -- migrate
cargo run -- status:doctor
cargo run -- status:skill --force      # when you installed the skill
```

Read [CHANGELOG.md](../CHANGELOG.md) first. While the version is `0.x`, a new minor version may change
names. To stay on one version, add `tag = ".."` or `rev = ".."` to the dependency.

## Contributing

Issues and pull requests are welcome on
[GitHub](https://github.com/TechnoBase-krd/laravel-rust-system-status). Use
[Conventional Commits](https://www.conventionalcommits.org/) messages (`feat:`, `fix:`, `docs:`, …).

[`.claude/skills/laravel-rust-system-status/SKILL.md`](../.claude/skills/laravel-rust-system-status/SKILL.md)
explains the structure and the rules, for people and for coding agents.

### Checks

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

The tests run on SQLite in memory and need no service. `cargo check` alone fails, because the framework
needs a database driver and the application chooses it; the tests and the demo bring one.

### The demo

```sh
cargo run --example demo -- migrate         # creates target/demo.sqlite
cargo run --example demo                    # http://127.0.0.1:8000/system-status
cargo run --example demo -- schedule:work   # beside it, for live checks
```

`APP_LOCALE=ar` or `ckb` shows it from right to left. Delete `target/demo.sqlite` to start with fresh
sample data: its times are relative to the moment it was filled.

### The dialogs' styles

`public/tailwind.css` is built from the classes in `resources/views` and committed, so applications need
no Node. After changing classes there:

```sh
npm install --no-save tailwindcss @tailwindcss/node @tailwindcss/oxide
node resources/css/build.mjs
```

### Screenshots

They are pictures of the demo at 1440 × 900, and 390 × 844 for the phone. Take them within two minutes of
filling the demo, before the scheduler counts as late.

## License

The MIT License. See [LICENSE](../LICENSE).
