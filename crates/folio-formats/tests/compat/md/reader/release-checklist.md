---
title: Release checklist
author: Documentation team
tags: release, operations
---

# Release checklist

Review the [deployment guide](https://docs.example.invalid/deploy) before shipping. See [@doe2020] for the rollback policy and this note[^rollback].

- Verify the build

  | Check | Status |
  |:------|:-------|
  | Tests | passing |
  | Image | signed |

- Notify the on-call engineer

[^rollback]: Keep the previous image available until the release is verified.

::: {.release-note #checks}
Run the smoke test after deployment.
:::

![Release diagram](data:image/png;base64,aGVsbG8=)

<aside class="operator-note">Escalate if health checks fail.</aside>
