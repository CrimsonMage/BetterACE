# 🛡️ Leave room for Codex during local benchmarks

The optional [launcher](../tools/benchmark-guard.py) runs one heavy command
at a time under your systemd user manager. Use it on a Linux workstation
with Python 3.9+, cgroup v2, pressure reporting and a systemd version that
supports `--expand-environment=no`. It needs no root privileges.

```sh
python3 tools/benchmark-guard.py --check
python3 tools/benchmark-guard.py -- cargo build --release -p bace-server
python3 tools/benchmark-guard.py -- python3 crates/storage/bace-db-sqlite/benchmarks/populated.py
```

For a standalone gameplay test, wrap the script that starts the disposable
server and driver together. Keep the server's normal graceful shutdown
in that script. Place any CPU affinity command after `--`. The launcher
forwards command output and exit status. Redirect verbose logs to private
files and inspect small excerpts.

## What it checks

* A single `bace-benchmark.scope` per user prevents another guarded launch
  while children from the previous one are still present, even after a
  terminal disconnect. Inspect it with
  `systemctl --user status bace-benchmark.scope`. If a game is still
  draining saves, resolve that through its normal lifecycle before retrying.
* The default 6 GiB job budget requires at least 10 GiB available at launch.
  When free swap is below 2 GiB, the guard requires 12 GiB available.
  It also checks remaining space under ancestor cgroup memory limits.
  Set `--memory-gib N` before `--` to match the whole job's expected peak.
* The guard declines to start when the Linux pressure stall indicator
  `some avg10` reaches 2% for memory, 15% for I/O or 75% for CPU.
  These are conservative local defaults. Retry after pressure subsides.
* Before executing the command, it verifies the kernel applied the soft
  memory threshold, zero swap allowance and CPU quota. The quota allows
  up to eight logical CPUs, leaving two CPUs' worth of capacity on machines
  with at least three. Smaller hosts get half a CPU. Cargo jobs and Rust
  test threads default to two each. Existing settings take precedence.

The soft threshold can slow work through memory reclaim and can be exceeded.
The launcher sets no hard memory cutoff and sends no termination signals.
It cannot prevent kernel OOM kills, unrelated load or connectivity problems.
Existing processes and unwrapped commands remain outside the guard.
Record these controls with benchmark results since they can affect timings.

Run `python3 tools/test_benchmark_guard.py` for offline policy tests.
