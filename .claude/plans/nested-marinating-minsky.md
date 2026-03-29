# Plan: Add gh-account-aware cloning to RepoFixture

## Context

The `target_repo` integration tests fail because `Personio-Internal/github` is a private repo requiring the `mario-nebl_personio` gh CLI account. Currently `target_repo.rs` doesn't use `RepoFixture` at all — it has a manual path check and panics with setup instructions. The harness (`RepoFixture::ensure`) only supports `git clone` for public repos.

The local machine has two gh accounts: `mario-nebl_personio` (active) and `marionebl`. `gh auth switch --user <name>` toggles between them. `gh repo clone` uses the active account's credentials.

## Approach

Add an optional `gh_account` parameter to `RepoFixture`. When set, the harness switches to that account before cloning via `gh repo clone` instead of `git clone`. Then migrate `target_repo.rs` to use `RepoFixture::ensure`.

### Changes

**1. `crates/integration-tests/src/harness.rs`**

- Add `gh_account: Option<&'static str>` field to `RepoFixture`
- Add `RepoFixture::ensure_with_gh(name, url, commit, gh_account)` constructor that passes the account through
- Keep existing `RepoFixture::ensure(name, url, commit)` unchanged (sets `gh_account: None`)
- In `clone_at`: when `gh_account` is `Some(account)`:
  1. Run `gh auth switch --user <account>` before cloning
  2. Use `gh repo clone <url> <dest> -- --filter=blob:none` instead of `git clone`
  3. Then `git checkout <commit>` as before

**2. `crates/integration-tests/tests/target_repo.rs`**

- Remove the manual `target_repo()` function
- Replace with `RepoFixture::ensure_with_gh("target-repo", "Personio-Internal/github", "<commit>", "mario-nebl_personio")`
- The cache path changes from `tests/.repo-cache/target-repo` to `.repo-cache/target-repo` (matching RepoFixture convention)
- Update file path assertions to use `fixture.root` instead of hardcoded paths

## Critical files

| File | Change |
|------|--------|
| `crates/integration-tests/src/harness.rs` | Add `gh_account` field + `ensure_with_gh` + gh-aware `clone_at` |
| `crates/integration-tests/tests/target_repo.rs` | Migrate to `RepoFixture::ensure_with_gh` |

## Verification

```bash
# Unit tests still pass
cargo run -p xtask -- verify

# Target repo clones and tests pass
cargo nextest run -p integration-tests --run-ignored=all -E 'test(target_repo)'
```
