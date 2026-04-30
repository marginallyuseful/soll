# Vendored superpowers skills (pi)

This directory contains a frozen snapshot of the [superpowers](https://github.com/marginallyuseful/claude-plugins-official) Claude Code plugin's skills, vendored so pi sessions get the same workflow phase skills (`brainstorming`, `writing-plans`, `systematic-debugging`, etc.) **without depending on user-machine state**.

## Why vendored?

The plugin lives at `~/.claude/plugins/cache/claude-plugins-official/superpowers/<version>/skills/` on developer machines. Pinning `.pi/settings.json` to a specific version path was fragile (different teammates at different versions → behavior diverges) and also broke for anyone who didn't have the plugin installed locally.

Vendoring under `.pi/skills/superpowers/` makes pi sessions reproducible across machines and CI. It does **not** affect Claude Code, which keeps loading the canonical copy via the plugin system (`enabledPlugins` in `.claude/settings.json`).

## Discovery

`.pi/settings.json` includes `"./skills/superpowers"` in its `skills` array, which pi auto-discovers as a directory of skill subdirs (each containing `SKILL.md`).

## Updating

When superpowers releases a new version and you want to bump:

```bash
bun scripts/sync-superpowers.ts
```

The script copies the latest installed version from the local plugin cache into this directory, replacing the snapshot. Commit the diff so teammates pick it up.

If the plugin isn't installed locally, install it first via your superpowers/Claude Code plugin manager, or pass an explicit source path:

```bash
bun scripts/sync-superpowers.ts /path/to/superpowers/skills
```

## What's NOT vendored

Only the `skills/` subtree of the plugin. Commands, hooks, agents, scripts, and the rest of the plugin stay in the user cache and remain Claude-Code-only — pi doesn't consume them.

## License

Skills inherit their license from the upstream superpowers plugin. See the upstream repository for details.
