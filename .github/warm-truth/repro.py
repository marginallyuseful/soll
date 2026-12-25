import json
import os
import shutil
import subprocess

WORK = os.environ["WORK"]
VARIANTS = ["head", "no-resolution-reuse", "no-facts-blob-cache", "no-interner-seed", "no-graph-cache"]


def git(tree, *args):
    return subprocess.run(["git", *args], cwd=tree, check=True, capture_output=True, text=True).stdout


def run(tree, changed, *flags, binary="head"):
    command = [f"{WORK}/bin/{binary}", "affected", "--task", "test", *flags]
    for path in changed:
        command += ["--changed", path]
    done = subprocess.run(command, cwd=tree, capture_output=True, text=True, timeout=900)
    body = json.loads(done.stdout)
    files = (body.get("data") or {}).get("files")
    return (None if files is None else {entry["path"] for entry in files}), body.get("errors")


def fresh(name, label):
    tree = f"{WORK}/trees/{name}-{label}"
    shutil.rmtree(tree, ignore_errors=True)
    shutil.copytree(f"{WORK}/clones/{name}", tree, symlinks=True)
    return tree


def history(name):
    return git(f"{WORK}/clones/{name}", "rev-list", "--first-parent", "--max-count=61", "HEAD").split()[::-1]


def changed_of(tree, commits, index):
    return git(tree, "diff", "--name-only", "--no-renames", commits[index - 1], commits[index]).splitlines()


def miss_after(tree, warmups, commits, index, binary="head"):
    shutil.rmtree(f"{tree}/.git/soll", ignore_errors=True)
    for step in warmups:
        git(tree, "checkout", "-qf", commits[step])
        run(tree, changed_of(tree, commits, step), binary=binary)
    git(tree, "checkout", "-qf", commits[index])
    changed = changed_of(tree, commits, index)
    warm, _ = run(tree, changed, binary=binary)
    cold, _ = run(tree, changed, "--no-cache", binary=binary)
    return sorted(cold - warm)


def sequence(name):
    commits = history(name)
    tree = fresh(name, "sequence")
    git(tree, "checkout", "-qf", commits[0])
    run(tree, [git(tree, "ls-files").split("\n")[0]])
    first = None
    occurrences = 0
    files = set()
    without_selection = []
    lost = added = 0
    for index in range(1, len(commits)):
        git(tree, "checkout", "-qf", commits[index])
        changed = changed_of(tree, commits, index)
        warm, errors = run(tree, changed)
        cold, cold_errors = run(tree, changed, "--no-cache")
        if warm is None or cold is None:
            without_selection.append((index, commits[index][:10], (errors or cold_errors or [{}])[0]))
            continue
        main, _ = run(tree, changed, "--no-cache", binary="main")
        if main is not None:
            lost += len(main - cold)
            added += len(cold - main)
        missed = cold - warm
        if missed and first is None:
            first = index
        occurrences += len(missed)
        files |= missed
    print(f"{name}: {len(commits) - 1} commits {commits[0]}..{commits[-1]}")
    print(f"{name}: missed file-commit pairs {occurrences}, different files {len(files)}, first commit with a miss: index {first}")
    print(f"{name}: against main without cache: lost pairs {lost}, added pairs {added}")
    for index, sha, error in without_selection:
        print(f"{name}: no selection at index {index} {sha}: {json.dumps(error)[:300]}")
    return commits, first


def smallest(name, commits, first):
    tree = fresh(name, "smallest")
    for warm in range(first - 1, -1, -1):
        missed = miss_after(tree, [warm], commits, first) if warm else []
        if missed:
            return tree, [warm], missed
    for start in range(first - 1, 0, -1):
        missed = miss_after(tree, list(range(start, first)), commits, first)
        if missed:
            return tree, list(range(start, first)), missed
    return tree, None, []


os.makedirs(f"{WORK}/clones", exist_ok=True)
for name, url in {"vite": "https://github.com/vitejs/vite", "query": "https://github.com/TanStack/query", "clap": "https://github.com/clap-rs/clap"}.items():
    subprocess.run(["git", "clone", "-q", url, f"{WORK}/clones/{name}"], check=True)
    commits, first = sequence(name)
    if first is None:
        continue
    tree, warmups, missed = smallest(name, commits, first)
    print(f"{name}: smallest history: warm at {[commits[i][:10] for i in warmups or []]} then {commits[first][:10]} (parent {commits[first - 1][:10]}), missed {len(missed)} {missed[:5]}")
    if warmups is None:
        continue
    reduced = list(warmups)
    for step in list(reduced):
        trial = [s for s in reduced if s != step]
        if trial and miss_after(tree, trial, commits, first):
            reduced = trial
    print(f"{name}: needed warm commits {[commits[i] for i in reduced]}")
    print(f"{name}: files changed between the last warm commit and the miss: {git(tree, 'diff', '--name-status', commits[reduced[-1]], commits[first]).splitlines()[:25]}")
    for variant in VARIANTS:
        print(f"{name}: {variant}: missed {len(miss_after(tree, reduced, commits, first, binary=variant))}")
