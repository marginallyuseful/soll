import json
import os
import shutil
import subprocess

WORK = os.environ["WORK"]
PARENT = "526c81906357cae595259d46cea2fd4675489331"
CHANGE = "3918cb4db643ffdfb3c8206d241d70acf6d5c5de"

subprocess.run(["git", "clone", "-q", "https://github.com/clap-rs/clap", f"{WORK}/clap"], check=True)


def git(*args):
    return subprocess.run(["git", *args], cwd=f"{WORK}/clap", check=True, capture_output=True, text=True).stdout


changed = git("diff", "--name-only", PARENT, CHANGE).splitlines()


def run(binary, *flags):
    command = [f"{WORK}/bin/{binary}", "affected", "--task", "test", *flags]
    for path in changed:
        command += ["--changed", path]
    done = subprocess.run(command, cwd=f"{WORK}/clap", capture_output=True, text=True, timeout=900)
    files = {entry["path"] for entry in json.loads(done.stdout)["data"]["files"]}
    return files, done.stderr


for binary in ["head", "factdiff"]:
    shutil.rmtree(f"{WORK}/clap/.git/soll", ignore_errors=True)
    git("checkout", "-qf", PARENT)
    run(binary)
    git("checkout", "-qf", CHANGE)
    warm, stderr = run(binary)
    cold, _ = run(binary, "--no-cache")
    print(f"RESULT {binary}: cold {len(cold)} warm {len(warm)} missed {len(cold - warm)}")
    lines = [line for line in stderr.splitlines() if line.startswith("FACTDIFF")]
    print(f"RESULT {binary}: {len(lines)} files whose cached facts differ from parsed facts")
    for line in lines[:25]:
        print("RESULT", line[:900])
