# Field guide: a calm release {#field-guide-a-calm-release}

A release is easiest to support when the routine is written down. Read [the deployment runbook](https://example.test/runbook) before changing production, and keep the rollback command nearby.

## Before rollout {#before-rollout}

- Confirm the new image is available.
- Check the dashboard for a healthy baseline.
- Run `kubectl rollout status deployment/catalog` after the change.

## If something goes wrong {#if-something-goes-wrong}

Pause the rollout, tell the on-call engineer what changed, and follow the rollback section of the runbook. A short, clear incident note is more useful than guessing at a fix.
