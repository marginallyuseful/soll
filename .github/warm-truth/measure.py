import json
import os
import shutil
import subprocess
import sys

WORK = os.environ["WORK"]
SIDES = ["main", "head"]
COMMITS = 60
REPOSITORIES = {
    "vite": "https://github.com/vitejs/vite",
    "core": "https://github.com/vuejs/core",
    "query": "https://github.com/TanStack/query",
    "trpc": "https://github.com/trpc/trpc",
    "clap": "https://github.com/clap-rs/clap",
}


def git(tree, *args):
    identity = ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"]
    done = subprocess.run(["git", *identity, *args], cwd=tree, check=True, capture_output=True, text=True)
    return done.stdout


def affected(side, tree, changed, cold, flags=()):
    command = [f"{WORK}/bin/{side}", "affected", "--task", "test", *flags]
    for path in changed:
        command += ["--changed", path]
    if cold:
        command.append("--no-cache")
    done = subprocess.run(command, cwd=tree, capture_output=True, text=True, timeout=900)
    try:
        return {entry["path"] for entry in json.loads(done.stdout)["data"]["files"]}
    except (ValueError, KeyError, TypeError):
        try:
            report = json.loads(done.stdout)
            summary = {key: value for key, value in report.items() if key != "data"}
            summary = sorted({f"{e.get('file')}: {e.get('message')}" for e in report.get("errors", [])})
        except (ValueError, AttributeError):
            summary = done.stdout[:600]
        head = git(tree, "rev-parse", "HEAD")[:10]
        print(f"error: {side} {tree} at {head} cold={cold} exit {done.returncode}: {summary} {done.stderr[-600:]}", flush=True)
        return None


def fresh_tree(name, label):
    tree = f"{WORK}/trees/{name}-{label}"
    shutil.copytree(f"{WORK}/clones/{name}", tree, symlinks=True)
    return tree


def write(tree, path, content):
    target = os.path.join(tree, path)
    os.makedirs(os.path.dirname(target), exist_ok=True)
    with open(target, "w") as handle:
        handle.write(content)


def commit(tree):
    git(tree, "add", "-A")
    git(tree, "commit", "-qm", "plant")


def sequence(name):
    commits = git(f"{WORK}/clones/{name}", "rev-list", "--first-parent", f"--max-count={COMMITS + 1}", "HEAD").split()[::-1]
    print(f"{name}: {len(commits) - 1} commits, {commits[0]}..{commits[-1]}", flush=True)
    colds = {}
    failed = False
    for side in SIDES:
        tree = fresh_tree(name, side)
        git(tree, "checkout", "-qf", commits[0])
        affected(side, tree, [git(tree, "ls-files").split("\n")[0]], False)
        totals = dict(nonempty=0, selected=0, missed=0, extra=0, errors=0)
        for old, new in zip(commits, commits[1:]):
            changed = git(tree, "diff", "--name-only", "--no-renames", old, new).splitlines()
            git(tree, "checkout", "-qf", new)
            warm = affected(side, tree, changed, False, ("--base", old))
            cold = affected(side, tree, changed, True, ("--base", old))
            if warm is None or cold is None:
                totals["errors"] += 1
                continue
            colds[side, new] = cold
            totals["nonempty"] += bool(cold)
            totals["selected"] += len(cold)
            totals["missed"] += len(cold - warm)
            totals["extra"] += len(warm - cold)
            for path in sorted(cold - warm)[:5]:
                print(f"  missed {side} {new[:10]} {path}")
        print(f"sequence {name} {side}: {totals}", flush=True)
        if side == "head" and (totals["missed"] or totals["errors"]):
            failed = True
    differing = [c for c in commits[1:] if colds.get(("main", c)) != colds.get(("head", c))]
    print(f"sequence {name}: {len(differing)} commits where the cold selections of main and head differ", flush=True)
    return failed


def is_test(path):
    return ".test." in path or ".spec." in path or "__tests__" in path


def cross_package_probe(tree):
    manifests = git(tree, "ls-files", "*/package.json").splitlines()
    for manifest in manifests:
        package = os.path.dirname(manifest)
        for entry in ("src/index.ts", "index.ts", "src/index.tsx"):
            source = f"{package}/{entry}"
            if not os.path.isfile(os.path.join(tree, source)):
                continue
            selected = affected("head", tree, [source], True) or set()
            if any(not path.startswith(package + "/") for path in selected):
                return source
    return None


def narrow_glob(tree, side):
    if not os.path.isfile(os.path.join(tree, "pnpm-workspace.yaml")):
        return None
    source = cross_package_probe(tree)
    if source is None:
        return None
    original = open(os.path.join(tree, "pnpm-workspace.yaml")).read()
    write(tree, "pnpm-workspace.yaml", "packages: []\n")
    commit(tree)
    affected(side, tree, [source], False)
    write(tree, "pnpm-workspace.yaml", original)
    commit(tree)
    return affected(side, tree, [source], False), affected(side, tree, [source], True), None


def untracked_edit(tree, side):
    tracked = git(tree, "ls-files", "*.ts").splitlines()
    test = next((p for p in tracked if p.endswith((".test.ts", ".spec.ts"))), None)
    source = next((p for p in tracked if "/src/" in p and not is_test(p) and not p.endswith(".d.ts")), None)
    if test is None or source is None:
        return None
    probe = os.path.join(os.path.dirname(test), "zz_probe" + test[test.index(".", len(os.path.dirname(test))):])
    target = os.path.relpath(source, os.path.dirname(probe)).removesuffix(".ts")
    if not target.startswith("."):
        target = "./" + target
    flags = ("--include-untracked",)
    write(tree, probe, 'test("probe", () => {});\n')
    affected(side, tree, [source], False, flags)
    write(tree, probe, f'import "{target}";\ntest("probe", () => {{}});\n')
    return affected(side, tree, [source], False, flags), affected(side, tree, [source], True, flags), probe


def extends_edit(tree, side):
    base = '{{"compilerOptions":{{"baseUrl":".","paths":{{"@zz/*":["{}/*"]}}}}}}'
    write(tree, "zz/base.json", base.format("a"))
    write(tree, "zz/app/package.json", '{"name":"zz-app","private":true}')
    write(tree, "zz/app/tsconfig.json", '{"extends":"../base.json"}')
    write(tree, "zz/app/src/x.test.ts", 'import { v } from "@zz/x";\ntest("v", () => { expect(v).toBe(1); });\n')
    write(tree, "zz/a/x.ts", "export const v = 1;\n")
    write(tree, "zz/b/x.ts", "export const v = 1;\n")
    commit(tree)
    flags = ("--provision", "tsconfig-paths")
    affected(side, tree, ["zz/b/x.ts"], False, flags)
    write(tree, "zz/base.json", base.format("b"))
    warm = affected(side, tree, ["zz/b/x.ts"], False, flags)
    cold = affected(side, tree, ["zz/b/x.ts"], True, flags)
    return warm, cold, "zz/app/src/x.test.ts"


def controls():
    failed = False
    main_misses = 0
    for name in REPOSITORIES:
        if name == "clap":
            continue
        for plant in (narrow_glob, untracked_edit, extends_edit):
            for side in SIDES:
                tree = fresh_tree(name, f"{plant.__name__}-{side}")
                result = plant(tree, side)
                if result is None:
                    print(f"control {plant.__name__} {name} {side}: not applicable", flush=True)
                    continue
                warm, cold, expected = result
                if warm is None or cold is None:
                    print(f"control {plant.__name__} {name} {side}: error", flush=True)
                    failed = failed or side == "head"
                    continue
                valid = bool(cold) and (expected is None or expected in cold)
                missed = sorted(cold - warm)
                print(f"control {plant.__name__} {name} {side}: valid={valid} cold={len(cold)} warm={len(warm)} missed={len(missed)} {missed[:3]}", flush=True)
                if side == "head" and missed:
                    failed = True
                if side == "main" and valid and missed:
                    main_misses += 1
    print(f"controls with a miss on main: {main_misses}")
    return failed or main_misses == 0


os.makedirs(f"{WORK}/clones", exist_ok=True)
for name, url in REPOSITORIES.items():
    subprocess.run(["git", "clone", "-q", url, f"{WORK}/clones/{name}"], check=True)
failures = [controls()]
failures += [sequence(name) for name in REPOSITORIES]
sys.exit(any(failures))
