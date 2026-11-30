# 0031 — Stacked PRs merge bottom-up through the asynchronous merge

## Context

GitHub refuses the GraphQL `mergePullRequest` for every PR in a native GitHub stack (`UNPROCESSABLE`, "must be merged using the asynchronous merge REST API"). Every Approve & Merge of a stacked PR spent its attempts and parked. The required API, `PUT /repos/{o}/{r}/pulls/{n}/merge-async`, also merges every open downstack PR with the requested one, and runs branch rules in the background.

## Decision

- **Route.** Stacked PRs (GraphQL `stack`/`stackEntry`) merge through `merge-async`: `sha` pinned to the reviewed head, explicit `merge_method` (direct merges), `merge_action: default` (honors a merge queue), `bypass_rules: false`. Unstacked PRs keep the GraphQL `mergePullRequest`/`enqueuePullRequest` route, unchanged: its typed refusals, receipts and attribution are proven (#405, #407); moving them is a separate, measurable change.
- **Bottom-up only.** A PR with an open PR below it in its stack is never merged: merging it would merge PRs PR Sniper did not gate. Its merge waits (`MergeBlock::Stack`, hold `stack`, `Waiting for stack · #N`), spends no attempt and never refuses a sign-off, also on an own PR. Once the PRs below merge, GitHub retargets it and its next pass merges it, re-reviewed if GitHub rewrote its head. Merging a fully cleared stack in one request was rejected: it needs every downstack PR's own clearance, authority and Include self re-proven at send time, for no gain the bottom-up order lacks.
- **Lifecycle.** The request UUID is kept on the effect (`merge_request`). `pending` is read in-call briefly, then with each action observation at the heartbeat pace, uncounted, until the retry window ends. `merged` confirms with the merge commit; `enqueued` is `queued` (followed by the queue rules); `failed`, `400`, `403`, `404` and `422` are typed refusals (`merge_failed`, `unprocessable`, `forbidden`, `not_found`) with GitHub's message, counted; a `403` workflow-scope refusal is `missing_scope` as on the GraphQL route. Rate limits are uncertain: a PR read reconciles, then resends. `409` (a request already running, maybe another person's) is followed by its UUID but never attributed: a PR read settles it as an external merge. A lost response reconciles by a PR read; the re-send meets `409`. An expired UUID (24 h) leaves it to a PR read. Each pass reads results before the PR, so the PR read is never older.
- **Recovery.** A GraphQL `UNPROCESSABLE` merge refusal of a PR a read shows stacked becomes `stack_requires_async`: no attempt spent, its parked final reopens (same reviewed state). Parked PRs whose stack membership no read has shown are read once after upgrade.

## Consequences

- One more field group on the action observation read (`stack`, `stackEntry`; >100 entries fails closed).
- Each layer above the bottom can need a fresh review after GitHub rewrites its head on retarget.
- Older builds cannot read effects with `merge_request` or `stack_requires_async` (`deny_unknown_fields`), as with #405.
