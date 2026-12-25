import json
import os
import shutil
import subprocess

WORK = os.environ["WORK"]
PARENT = "526c81906357cae595259d46cea2fd4675489331"
CHANGE = "3918cb4db643ffdfb3c8206d241d70acf6d5c5de"
TREE = f"{WORK}/clap"

subprocess.run(["git", "clone", "-q", "https://github.com/clap-rs/clap", TREE], check=True)


def git(*args):
    return subprocess.run(["git", *args], cwd=TREE, check=True, capture_output=True, text=True).stdout


changed = git("diff", "--name-only", PARENT, CHANGE).splitlines()


def run(label, *flags, **env):
    command = [f"{WORK}/bin/head", "affected", "--task", "test", *flags]
    for path in changed:
        command += ["--changed", path]
    dump = f"{WORK}/{label}.facts"
    done = subprocess.run(command, cwd=TREE, capture_output=True, text=True, timeout=900, env=dict(os.environ, SOLL_DUMP=dump, **env))
    data = json.loads(done.stdout)["data"]
    files = {entry["path"] for entry in data["files"]}
    facts = {}
    if os.path.exists(dump):
        for line in open(dump).read().split("\n"):
            fields = line.split("\t")
            facts[fields[0]] = fields[1:]
    counts = {key: value for key, value in data.items() if key.endswith(("Count", "count"))}
    hits = [line for line in done.stderr.splitlines() if line.startswith("HITS")]
    return files, facts, f"{counts} {hits}"


shutil.rmtree(f"{TREE}/.git/soll", ignore_errors=True)
git("checkout", "-qf", PARENT)
run("parent")
git("checkout", "-qf", CHANGE)
shutil.copytree(f"{TREE}/.git/soll", f"{WORK}/saved")
cold, cold_facts, cold_info = run("cold", "--no-cache")
print(f"RESULT cold: {len(cold)} selected, {len(cold_facts)} facts, {cold_info}")
variants = {
    "warm": {},
    "tier1-off": {"SOLL_TIER1": "off"},
    "tier2-off": {"SOLL_TIER2": "off"},
    "both-off": {"SOLL_TIER1": "off", "SOLL_TIER2": "off"},
}
for label, env in variants.items():
    shutil.rmtree(f"{TREE}/.git/soll", ignore_errors=True)
    shutil.copytree(f"{WORK}/saved", f"{TREE}/.git/soll")
    warm, facts, info = run(label, **env)
    differing = sorted(path for path in set(facts) | set(cold_facts) if facts.get(path) != cold_facts.get(path))
    print(f"RESULT {label}: missed {len(cold - warm)}, facts {len(facts)}, {len(differing)} differ from cold, {info}")
    for path in differing[:12]:
        old = cold_facts.get(path)
        new = facts.get(path)
        if old is None or new is None:
            print(f"RESULT   {label} {path}: only in {'warm' if old is None else 'cold'}")
            continue
        for a, b in zip(old, new):
            if a != b:
                start = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))
                print(f"RESULT   {label} {path}: cold ...{a[max(0, start - 150):start + 250]}")
                print(f"RESULT   {label} {path}: warm ...{b[max(0, start - 150):start + 250]}")
