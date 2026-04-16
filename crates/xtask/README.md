# soll-xtask

Development automation via `cargo xtask`.

## Why this crate exists

Provides a single entry point for common development tasks: verification (format + lint + test), plan/task management, and repo checking. Keeps development workflows consistent and scriptable.

## Commands

### verify

Runs the full verification pipeline sequentially:

```bash
cargo xtask verify                      # fmt → clippy → nextest
cargo xtask verify --filter <pattern>   # only run matching tests
cargo xtask verify --post-plan          # + OSS integration tests
cargo xtask verify --mutants            # + mutation testing
```

### plan

Manage implementation plans:

```bash
cargo xtask plan list                   # list all plans (todo + done)
cargo xtask plan create --name <name>   # create empty plan
cargo xtask plan migrate                # migrate legacy task files
```

### task

Track task progress within a plan:

```bash
cargo xtask task list --plan <name>              # list all tasks
cargo xtask task list --plan <name> --status pending  # filter by status
cargo xtask task show --plan <name> <TASK-ID>    # show task details
cargo xtask task start --plan <name> <TASK-ID>   # mark in-progress
cargo xtask task done --plan <name> <TASK-ID>    # mark complete
cargo xtask task next --plan <name>              # show next pending task
```

### check-repo

Run the standard integration suite against an arbitrary git repository:

```bash
cargo xtask check-repo --url <git-url> --spec <spec-file>
```

## How to develop

```bash
cargo build -p soll-xtask
cargo xtask verify
```
