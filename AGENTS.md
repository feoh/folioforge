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

## Task closure check

Landing work does not close the task behind it. Check the open Witan tasks of this project for closure:

- each time a branch reaches the release line (`task/bootstrap-rust-workspace`),
- at least every few hours during a long session, and before ending a session or writing a progress report.

For each task that is open or in progress, compare its "Done" text with the release line, using live checks (`compat reader NAME`, `compat writer NAME`, the matrix, pinned cases), not memory or worker reports. Then:

1. Close it if every condition holds, with the commit and the evidence in the resolution.
2. If one or two small things are missing, do them now and close it.
3. Otherwise leave a comment that names exactly what is missing, and plan the next work around the gaps that keep the most tasks open.

Never close a task on unmerged work or loosen its "Done" text to make it fit. In progress reports, say how many tasks were closed, which are close, and what blocks the rest.
