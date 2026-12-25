# Project agent instructions

## Work loop

Follow these steps in order. They hold for every model and every subagent.

1. Run `cargo run -q --locked --offline -p xtask -- next --task SLUG` in your worktree. It prints one open gap with its reproduction and its check, and it removes `known_gap` from every case that matches now (`CLOSED` lines). Work on that gap only, but fix its cause: other gaps often share it. Do not look for gaps by reading the ledger, the manifest or old comments.
2. Reproduce it with the two printed commands. A gap that `sweep` pinned has a shrunk document; compare a few variants of it to find the rule that Pandoc follows.
3. Fix the cause in the adapter, in general form. Never edit an expected output, a normalization or the comparator to make a case pass.
4. Run step 1's command again. A `CLOSED` line for your gap means that it is fixed. Then run `cargo run -q --locked --offline -p xtask -- variants CASE --against OLD_BUILD` (`--writers A,B` adds sibling formats that share the code), where OLD_BUILD is a `folioforge` from before your work, such as `~/src/personal/folioforge/target/debug/folioforge`. It changes the document in up to 400 small ways and compares each with Pandoc in seconds. **Commit when it says `BETTER`**: more variants match than before and none got worse. The others may differ for reasons of their own; they need not all match. If some got `WORSE`, your condition is wrong: read what they share and fix it. `TEXT LOST` names words of the document that Pandoc writes and your build drops: never commit that, however many variants got better. For a reader case, write 3 to 6 variants of the input by hand. Last, run `cargo run -q --locked --offline -p xtask -- sweep --check --writers NAME` for each format that you changed (`--readers NAME` for a reader). It takes seconds and names every document that matched Pandoc before and does not now. Fix each `REGRESSION` before you commit. Do not run the matrix or the workspace tests after each edit.
5. Commit the fix together with the changed case files, then go on with the gap that step 1 printed. A passing check or gate is never the end of the task: go on while `next` prints `NOT FINISHED`. After about 20 gaps, and when none is left, run `cargo run -q --locked --offline -p xtask -- gate`, merge into the release line and push.

Limits that stop a loop:

- **Two failed attempts at one gap:** write what you learned in its `known_gap` text, commit that, and rerun `next` with `--skip GAP`. `--skip 'ansi-*'` skips every gap whose name starts so: when three gaps of one format in a row resist, skip the format and come back to it last.
- **Merging has two directions:** `git merge origin/task/bootstrap-rust-workspace` in your worktree brings the release line into your branch. That is always allowed, also when your brief says not to merge or push your own branch. Use `git merge --no-edit`, and after a conflict `git add` the files and `git commit --no-edit --no-gpg-sign`. `git merge --continue` opens an editor that you cannot close.
- **A question about one gap:** do not stop to ask. Treat it as a failed attempt, record it, skip it and go on.
- **Comparing output:** use `cmp` or `od -c` on files. `$(...)` drops line ends.
- **A failed `edit`:** read the lines again before the next try. Never send the same `oldText` twice.
- **A command that failed:** change something before you run it again.
- **A new difference you will not fix now:** add a case with `known_gap`. If following Pandoc would make a broken file (invalid XML, a dangling reference), start its `known_gap` text with `deliberate: ` and the reason, and show in the text what is broken. `next` leaves such a case out. A shape that breaks every time goes into `compat/3.14/sweep-deliberate.json` instead. A note in a `.md` file or a task comment does not count as recorded.
- **`next` says there is no open gap:** that covers recorded gaps only. Run `xtask sweep --writers A,B --readers A,B --report target/sweep.json` for the task's formats and `xtask sweep --pin target/sweep.json`; if it pins something, go on with `next`. When it pins nothing, compare the rest of the task's Done text with the release line, and close the task. Do not invent more work for it.
- **Shared files** (`compat/3.14/manifest.json`, `crates/folio-cli/src/main.rs`, `registry.rs`): only one worker at a time.
- **Worktrees:** use the default `target/`, not a new `CARGO_TARGET_DIR`. When your branch is merged, remove the worktree and delete the branch.

Give a subagent one task slug and this section, not a description of the project.

## Pinned Pandoc 3.14 compatibility reference

The checksum-pinned Pandoc 3.14 executable has already been downloaded on this machine. Before treating a compatibility check as blocked because `pandoc` is missing or the system version is wrong, check these cached paths:

- `~/.cache/pandoc314-odt/pandoc-3.14/bin/pandoc`
- `~/.cache/pandoc-3.14-unpacked/pandoc-3.14/bin/pandoc`
- `~/.cache/pandoc-3.14-linux-amd64.tar.gz` (pinned archive)

Do not use `/usr/bin/pandoc` as the oracle unless it independently verifies as 3.14; it may be an older system version. Check the candidate's version and SHA-256 before use, then pass its absolute path with `--pandoc` AND the archive path with `--archive` to `xtask compat`. Both default to these cached paths, so you can normally leave them out. If neither cached path exists, search the local cache before reporting the oracle unavailable. The pinned archive SHA-256 is recorded in `compat/3.14/manifest.json`.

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
