# Agent rules

`README.md` and `docs/` own the product behavior. Derive title state from observable
behavior, not command-name lists or per-user classification files.

Claude Code hook payloads and event timing can change between installed
versions. Before changing the state machine, inspect the current installed
bundle and run the hook-flow tests; old memory notes are not evidence. When the
code relies on how one version behaves, add a test that fails if a later
version changes it.
