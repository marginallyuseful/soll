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

### (b) Median Pruning (Messy Repos): 73.8%

## Per-Repo Pruning Distribution

| Repo | Messy | Median Pruning | Sample Size |
|------|-------|----------------|-------------|
| effect | yes | 0.6% | 102 |
| nest | yes | 79.7% | 100 |
| trpc | no | 90.2% | 206 |
| vite | yes | 8.5% | 102 |
| vue | yes | 88.7% | 103 |
