# Contributing to Graphcal

This page collects the project conventions that contributors run into while
developing. Maintainer procedures and design notes live in `internals/`; the
release procedure is in `RELEASING.md`.

## Pull requests

- Follow `.github/pull_request_template.md`.
- Run `just lint` and `just test` before opening a pull request.

## Dependency advisories and yanked crates

When `cargo audit` fails (in `just lint` or in the CI `dependency-policy` job)
because of a new RustSec advisory or a yanked release, fix it in a separate
pull request branched from `main`, even when you hit it on a feature branch. Do
not bump the crate in your feature branch; update your branch from `main` after
the fix lands.

The fixed release is often younger than the 7-day minimum publish age set in
`.cargo/config.toml`, so a plain `cargo update -p <crate>` may not pick it up.
See `internals/dependency-advisories.md` for the full procedure, including how
to take a younger release and what to review in the `Cargo.lock` diff.
