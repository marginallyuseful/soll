# Brief: Public Soll Preview Tap

## Problem

CI already builds release-quality CLI binaries and npm packages for every PR
(`build-cli` matrix → `soll-darwin-arm64`, `soll-linux-x64-gnu`,
`soll-linux-arm64-gnu`; `publish-npm` at `npm.pkg.github.com`). But these
artifacts are effectively private:

- The CLI binaries are stored as workflow artifacts only, expiring with the
  run and accessible only to people with repo read access.
- PR npm packages live on GitHub Packages and require a token to install.
- The production Homebrew tap (`marginallyuseful/homebrew-tap`) only ships
  formulae from `main`.

There is no way to hand a non-collaborator a one-line install command for an
experimental build sitting on a PR.

## Desired outcome

A separate, **public** Homebrew tap repo that mirrors PR build artifacts and
exposes them as named formulae, one per PR. After every successful PR build:

```bash
brew install marginallyuseful/soll-preview/soll-pr-123
soll-pr-123 --version
# soll 0.0.0-pr.123.<sha>
```

Multiple PR builds can coexist on a developer's machine because each formula
installs its binary under a PR-qualified name (`soll-pr-123`, `soll-pr-145`).
The production `soll` formula on `marginallyuseful/homebrew-tap` is unaffected.

## Repository layout

New public repo: **`marginallyuseful/homebrew-soll-preview`**.

Homebrew tap convention: `homebrew-<name>` ⇒ `brew tap user/<name>`. So the
git repo is `homebrew-soll-preview` and the user-facing tap name is
`marginallyuseful/soll-preview`.

```
marginallyuseful/homebrew-soll-preview/
  README.md            # auto-updated index of open PR formulae + install snippets
  Formula/
    soll-pr-123.rb     # one file per open PR (head SHA)
    soll-pr-145.rb
    ...
```

GitHub Releases on the same repo hold the binaries:

- Tag `pr-<N>-<short-sha>` per PR commit.
- Marked as **prerelease** so they don't confuse `gh release list --latest`.
- Assets: `soll-macos-arm64`, `soll-linux-x64`, `soll-linux-arm64`
  (same names as the production tap so the formula generator can be reused).

The formula in `Formula/soll-pr-<N>.rb` always points at the **most recent**
commit's release tag for that PR; older commits' releases are pruned by the
cleanup job.

## Naming

Why `soll-pr-<N>` (not `soll@pr<N>` or `soll@<N>`)?

- Homebrew's `formulary.rb` only treats `name@version` as a versioned formula
  when a digit immediately follows `@`. `soll@pr123` would map to class
  `Soll@pr123` (not valid Ruby). `soll@123` works but is opaque.
- `soll-pr-<N>` maps cleanly: class `SollPr<N>`, formula file `soll-pr-<N>.rb`,
  binary installed as `soll-pr-<N>` so multiple PR builds coexist on PATH.
- Trade-off: not a "true" versioned formula, so it isn't `keg_only` and
  doesn't share a `soll` namespace. We accept that — the goal is preview
  installs, not parallel stable versions.

## Scope of mirroring

| Artifact | PR today | After this change |
| --- | --- | --- |
| CLI binary (3 platforms) | workflow artifact only | + GitHub Release on preview tap, formula in `homebrew-soll-preview` |
| `@marginallyuseful/cli` npm | GitHub Packages (auth'd) | unchanged; documented in preview-tap README under "Alternative installs" |
| `@marginallyuseful/native` napi | GitHub Packages (auth'd) | unchanged; same |
| Vercel site preview | check-run on PR | unchanged |

The Homebrew tap is the **public-installable** channel. The npm packages
remain on GHCR (their auth model is fine for the small set of users who can
install from a private registry); the preview tap's README points at them as
an alternative for npx-style install.

## Lifecycle

1. **PR opened / pushed**: existing `build-cli` matrix runs. Then a new
   `publish-homebrew-preview` job (PR-only) uploads the three binaries to the
   preview repo as a release tagged `pr-<N>-<sha>`, generates
   `Formula/soll-pr-<N>.rb` pointing at that release, commits, and pushes. The job
   posts a **`Soll Preview — Homebrew`** check run on the PR with the
   install snippet (matching how `deploy-site-preview` posts a `Soll Preview
   — Site` check). The two npm publish jobs (`publish-npm`,
   `publish-npm-cli`) likewise post **`Soll Preview — npm (native)`** and
   **`Soll Preview — npm (CLI)`** checks containing the GHCR `.npmrc` config
   plus `npm install @marginallyuseful/<pkg>@pr-<N>` snippet, so every
   publishable artifact is one click away in the PR's Checks tab.
2. **PR force-pushed / new commit**: same job overwrites the formula file and
   creates a new release. The previous release for that PR is left in place
   for the daily cleanup job to handle (so two snapshots are temporarily
   installable, mirroring how `publish-npm` keeps recent commits).
3. **PR closed/merged**: a `cleanup-preview-tap` workflow (mirror of
   `cleanup-pr-packages.yml`) removes `Formula/soll-pr-<N>.rb`, deletes all
   `pr-<N>-*` releases, and deletes the matching git tags.
4. **Daily cron**: same cleanup workflow scans for orphaned releases and
   formula files (PR no longer exists, or PR open but commit is older than
   the `keep-recent-commits` threshold) and prunes them.

## CI integration

New job `publish-homebrew-preview` in `.github/workflows/ci.yml`:

- `needs: [scope, check-crates, build-cli]`, gated on
  `github.event_name == 'pull_request'` and `build-cli.result == 'success'`.
- Reuses `.github/actions/publish-homebrew` (generalized — see below).
- Uses the `soll-ci` GitHub App token, with `homebrew-soll-preview` added to
  the app's installation repo list.
- Posts a check run via `gh api repos/.../check-runs` using the same
  GitHub App token (the source repo grants `checks: write` on the job).
  This is intentional parity with `deploy-site-preview`: the same token
  authors all preview-related checks so they cluster under one app in the
  PR UI.

New workflow `.github/workflows/cleanup-preview-tap.yml`:

- Trigger: `pull_request: [closed]` and `schedule: cron "30 6 * * *"` (right
  after the npm cleanup at 06:00 UTC).
- Calls a new `.github/actions/cleanup-homebrew-tap` action that:
  - Lists `Formula/soll-pr-*.rb` files in the preview tap repo.
  - For each, looks up the PR; deletes the formula file + matching releases
    + git tags if PR is closed, or if the embedded short-SHA is older than
    the PR's `keep-recent-commits` most recent commits.

## Generalization of `publish-homebrew`

The existing action hard-codes formula name `soll`, class `Soll`, target
repo `marginallyuseful/homebrew-tap`, and release tag = version. We add
optional inputs so the same action serves both the production and preview
flows without duplication:

| Input | Default | New use |
| --- | --- | --- |
| `formula-name` | `soll` | `soll-pr-<N>` |
| `bin-name` | inherits `formula-name` | `soll-pr-<N>` (binary name on PATH) |
| `release-tag` | inherits `version` | `pr-<N>-<sha>` |
| `prerelease` | `false` | `true` for preview |
| `release-title` | `soll <version>` | `soll PR #<N> @ <sha>` |
| `commit-message` | `soll <version>` | `soll PR #<N> @ <sha>` |

The generated formula's class name is derived from `formula-name` using the
same rule as Homebrew (`-`/`_`/`.`/space → capitalize next char): `soll` →
`Soll`, `soll-pr-123` → `SollPr123`. Existing tests cover the production case
and new tests cover the preview case.

## Out of scope

- **Mirroring napi/cli npm packages to public npm under a preview tag.**
  Doable (publish to public npm with `--tag pr-<N>` and version
  `0.0.0-pr.<N>.<sha>`), but that pollutes the public package's version list
  with churning preview versions and makes `npm view ... versions` noisy for
  end users. The preview tap is the focused public channel; we revisit npm
  mirroring if Homebrew turns out to be insufficient.
- **Windows.** Out of scope for the production tap, out of scope here.
- **Provenance.** Preview binaries are unsigned and explicitly experimental.
  The README warns about this.

## Verification

- `bun test` for `formula.ts` covers preview-mode formula generation.
- A manual smoke run on a draft PR confirms the formula installs:
  `brew tap marginallyuseful/soll-preview && brew install soll-pr-<N> && soll-pr-<N> --version`.
- The cleanup action has unit tests for its planning logic (which formulae +
  releases get deleted) using a stubbed Octokit, mirroring
  `cleanup-npm-packages`.
