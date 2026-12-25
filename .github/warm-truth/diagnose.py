import json
import os
import shutil
import subprocess

WORK = os.environ["WORK"]


def git(tree, *args):
    return subprocess.run(["git", *args], cwd=tree, check=True, capture_output=True, text=True).stdout


def run(tree, changed, *flags):
    command = [f"{WORK}/bin/head", "affected", "--task", "test", *flags]
    for path in changed:
        command += ["--changed", path]
    done = subprocess.run(command, cwd=tree, capture_output=True, text=True, timeout=900)
    body = json.loads(done.stdout)
    data = body.get("data") or {}
    files = {entry["path"] for entry in data.get("files", [])}
    summary = {key: value for key, value in data.items() if key not in ("files", "timing", "timings", "profile")}
    return done.returncode, files, body.get("errors"), summary


def first_miss(name, limit=3):
    tree = f"{WORK}/trees/{name}"
    shutil.copytree(f"{WORK}/clones/{name}", tree, symlinks=True)
    commits = git(tree, "rev-list", "--first-parent", "--max-count=61", "HEAD").split()[::-1]
    git(tree, "checkout", "-qf", commits[0])
    run(tree, [git(tree, "ls-files").split("\n")[0]])
    reported = 0
    failed = 0
    for old, new in zip(commits, commits[1:]):
        changed = git(tree, "diff", "--name-only", "--no-renames", old, new).splitlines()
        git(tree, "checkout", "-qf", new)
        code, warm, errors, summary = run(tree, changed)
        cold_code, cold, cold_errors, cold_summary = run(tree, changed, "--no-cache")
        if code or cold_code:
            failed += 1
            if failed <= 2:
                print(f"{name} {new} exit warm {code} cold {cold_code}: {json.dumps(errors)[:900]}")
            continue
        missed = sorted(cold - warm)
        if not missed:
            continue
        reported += 1
        print(f"{name} MISS {new} parent {old}: cold {len(cold)} warm {len(warm)} missed {len(missed)}")
        print(f"  changed {changed[:12]}")
        print(f"  missed {missed[:8]}")
        print(f"  warm {json.dumps(summary)[:700]}")
        print(f"  cold {json.dumps(cold_summary)[:700]}")
        again = run(tree, changed)[1]
        shutil.rmtree(f"{tree}/.git/soll", ignore_errors=True)
        fresh = run(tree, changed)[1]
        second = run(tree, changed)[1]
        print(f"  warm again missed {len(cold - again)}, fresh cache missed {len(cold - fresh)}, second run on the fresh cache missed {len(cold - second)}")
        if reported == limit:
            break
    print(f"{name}: {reported} reported misses, {failed} failed runs")


os.makedirs(f"{WORK}/clones", exist_ok=True)
for name, url in {"clap": "https://github.com/clap-rs/clap", "query": "https://github.com/TanStack/query"}.items():
    subprocess.run(["git", "clone", "-q", url, f"{WORK}/clones/{name}"], check=True)
    first_miss(name)
