# project-check

**One command runs your project's checklist.** Put your test, lint, and format
commands in `.project-checks.json`. Run them the same way locally and in CI.

## Quick start

From the root of a project with a `.project-checks.json`:

```sh
project-check fast --plan   # See what would run and which tools are missing.
project-check fast          # Run the checks and see what passed or failed.
project-check fast --summary # Give an agent compact JSON with failure excerpts.
```

Already have Nix with flakes enabled, but not the runner? Use
`nix run github:timfewi/project-check -- fast --plan`.

- [Guide](./docs/guide.md) — set up your first check and use it in CI.
- [Before installation](./docs/guide.md#check-lockfiles-before-installing) — check locked versions against a local OSV database.
- [Automatic Bun checks](./docs/guide.md#automatic-bun-checks) — scan resolved npm versions during installation.
- [Multi-language projects](./docs/guide.md#check-a-multi-language-project) — check lockfiles and Nix input pins at toolchain entry.
- [Contract](./docs/contract.md) — configuration, flags, and exit codes.
- [Architecture](./docs/architecture.md) — how the runner and its companion fit together.
