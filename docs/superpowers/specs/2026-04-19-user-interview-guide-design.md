# User Interview Guide — Early Adopter Conversations

## Overview

30-minute video call guide for qualifying early adopter teams and gathering signal on demand, pricing, and roadmap direction. Designed for a solo interviewer running ~10 calls with warm leads from a LinkedIn post about scoped test selection.

**Goals:** Find pilot teams. Get pricing clarity. Learn what to build next.

**Structure:** Funnel — start with their world, narrow to their pain, introduce soll, test willingness to act.

---

## Interviewer Tips

### Before the call

- Have this guide open but don't read from it. It's a map, not a script.
- Prepare a one-line note about who this person is (role, company if public) so you can skip basic warmup.

### During the call

- **Listen more than you talk.** Aim for 70/30 them/you. Your job is to extract signal, not convince.
- **Ask "why" and "tell me more" liberally.** Surface answers are useless — the gold is two layers down.
- **Never pitch before you've understood their pain.** If you explain soll before understanding their world, you'll get polite nodding instead of honest reactions.
- **Silence is your friend.** When they pause, wait 3 seconds before jumping in. They often fill the silence with the most honest thing they'll say.
- **Avoid leading questions.** "Is your CI slow?" is bad. "Walk me through what happens when you push a PR" is good.
- **Take notes on exact quotes**, not your interpretation. "We burn $4k/month on CI" is 10x more useful than "CI costs are a concern."

### After the call

Spend 5 minutes filling out the scorecard (section 7). Do it immediately while it's fresh.

---

## Section 1: Warm-up & Context (5 min)

**Goal:** Understand who you're talking to and what their world looks like. Track team size, stack, and repo shape — these become your segmentation data later.

**Opening line:**

> "Thanks for taking the time. I'm building a tool that helps scope test runs to only the code affected by a change. Before I talk about that, I'd love to understand your setup and what testing looks like for your team."

**Questions:**

1. "What's your role and how does your team look — how many engineers ship code regularly?"
2. "What does your stack look like? Which test runners are you using?"
   *(Let them talk — note: Jest/Vitest/Bun, monorepo/single, TS/other.)*
3. "Roughly how big is the codebase — ballpark number of source files or packages?"

**Signal to track:**

- **Team size** — teams under 5 may not feel CI pain enough to pay. 10-50 is the sweet spot for early adopters.
- **Runner** — Jest, Vitest, and Bun are v1 targets. If they're on something else, note it but don't dwell.
- **Monorepo vs single-package** — monorepo teams feel the pain more acutely and are likelier pilots.
- **Language mix** — pure TS is ideal. If they have significant non-TS code, note how much.

---

## Section 2: Pain & Current Behavior (8 min)

**Goal:** Understand how much CI/test pain they actually feel and what they've tried. Anchor everything in a concrete recent story — hypotheticals produce garbage data.

**Questions:**

1. "Walk me through what happens when you push a PR — what runs, roughly how long does it take before you can merge?"
2. "Can you think of a recent time where that wait was particularly painful? What happened?"
   *(This is the key story — mine it. What were they trying to do? What got in the way? What did they do about it?)*
3. "Have you tried anything to speed up your test runs — parallelization, sharding, caching, only running certain suites?"
   *(Note what they've tried and what stuck vs. what they abandoned.)*
4. "What does CI cost you today — do you have a rough sense of the monthly bill or how many compute minutes you use?"

**How to probe deeper:**

- If they say "it's fine" — ask "what's fine mean, like 5 minutes or 30?" Quantify.
- If they mention a tool (Nx, Turbo, Bazel) — ask "what does it handle for you, and what's still annoying about it?"
- If they mention flaky tests — note it, but steer back to scope: "aside from flakiness, is the sheer volume of tests being run an issue?"

**Signal:**

| Signal | Strong | Weak |
|--------|--------|------|
| CI wait time | >15 min per PR, blocks merging | <5 min, nobody cares |
| Cost awareness | Knows the bill, has tried to reduce it | "Infra handles that" |
| Prior attempts | Tried sharding/Nx/Turbo, still unsatisfied | Never looked into it |
| Emotional intensity | Frustrated, tells stories unprompted | Shrugs, "it's okay" |
| Developer impact | Devs context-switch, batch PRs to avoid CI | Just wait for it |

---

## Section 3: Product Reaction (7 min)

**Goal:** Show them what soll does (briefly) and gauge genuine interest vs. politeness. You're testing comprehension and objections, not selling.

**Transition line:**

> "So what we're building is a tool that statically analyzes your import graph and figures out which tests are actually affected by the files you changed — then only runs those. It plugs into Jest, Vitest, or Bun with a one-line config change. No runtime tracing, no Bazel migration."

Then pause. Let them react first before explaining more.

**Questions:**

1. "Does that make sense — any questions about how it works?"
2. "What's your gut reaction — does that sound like it would actually help your situation?"
3. "What would worry you about adopting something like this?"
   *(Most important question in this section. Listen hard.)*
4. "If it missed a test it should have run — a false negative — how bad would that be for your team?"
   *(Tests their sensitivity to soll's core safety guarantee.)*

**How to probe deeper:**

- If they say "sounds great" — push: "what would have to be true for you to actually set this up next week?"
- If they raise a concern — don't defend. Say "tell me more about that" and write it down.
- If they compare to something ("isn't that what Nx does?") — ask them to explain the difference they see. Their mental model is data.

**Signal:**

| Signal | Strong | Weak |
|--------|--------|------|
| Comprehension | Gets it immediately, asks sharp technical questions | Confused, needs multiple explanations |
| Objections | Specific and practical ("our tests have side effects") | Vague ("seems complex") |
| False-negative sensitivity | Cares a lot — means they'd trust a tool that guarantees safety | Doesn't care — may not value precision |
| Comparison to alternatives | "We tried X and it didn't do this" | "Can't you just do this with Turbo?" |
| Unprompted use cases | "Oh we could also use this for linting / deploy scoping" | Only engages with what you described |

---

## Section 4: Roadmap Signal (3 min)

**Goal:** Understand what would make soll dramatically more valuable — without leading them toward your existing ideas.

**Transition line:**

> "We're deciding what to build next. I'm curious — if this worked perfectly for your current test setup, where would you want it to go from there?"

Let them talk first. Then, only if they don't go there on their own, use these as **prompts** (pick 1-2 based on what's relevant to their setup, not a checklist):

- "Do you have code in other languages — Kotlin, PHP, Python — where you'd want the same thing?"
  *(Language breadth.)*
- "What about e2e or integration tests — are those a pain point too, or is it mainly unit tests?"
  *(Higher-value use cases.)*
- "Are there other workflows besides testing where knowing 'what's affected' would help — linting, deploys, code review?"
  *(Adjacent use cases.)*
- "Are you running AI coding agents — and if so, does compute become the bottleneck when you run more than one? Like each one needing its own test/build cycle?"
  *(Agent feedback loops — only ask if they seem agent-forward.)*
- "If each agent only had to run the tests and builds relevant to its change — not the full suite — would that let you run more of them in parallel?"
  *(Agent density — follow-up if previous prompt lands.)*

**Signal:**

| Signal | What it tells you |
|--------|-------------------|
| Immediately names another language | Breadth matters — polyglot codebase |
| Talks about e2e/integration pain | Unit tests are "solved enough," bigger pain is upstream |
| Mentions linting/deploys/review | The graph is the product, not just test selection |
| "We cap agents because of CPU/memory" | Direct pain — soll as agent multiplier is a real pitch |
| "Each agent takes X min to verify" | Quantifiable — you can estimate the speedup |
| "We don't run agents in parallel yet" | Aspirational, not current pain — useful for roadmap timing |
| "Honestly just make the current thing rock solid" | They want depth, not breadth — reliability is the feature |

---

## Section 5: Pricing & Pilot Close (5 min)

**Goal:** Figure out willingness to pay and convert interest into a concrete next step. Don't be afraid of this part — they responded to your post, they expect it.

**Transition line:**

> "We're figuring out pricing right now, so I'd genuinely love your input on this."

**Questions:**

1. "If this cut your CI test time by, say, 80% — what would that be worth to your team per month? Just ballpark."
   *(Let them anchor first. Silence after this question is fine — don't rescue them with a number.)*
2. "How do you typically buy dev tools — is it your call, does it go through procurement, is there a budget threshold where it just needs a credit card vs. needs approval?"
   *(Maps their buying process.)*
3. "Would per-seat, per-repo, or usage-based (CI minutes saved) pricing feel most natural to you?"
   *(Don't propose a price — let them tell you what model fits their world.)*

**Then the close:**

> "We're looking for a handful of teams to run this in their real CI for a few weeks — free, no commitment. We'd set it up together, you'd give us feedback, and it helps us make sure it actually works for setups like yours. Would that be interesting?"

- **If yes:** "Great — I'll send you a follow-up with the setup steps. What's the best way to reach you day-to-day?" *(Lock in a channel: Slack connect, email, Discord.)*
- **If maybe:** "Totally fair. What would you need to know before you'd feel comfortable trying it?" *(Surface the real blocker.)*
- **If no:** "Appreciate the honesty. What would have to change for it to be a fit?" *(Still valuable data.)*

**Signal:**

| Signal | Strong | Weak |
|--------|--------|------|
| Willingness to pay | Names a number unprompted | "I'd have to ask" with no follow-up |
| Buying process | "I can expense up to $X" or "I own the tooling budget" | "Procurement takes 6 months" |
| Pricing model preference | Has a clear opinion, explains why | "Whatever" |
| Pilot interest | "When can we start?" | "Send me something and I'll take a look" |
| Channel commitment | Gives you Slack/direct contact | "Just email me" (lower urgency) |

---

## Section 6: Wrap-up (2 min)

**Closing line:**

> "This was really helpful — thank you. Anything I didn't ask that you think I should know?"

*(This open-ended closer often surfaces the most interesting thing in the whole conversation. Don't skip it.)*

---

## Section 7: Post-Interview Scorecard

Fill this out within 5 minutes of hanging up.

| Field | What to write |
|-------|---------------|
| **Name / company / role** | Basic ident |
| **Team size** | Number of engineers shipping code |
| **Stack** | Runner(s), monorepo y/n, languages, CI provider |
| **Repo scale** | Ballpark files/packages, CI duration |
| **Pain intensity (1-5)** | 1 = mild annoyance, 5 = actively bleeding money/time |
| **Prior solutions tried** | What they've done, what stuck, what failed |
| **Product comprehension (1-5)** | 1 = didn't get it, 5 = immediately sharp questions |
| **Top objection** | The single biggest concern they raised |
| **WTP (willingness to pay)** | Number they named, or "didn't say" |
| **Pricing model preference** | Per-seat / per-repo / usage / no opinion |
| **Buying process** | Credit card / budget owner / procurement |
| **Pilot interest** | Yes / maybe / no — and what the blocker is if not yes |
| **Follow-up channel** | How to reach them |
| **Roadmap pull** | What they want next: breadth / e2e / agents / depth / other |
| **Best quote** | One verbatim line that captures their situation |
| **Biggest surprise** | The thing you didn't expect to hear |
