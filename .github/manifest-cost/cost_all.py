import collections
import json
import os
import subprocess
import tomllib

WORK = os.environ["WORK"]
HERE = os.path.dirname(os.path.abspath(__file__))
SIDES = ["main", "pr"]
SAMPLE = 200
REPOSITORIES = {
    "tokio": "https://github.com/tokio-rs/tokio",
    "clap": "https://github.com/clap-rs/clap",
    "serde": "https://github.com/serde-rs/serde",
    "ripgrep": "https://github.com/BurntSushi/ripgrep",
    "soll": "https://github.com/marginallyuseful/soll",
}
DEPENDENCY_TABLES = ("dependencies", "dev-dependencies", "build-dependencies")


def git(tree, *args):
    return subprocess.run(["git", "-C", tree, *args], check=True, capture_output=True, text=True).stdout


def is_manifest(path):
    name = os.path.basename(path)
    return name in ("Cargo.toml", "Cargo.lock", "build.rs", "rust-toolchain", "rust-toolchain.toml") or "/.cargo/" in "/" + path


def execute(binary, tree, args, changed):
    command = [binary, *args]
    for path in changed:
        command += ["--changed", path]
    env = dict(os.environ, PATH=f"{HERE}/fakebin:{os.environ['PATH']}")
    return subprocess.run(command, cwd=tree, capture_output=True, text=True, env=env, timeout=900)


def share(side, tree, changed):
    done = execute(f"{WORK}/bin/{side}-nextest", tree, [], changed)
    for line in done.stderr.splitlines():
        words = line.replace("(", "").replace(")", "").split()
        if line.startswith("nextest-soll:") and "affected," in words:
            total = int(words[words.index("test") - 1])
            return int(words[1]) / total if total else 0.0
    if "full suite" in done.stderr:
        return 1.0
    print("no count:", side, tree, done.returncode, done.stderr[-300:])
    return None


def workspace_reasons(tree, changed):
    done = execute(f"{WORK}/bin/pr-soll", tree, ["affected", "--task", "test"], changed)
    try:
        data = json.loads(done.stdout)["data"]
    except (ValueError, KeyError):
        return []
    return [d for d in data.get("deopts", []) if "orkspace" in json.dumps(d.get("scope"))]


def table(tree, revision, path):
    try:
        return tomllib.loads(git(tree, "show", f"{revision}:{path}"))
    except (subprocess.CalledProcessError, tomllib.TOMLDecodeError):
        return None


def differences(old, new, prefix=()):
    if isinstance(old, dict) and isinstance(new, dict):
        for key in sorted(set(old) | set(new)):
            yield from differences(old.get(key), new.get(key), (*prefix, key))
    elif old != new:
        yield prefix, old, new


def manifest_kinds(tree, sha, path):
    old = table(tree, f"{sha}~1", path)
    new = table(tree, sha, path)
    where = "root manifest" if path == "Cargo.toml" else "member manifest"
    if old is None or new is None:
        return {f"{where}: added or removed"}
    kinds = set()
    for keys, before, after in differences(old, new):
        dependency = any(part in DEPENDENCY_TABLES for part in keys)
        if keys[-1] in ("version", "rust-version") or (dependency and isinstance(before, str) and isinstance(after, str)):
            kinds.add(f"{where}: {'dependency' if dependency else 'package'} version")
        elif dependency and (before is None or after is None):
            kinds.add(f"{where}: dependency added or removed")
        elif dependency:
            kinds.add(f"{where}: dependency changed otherwise")
        else:
            kinds.add(f"{where}: table {keys[0]}")
    return kinds


def kinds_of(tree, sha, reasons):
    kinds = set()
    for reason in reasons:
        path = reason.get("path", "")
        name = os.path.basename(path)
        if name == "Cargo.toml":
            found = manifest_kinds(tree, sha, path)
            kinds |= found or {"Cargo.toml: no table change"}
        else:
            kinds.add(name or reason.get("reason", "unknown"))
    return kinds


def chosen(name, clone):
    rows = [line.split("\t")[:2] for line in open(os.path.join(HERE, "commits.tsv"))]
    picked = {sha for repository, sha in rows if repository == name}
    log = git(clone, "log", "--format=%H", "HEAD", "--", "*Cargo.toml", "*Cargo.lock", "*build.rs").split()
    ranks = sorted(log.index(sha) for sha in picked if sha in log)
    print(f"CHOSEN {name}: {len(picked)} commits, ranks among manifest commits from HEAD {ranks[:1]}..{ranks[-1:]}, found {len(ranks)}")


def main():
    everything = collections.defaultdict(list)
    causes = collections.Counter()
    only = collections.Counter()
    rises = collections.defaultdict(float)
    combos = collections.Counter()
    for name, url in REPOSITORIES.items():
        clone = f"{WORK}/clones/{name}"
        subprocess.run(["git", "clone", "-q", url, clone], check=True)
        chosen(name, clone)
        every = git(clone, "rev-list", "--count", "--first-parent", "HEAD").strip()
        touching = git(clone, "log", "--first-parent", "--format=%H", "-m", "HEAD", "--", "*Cargo.toml", "*Cargo.lock", "*build.rs", "*.cargo/*", "rust-toolchain*").split()
        print(f"HISTORY {name}: {len(set(touching))} of {every} first-parent commits change a manifest")
        commits = git(clone, "rev-list", "--first-parent", f"--max-count={SAMPLE}", "HEAD").split()
        print(f"SAMPLE {name}: {len(commits)} commits {commits[-1]}..{commits[0]}")
        for sha in commits:
            if len(git(clone, "rev-list", "--parents", "-n", "1", sha).split()) < 2:
                continue
            changed = git(clone, "diff", "--name-only", "--no-renames", f"{sha}~1", sha).splitlines()
            if not changed:
                continue
            git(clone, "checkout", "-qf", sha)
            results = {side: share(side, clone, changed) for side in SIDES}
            if None in results.values():
                everything[name, "errors"].append(sha)
                continue
            for side in SIDES:
                everything[name, side].append(results[side])
                everything["all", side].append(results[side])
            manifest = any(is_manifest(path) for path in changed)
            everything[name, "manifest"].append(manifest)
            everything["all", "manifest"].append(manifest)
            rise = results["pr"] - results["main"]
            if rise <= 0:
                continue
            kinds = kinds_of(clone, sha, workspace_reasons(clone, changed)) or {"package scope only"}
            combos[tuple(sorted(kinds))] += 1
            for kind in kinds:
                causes[kind] += 1
                rises[kind] += rise
            if len(kinds) == 1:
                only[next(iter(kinds))] += 1
        for key in (name, "all"):
            count = len(everything[key, "main"])
            means = {side: 100 * sum(everything[key, side]) / count for side in SIDES}
            print(f"SUM {key}: commits {count}, with manifest {sum(everything[key, 'manifest'])}, mean main {means['main']:.1f}% pr {means['pr']:.1f}% rise {means['pr'] - means['main']:.1f} points")
        print(f"ERRORS {name}: {len(everything[name, 'errors'])}")
    total = len(everything["all", "main"])
    for kind, count in causes.most_common():
        print(f"CAUSE {kind}: in {count} commits, only cause in {only[kind]}, summed rise {100 * rises[kind] / total:.1f} points")
    for combo, count in combos.most_common(12):
        print(f"COMBO {count} {' + '.join(combo)}")


main()
