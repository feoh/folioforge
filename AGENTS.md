# Project agent instructions

## Pinned Pandoc 3.14 compatibility reference

The checksum-pinned Pandoc 3.14 executable has already been downloaded on this machine. Before treating a compatibility check as blocked because `pandoc` is missing or the system version is wrong, check these cached paths:

- `~/.cache/pandoc314-odt/pandoc-3.14/bin/pandoc`
- `~/.cache/pandoc-3.14-unpacked/pandoc-3.14/bin/pandoc`
- `~/.cache/pandoc-3.14-linux-amd64.tar.gz` (pinned archive)

Do not use `/usr/bin/pandoc` as the oracle unless it independently verifies as 3.14; it may be an older system version. Check the candidate's version and SHA-256 before use, then pass its absolute path with `--pandoc` AND the archive path with `--archive` to `xtask compat`. If neither cached path exists, search the local cache before reporting the oracle unavailable. The pinned archive SHA-256 is recorded in `compat/3.14/manifest.json`.

## Report only actual decisions

At a natural stopping point, report only concrete, unresolved choices that require the user's decision. Do not repeat standing guardrails, prohibitions, pre-authorizations, or scope constraints as a numbered list; they are instructions to follow, not decisions to ask about. This applies even when such items appear in Witan `reserved_decisions`: inspect and filter that metadata instead of treating it as a user-facing checklist. Do not turn guardrails into hypothetical questions. If no user decision is needed, say so plainly (for example, “No decisions needed.”).

When there are actual decisions, list only those decisions, concisely, with a recommendation for each. Include just enough context to make the choice clear. Do not bundle unrelated guardrails into the list or turn them into hypothetical questions.
