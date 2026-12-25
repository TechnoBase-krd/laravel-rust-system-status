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
names. `cargo update` stays within one minor version.

## Releases

**Releases are automatic.** When the tests of a push to `main` pass, the *Release* workflow
(`.github/workflows/release.yml`) reads the commit messages since the last tag. When they call for a new
version, it writes it into `Cargo.toml` and the changelog, tags it and creates a GitHub Release with
notes:

| Commits since the last release | Next version |
| --- | --- |
| `feat!:` / `fix!:` (any `type!:`) or a `BREAKING CHANGE` line in the body | minor while the version is `0.x`, then major |
| `feat:` | minor, e.g. `v0.2.0` |
| `fix:`, `perf:`, `refactor:`, `revert:`, or a message without a type that changes the code | patch, e.g. `v0.1.1` |
| only `docs:`, `chore:`, `ci:`, `style:`, `test:`, `build:`, or only documentation and tests | no release |

To force a release, open *Actions → Release → Run workflow* and choose `patch`, `minor` or `major`. Never
create or move `v*` tags by hand. The workflow commits the new version to `main`, so run `git pull` before
your next push.

**crates.io.** The workflow also publishes on crates.io when the repository variable
`PUBLISH_TO_CRATES_IO` is `true`. It uses
[trusted publishing](https://crates.io/docs/trusted-publishing), so no token is stored on GitHub. An owner
sets it up once:

1. on crates.io, open the crate's *Settings → Trusted Publishing* and add this repository with the
   workflow `release.yml`;
2. on GitHub, add the variable under *Settings → Secrets and variables → Actions → Variables*.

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

GitHub Actions (`.github/workflows/tests.yml`) runs them for every pull request and every push to `main`,
with the oldest supported Rust and the newest, and checks the links in the documentation.

The tests run on SQLite in memory and need no service. The framework needs a
database driver to compile, and the application chooses it, so build the crate alone with
`cargo check --features database-sqlite`.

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
