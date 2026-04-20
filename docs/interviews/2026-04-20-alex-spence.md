# 2026-04-19 Alex Spence

Co-Founder, RenewMap

## Context

* Team size: 12
* Testing: Webapp, data intensive; interactive map. Performance focus. Lots of async processes. Data processing, ETL (Python); Actual own hardware in Canberra. Frontend: WebGL; Fullstack TypeScript monorepo with workspaces with yarn berry deploying to cloudflare workers. Heart of the company is a Postgres database. Funnel of schemas; Not much CPU bound work in CloudFlare. 
A range of high value it/e2e playwright tests - just chrome. Running against a hidden preview deployment on CI. About 30 tests.
Suite of workers tests on top of miniflare authored in vitest. 
Lots of unit tests, mostly around business logic in functions; they tend to get in the way for large scale refactors they tend to do. Anything related the auth. 

* Languages: TypeScript, Python

* Repo shape: Yarn Berry workspaces 

## Pain and Behaviour

* CI pain: about 3 minutes overall - no pain. can't beat flakes still. Limited observability into why flakes happen. 
Trying to deploy an urgent security patch - overhead of 5 minutes; time to production increased. (worker tests). No data yet. 
* CI cost: 50-60$ USD a month / many deploys a day
* Solution attempts: sharding in an attempt to get it faster. blacksmith to speed it up
* Developer impact: Lost efficiency


## Product Reaction

Doesn't solve for a problem that they have

* Comprehension
* Objections
* Correctness - "I still want to run all tests, no matter what - don't trust selection". Maybe just on PRs. Maybe with some confidence based on experience. Not a natural way of thinking about it 
* Comparisons
* Use cases

## Roadmap signal

* Other languages
* E2E/Integration - enable running e2e tests locally; too much friction; not in local setup but in selecting tests manually; can't run all of them locally. Evidence of others using it would help. Other stuff - shadow mode. 

* Linting/Deploys/review - type checks (maybe?) - can say how many routes, features are impacted. Add this as context to the code change. In a minimal way. Add a list of features to test manually. 
Skip deploying - tried to do that via gha globs. REALLY interested in.

* Agents parallelisation
* Correctness

## Pricing and Pilot

* Would LOVE to use it for Playwright
