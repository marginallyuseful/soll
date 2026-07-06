# Soundness Shadow Validation Report

## Corpus

- **nest** (messy)
- **effect** (messy)
- **vite** (messy)
- **vue** (messy)
- **trpc** (clean)

## Headline Numbers

### (a) Total Misses: 1

**Miss Details:**

- trpc:c257e87401 — **missing-deopt** (1 test(s))

### (b) Median Pruning (Messy Repos): 73.4%

## Per-Repo Pruning Distribution

| Repo | Messy | Median Pruning | Sample Size |
|------|-------|----------------|-------------|
| effect | yes | 0.9% | 145 |
| nest | yes | 79.7% | 100 |
| trpc | no | 87.0% | 247 |
| vite | yes | 5.9% | 178 |
| vue | yes | 87.9% | 187 |
