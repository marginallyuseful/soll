import os
import re
import subprocess
import sys

LINE = re.compile(r"nextest-soll: (\d+) affected, (\d+) skipped \(of (\d+) test targets\)")
HERE = os.path.dirname(os.path.abspath(__file__))
WORK = os.environ["WORK"]
SIDES = sys.argv[1:]


def run(binary, tree, files):
    command = [binary]
    for f in files:
        command += ["--changed", f]
    env = dict(os.environ, PATH=f"{HERE}/fakebin:{os.environ['PATH']}")
    done = subprocess.run(command, cwd=tree, env=env, capture_output=True, text=True, timeout=600)
    found = LINE.search(done.stderr)
    if found:
        return int(found.group(1)), int(found.group(3))
    lines = [l for l in done.stderr.splitlines() if "nextest-soll:" in l]
    print("no count:", done.returncode, lines[:2])
    return None


def main():
    totals = {}
    for row in open(os.path.join(HERE, "commits.tsv")):
        name, sha, files = row.rstrip("\n").split("\t")
        repo = os.path.join(WORK, name)
        tree = os.path.join(WORK, f"tree-{name}")
        results = []
        for side in SIDES:
            subprocess.run(["git", "-C", repo, "worktree", "add", "-q", "--force", "--detach", tree, sha], check=True)
            results.append(run(os.path.join(WORK, "bin", side), tree, files.split(",")))
            subprocess.run(["rm", "-rf", os.path.join(repo, ".git", "soll")], check=True)
            subprocess.run(["git", "-C", repo, "worktree", "remove", "--force", tree], check=True)
        print("ROW", name, sha[:8], *[f"{r[0]}/{r[1]}" if r else "none" for r in results], sep="\t", flush=True)
        for side, result in zip(SIDES, results):
            for key in (name, "all"):
                entry = totals.setdefault((key, side), [0, 0.0, 0, 0, 0])
                if result is None:
                    entry[4] += 1
                    continue
                selected, total = result
                entry[0] += 1
                entry[1] += selected / total if total else 0.0
                entry[2] += selected
                entry[3] += total
    for (key, side), (count, share, selected, total, missing) in totals.items():
        mean = 100 * share / count if count else 0.0
        print(f"SUM {key} {side}: commits {count} mean {mean:.1f}% targets {selected}/{total} without count {missing}")


main()
