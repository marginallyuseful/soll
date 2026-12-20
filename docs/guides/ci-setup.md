# CI/CD Setup Guide

Manual steps required to enable the CI/CD pipeline.

## 1. Create the GitHub App "Soll CI"

1. Go to https://github.com/organizations/marginallyuseful/settings/apps/new
2. Name: `Soll CI`
3. Homepage URL: `https://github.com/marginallyuseful/soll`
4. Webhook: uncheck "Active" (we don't need webhooks)
5. Permissions:
   - Repository permissions:
     - Checks: Read & Write
     - Contents: Read & Write
     - Packages: Read & Write
     - Actions: Read-only
   - Subscribe to events: none
6. Where can this app be installed? "Only on this account"
7. Create the app, note the App ID
8. Generate a private key, download the `.pem` file

Install the app on both `marginallyuseful/soll` and `marginallyuseful/homebrew-tap`.

## 2. Create the Homebrew tap repository

1. Create `marginallyuseful/homebrew-tap` on GitHub (private or public)
2. Add a `Formula/` directory with an empty `.gitkeep`
3. Add a README:

```
# Homebrew Tap

brew tap marginallyuseful/tap
brew install soll
```

## 3. Configure the "release" deployment environment

1. Go to https://github.com/marginallyuseful/soll/settings/environments
2. Create environment: `release`
3. Required reviewers: add yourself
4. Deployment branches: "Selected branches" → `main` only

## 4. Add repository secrets

Go to https://github.com/marginallyuseful/soll/settings/secrets/actions

| Secret | Value |
| --- | --- |
| `SOLL_CI_APP_ID` | The GitHub App's App ID |
| `SOLL_CI_APP_KEY` | The GitHub App's private key (full `.pem` contents) |
| npm token | Not needed. Publishing to npmjs.com uses trusted publishing (OIDC), so the repository needs no npm secret. |

## 4a. Set the npm Trusted Publisher

The publish jobs of `ci.yml` use npm trusted publishing (OIDC). Set it once for each published package on npmjs.com (package, Settings, Trusted Publisher):
- Provider: GitHub Actions.
- Organization or user: `marginallyuseful`. Repository: `soll`. Workflow filename: `ci.yml`. Environment: none.
- Allowed actions: `npm publish` (a configuration made after 2026-09-03 allows only `npm stage publish` by default).
- A new configuration must complete its first successful publish within 2 days.

The packages are the native and CLI packages that `.github/actions/publish-npm` generates and each non-private package of `packages/`. The publish jobs run on GitHub-hosted runners: npm trusted publishing does not support self-hosted runners such as Blacksmith.

## 5. Reserve the `@soll` npm scope

```bash
npm login
npm init --scope=@soll
```

Create and publish a placeholder for the scope if not already owned.

## 6. Verify

Push a change to a PR and verify:
- scope-check runs and determines affected artifacts
- build matrix runs for affected targets
- preview check run appears with install instructions

Merge to main and verify:
- dev npm packages published
- dev GitHub prerelease created
- "Soll Release" check run shows with Details link
- Approving the deployment promotes artifacts
