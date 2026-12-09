# Handling dependency advisories and yanked crates

`cargo audit --deny warnings` runs in `just lint` and in the CI
`dependency-policy` job, whose failure also fails `ci-gate`. A new RustSec
advisory or a yanked release in `Cargo.lock` therefore breaks `main` and every
open pull request at once, even though no one changed the code. This page
describes how to restore it.

## Policy: fix it in a separate pull request

Fix the advisory in its own pull request, branched from `main`, even when you
hit it while working on a feature branch.

- Do not bump the affected crate in your feature branch. A lockfile fix inside a
  feature pull request waits for that feature's review, while every other pull
  request stays red; it also mixes a security-relevant `Cargo.lock` diff into an
  unrelated change, where reviewers are less likely to check it.
- Leave your feature pull request as it is. Its `dependency-policy` failure is
  expected until the advisory fix lands on `main`. Then update your branch from
  `main` and CI turns green again.
- Before opening the fix, check the open pull requests: someone may already have
  opened one, or Renovate may have opened an update that contains the fix.

## Why `cargo update` may not pick up the fix

`.cargo/config.toml` sets `global-min-publish-age = "7 days"`: the resolver
ignores registry versions published less than 7 days ago, as a supply-chain
safeguard. A fix for a fresh advisory is often younger than that, so
`cargo update -p <crate>` silently keeps the vulnerable version
("Locking 0 packages ... as of 7 days ago").

Check the release dates on the crate's page on crates.io
(`https://crates.io/crates/<crate>/versions`).

## Procedure

1. Run `cargo audit` and note each affected crate, its locked version, and the
   first fixed version (the `Solution` line).
2. Create a branch from `main`.
3. Update the crate.
   - If the fixed version is at least 7 days old:

     ```sh
     cargo update -p <crate> --precise <fixed-version>
     ```

   - If it is younger, either wait until it is 7 days old, or take it now with
     the age check overridden:

     ```sh
     CARGO_RESOLVER_INCOMPATIBLE_PUBLISH_AGE=allow cargo update -p <crate> --precise <fixed-version>
     ```

     Take it now when the advisory affects how Graphcal uses the crate, or when
     the failing audit blocks work on `main` (a yanked release does this
     regardless of impact).
4. Repeat the update for the other lockfiles that contain the crate:
   `fuzz/Cargo.lock` (add `--manifest-path fuzz/Cargo.toml`) and
   `internals/pipeline-layers/Cargo.lock`
   (add `--manifest-path internals/pipeline-layers/Cargo.toml`).
   Find them with `rg -l 'name = "<crate>"' --glob Cargo.lock`.
5. Review the whole `Cargo.lock` diff. With the override, the age check is off
   for every crate that the update re-resolves, including transitive
   dependencies, so the diff may contain more than the one crate. Revert or
   narrow anything you did not intend to take.
6. Run `cargo audit --deny warnings` (and
   `cargo audit --deny warnings --file internals/pipeline-layers/Cargo.lock`
   when you changed that lockfile), then `just lint` and `just test`.
7. Open the pull request. In the description, name the advisory IDs or the
   yanked versions, the version you moved to, and whether you used the override
   (and why). Examples: #2424 (wasmi, yanked releases) and #2430
   (pin-project-lite, yanked release).

## When no fixed version exists

If there is no fixed release, or the fix is not semver-compatible and the crate
comes through a dependency you cannot upgrade yet, add an ignore entry instead:

- in `.cargo/audit.toml` for `cargo audit`, and in `deny.toml` when
  `cargo deny` also reports it;
- with a reason that explains why Graphcal is not affected (or how much), and a
  `TODO(#NNN)` pointing at a tracking issue for removing the entry.

Never add an ignore entry only to unblock CI while a fixed version exists.

## After a full `cargo update`

A full `cargo update` (without `-p` or `--workspace`) re-resolves every
dependency with the age check on. It moves a version you took with the
override back to an older, possibly vulnerable one if that version is still
younger than 7 days. Run `cargo audit` after it and check that
earlier advisory fixes are still in `Cargo.lock`.
