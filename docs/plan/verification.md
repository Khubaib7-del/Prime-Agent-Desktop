# Evidence and contribution workflow

## One session per change

Open the repository containing Cargo.toml. Check local instructions, pending edits, target branch and remote history. Never reset a dirty checkout. Choose the earliest unblocked [delivery item](delivery.md) or an explicitly assigned defect. Check that the prior change actually landed. Record a short contract with the base SHA, user-visible outcome, excluded behavior, failing fixture, affected modules, rollback and evidence needed. One writer owns a shared file. Parallel investigation can use read-only copies.

The project includes optional [Agent Skills](https://agentskills.io/specification) in [the workspace skill directory](../../.agents/skills/). [Antigravity workspace skills](https://antigravity.google/docs/skills/) use a named directory and SKILL.md. Open this Git root for discovery. If automatic matching is unavailable, open the relevant file explicitly.

- [Prime change](../../.agents/skills/prime-change/SKILL.md) for scope, reproduction and handoff.
- [Prime interaction review](../../.agents/skills/prime-interaction/SKILL.md) for a user-visible change.
- [Prime runtime review](../../.agents/skills/prime-runtime/SKILL.md) for ACP, execution and recovery.

Skills are guidance. They provide no network, execution, publishing or data-sharing privileges.

## PowerShell checks

Start with the focused failure. Match the repository's [Windows workflow](../../.github/workflows/windows.yml) at the revision being reviewed. Run commands separately and inspect exit status. They can require dependencies, Windows SDK and the pinned toolchain.

```powershell
git status --short --branch
git log -1 --oneline
git diff --check
git diff --cached --check
cargo build --locked -p pad-fake-engine
cargo test --locked -p pad-core -p pad-fake-engine
cargo test --locked
cargo build --release --locked
```

For a docs-only change verify relative links, manifests, skill metadata, private file exclusion, diff and CI status. For product changes include a real Windows reproduction where possible. Run screenshots in a clean profile with sample data. Never use a real customer project for destructive testing. Label offline simulation, live CLI, provider and manual evidence separately.

## Failure matrix

|Fixture|Inject|Required observation|
|---|---|---|
|Resume|Exit with a draft, corrupt one unrelated record, restart ten times|Correct key and draft, no prompt dispatch or duplicate history|
|Input|Win+V, IME, Unicode path, pasted command and repeated Enter|No unintentional submission or decision|
|Navigation|Late child event after rapid switches, two workers with same name|Only the addressed attempt changes|
|Tool review|Decline, expire, change source after review|No unauthorized mutation, visibly stale decision|
|Disconnect|Terminate after intent, after side effect and before receipt|No blind retry, explicit uncertain state|
|Viewport|Tall message, scroll near 72 px, resize and move between DPI settings|No panic, drift or loss of selection|
|Research|Conflicting and outdated sources, missing page|Evidence links follow the right version, uncertainty disclosed|
|Automation|Unexpected redirect, focus change, takeover and cancellation|No further input to an unapproved target|

Capture dark and light at 1280 × 720 and 1920 × 1080 where supported. Exercise 100%, 125%, 150% and 200% scaling, keyboard only, high contrast, reduced motion and narrow reflow. A screenshot establishes appearance. It cannot prove command execution.

## Handoff format

```text
Item / base / reviewed head
Observed failure and minimal reproduction
Changed behavior and excluded scope
Commands, exit codes, platform and fixture
Live evidence or explicit unknowns
Risks, migration and rollback
Next unblocked item and why
```

Before requesting review, inspect staged paths, privacy and authorship. Keep raw chats, real credentials, captured user data, unredacted logs, generated build outputs and personal work directories outside public commits. Open a draft only when requested. Do not merge or publish on behalf of a reviewer.

For upstream Prime Agent, follow [its contribution policy](https://github.com/PrimeIntellect-ai/prime-agent/blob/main/CONTRIBUTING.md). Search existing discussions, reproduce with a pinned CLI and offer minimal evidence. Wait for maintainer interest and invitation. A downstream feature request is not an accepted upstream issue.
