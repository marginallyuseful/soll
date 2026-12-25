set -euo pipefail
fixture="$WORK/fixture"
git init -q "$fixture"
git -C "$fixture" remote add origin https://github.com/grafana/grafana.git
git -C "$fixture" fetch -q --depth 1 origin ab3d9b945a3380d880e7afa8ad83eb3e2855b70c
git -C "$fixture" checkout -q FETCH_HEAD
changed=public/app/core/utils/explore.ts
for v in main before head timed; do
  cp -a "$fixture" "$WORK/$v"
  (cd "$WORK/$v" && "$WORK/bin/$v" diagnose --write >/dev/null 2>&1 && "$WORK/bin/$v" affected --changed "$changed" >/dev/null 2>&1)
done

timing() {
  python3 - "$1" "$changed" <<'PY'
import os, statistics, subprocess, sys, time
label, changed = sys.argv[1], sys.argv[2]
work = os.environ["WORK"]
runs = {v: [] for v in ("main", "before", "head")}
for i in range(31):
    for v in (list(runs) if i % 2 else list(runs)[::-1]):
        start = time.perf_counter()
        subprocess.run([f"{work}/bin/{v}", "affected", "--changed", changed], cwd=f"{work}/{v}", check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        runs[v].append((time.perf_counter() - start) * 1000)
for v, values in runs.items():
    print(f"MEDIAN {label} {v} {statistics.median(values):.1f} ms")
PY
}

timing clean
(cd "$WORK/timed" && for i in 1 2 3; do echo "== timed clean run $i"; "$WORK/bin/timed" affected --changed "$changed" 2>&1 >/dev/null | grep '^T ' | grep -v beyond-config; done; "$WORK/bin/timed" affected --changed "$changed" 2>&1 >/dev/null | grep 'beyond-config' | head -40)

for v in main before head timed; do printf '\n' >> "$WORK/$v/$changed"; done
timing uncommitted
(cd "$WORK/timed" && echo "== timed uncommitted run"; "$WORK/bin/timed" affected --changed "$changed" 2>&1 >/dev/null | grep '^T ' | grep -v beyond-config)

sudo apt-get update -qq >/dev/null
sudo apt-get install -y -qq linux-tools-common "linux-tools-$(uname -r)" >/dev/null 2>&1 || sudo apt-get install -y -qq linux-tools-generic >/dev/null
perf=$(command -v perf)
sudo sysctl -qw kernel.perf_event_paranoid=-1 kernel.kptr_restrict=0
for v in main head; do
  (cd "$WORK/$v" && git checkout -q -- "$changed" && "$WORK/bin/$v" affected --changed "$changed" >/dev/null 2>&1
   "$perf" record -q -o "$WORK/$v.data" -e cpu-clock -F 4000 --call-graph dwarf -- bash -c 'for i in $(seq 1 20); do "$0" affected --changed "$1" >/dev/null 2>&1; done' "$WORK/bin/$v" "$changed")
  echo "== perf $v"
  "$perf" report -i "$WORK/$v.data" --comm soll --children -g none --percent-limit 2 --stdio 2>/dev/null | head -90 | cut -c1-220
done
