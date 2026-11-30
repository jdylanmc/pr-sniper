# Changelog

Notable changes are recorded here using [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).
Stable release tags use Semantic Versioning; see [release operations](docs/releases.md).

## Unreleased

## [0.8.0] - 2026-11-30

### Added

- Merge GitHub stacked pull requests bottom-up through the asynchronous merge; a PR above an open one shows Waiting for stack, and merges parked by the stack refusal re-arm on their own (#408).

### Fixed

- A merge GitHub refuses, or whose lost response a read shows unmerged, is retried through every gate instead of staying unresolved; merges already stuck recover after upgrade.
- A changed file too large to read no longer fails the review (#403, #404).
- Show why GitHub refused a merge; a merge refused for the missing workflow scope waits for a reconnect (which now requests it) instead of spending its attempts (#406).

## [0.7.2] - 2026-11-20

### Fixed

- Keep the Copilot CLI MCP server working after an in-place app update: it switches to the new bundle and refreshes its tools, reads tolerate newer fields, and changes against a mismatched app fail with `app_updated` instead of saving (#400).

## [0.7.1] - 2026-11-19

### Added

- Filter Queue and Reviewed by repository: a chip drills into a per-account checklist with counts, and the Queue cards and outcome chips count the filtered rows (#391).
- Repository switch **Revision sign-off comments**: one short host comment per revision the primary signs off clean (GitHub conversation comment, Azure DevOps closed general thread) (#394).

### Changed

- Revision sign-off comments keep one comment per pull request: later clean revisions update it (GitHub edits it; Azure DevOps replies in its thread, kept closed), and a later revision with published findings adds a "has new findings" line (#397).

### Fixed

- Ready for you no longer holds a PR that is not ready to merge: a signed-off PR that turns conflicting, behind a required update, red on CI, changes-requested or draft waits for its author (typed reason, no notification or re-review) and returns to Ready on its own once mergeable again (#393).
- Treat a cancelled check run superseded by a passed run of the same check as green, and a lone cancelled check as awaiting a rerun instead of red CI (#389).

## [0.7.0] - 2026-11-16

### Added

- Repository Paths **And / Or**: follow a set of people or a path, or both together (#373).
- Reviewed rows show what each review did (approved & merged, approved, commented, ready for human, waiting, report, pending or failed), with outcome chips to filter the list (#374).
- **Scan** on the Running tab and in each repository's editor queues admitted work now with saved configuration; MCP `check_now` takes an optional `repository_id` (#367).
- A secondary assignment's Paths now scope its review as well as trigger it: it reads, searches and comments only on matching changed files (`!**/*.md` reviews everything except Markdown). Each Paths row has an include/exclude toggle, and the summary shows the effective list (`All −1` for exclude-only) (#365).

### Fixed

- Deliver Azure DevOps queue notifications and open, select or link files of Azure DevOps pull requests instead of reporting an unsupported destination (#342).
- Azure DevOps inline finding threads now end with the visible PR Sniper automated review signature (#378).
- Poll Azure DevOps repositories whose pull requests delete files, and hold out one unreadable pull request instead of failing the repository (#368).
- Azure DevOps repositories with thousands of active pull requests poll and review without failing: filters list only their people's pull requests and the rest is read in resumable batches (#358).
- Stop same-head re-reviews caused by an own Azure DevOps approval or by bot threads that arrive already resolved, and label remaining same-head re-reviews as PR state changes instead of added assignments (#344).
- Announce each approved revision once; re-reviewing an approved head no longer repeats the Approved notification (#341).
- GitHub repositories with thousands of open pull requests poll and review without failing: filters search only their people's pull requests and the rest is read in resumable batches (#361).
- A path-scoped secondary that already reviewed a revision keeps its report on the queue item when the PR state later moves on the same head, instead of showing as skipped with no matching files (#339).
- Keep a GitHub or Copilot account connected when GitHub refuses a renewable token or a network drop interrupts a refresh; only a refresh GitHub rejects asks you to reconnect (#363).
- Clicking a notification opens its exact item even when the click also reopens the app; a replaced or failed notification open no longer shows a lasting error banner in Settings, and reopening the panel no longer hides Ready rows behind an emptied Needs attention card (#347).
- Notify only settled outcomes: no Ready or Failed while an authorized approve or merge is still running or retrying, and one Ready per revision (#384).
- Own-PR approval denials now say Include self merges the PR without a vote, or that Include self is off, instead of implying PR Sniper cannot act on its own PRs (#382).
- Repository, Paths and assignment drill-ins overlap the title band like other pages instead of opening sliced under it (#350).
- List Reviewed newest completion first, newest pass first; re-enabling a repository no longer lifts old reviews to the top (#369).
- Saving a repository no longer reports "Changed elsewhere" from its own commit or a background re-read that crosses it, and banners over drill-ins render whole above the first card (#357).
- Stale reviews rest until their PR changes instead of filling Needs attention (#372).
- A dismissed background error stays dismissed in Settings until it happens again, Settings saves and refreshes no longer bring back unrelated errors, and a background error clears once its cause recovers (#354).
- A transient provider error retries a repository poll on its own instead of parking it, never fails its pull requests, and sends one "Connection lost" notice per outage that opens the repository (#381).
- Repositories: the + URL button no longer covers row toggles or account magnifiers while the list scrolls (#348).

## [0.6.1] - 2026-11-06

### Added

- Approve & Merge enqueues into a GitHub merge queue when the base requires one, follows the queue to its merge and re-enqueues after a confirmed dequeue (#325).

### Changed

- Azure DevOps: Include self lets PR Sniper cast the Approve vote on the acting identity's own pull requests; a branch policy refusing it parks the item without retrying (#324).

### Fixed

- Review every changed file of a GitHub pull request past the 3,000-file listing, and park one whose full list can't be read before its review starts (#307).
- Reopen a resolved own thread when a re-review finds its finding still applies, so GitHub and Azure DevOps show it open (#310).
- Keep skipped secondaries on stale queue items, and settle a clean re-review of an own PR as Ready instead of waiting on the author (#322).
- Azure DevOps: only Build validation policies count as pending CI, so a pending status policy (such as a code-owner gate) no longer deadlocks the Approve vote; red statuses still block and non-blocking policies are ignored (#332).
- A review that stalls while awake now fails as a timeout, not a sleep-related network failure, when the system clocks drift slightly apart (#336).
- Review pull requests with more than 100 changed files: follow GitHub's multi-page listings instead of parking them as incomplete reads (#333).

## [0.6.0] - 2026-11-06

### Added

- Path globs: a repository Paths gate decides which pull requests are queued, and secondary assignments review only revisions whose changed files match their own paths (skips shown as "Skipped: no matching files"); pull requests whose changed files cannot all be listed are parked for a human (#304).

### Changed

- Chocolatey package page now explains what PR Sniper does, with features, requirements, install notes and a short code-signing note.
- Settings › Repositories groups repositories into one section per GitHub or Azure DevOps account, each with its own add action, and keeps **+ URL** clear of them.

### Fixed

- Azure DevOps new revisions after published feedback now dispatch, and MCP names the specific wait gate.
- Read Azure DevOps pull request statuses and policy evaluations that omit their default state instead of failing the repository check.
- Wait out Azure DevOps throttling (`Retry-After`, `X-RateLimit-*`, 503) as backpressure instead of failing reviews.
- Pass the Chocolatey installer checksum on one line so package validation recognizes it, and link release notes from the package.
- Queue explicitly requested Azure DevOps pull requests from MCP `watch_pull_request`, `inspect_target` and Settings **+ URL**, like GitHub ones (#311).
- Add a disabled repository with its assignments, admission and grants in one MCP save (#314).
- Keep retrying work that lost internet or DNS instead of parking it for a human, and resume reviews and action checks older builds stopped on a truncated read or connectivity failure.
- Pause Azure DevOps polls and reviews while Azure DevOps is unreachable, without spending retries, and resume them once it answers again.
- Show an LGTM parked on pending CI as Waiting on CI instead of Ready for you with a Merging chip, and send no Ready notification for it.
- Prepare the bundled Copilot runtime at app start so the first model lookup after install no longer times out (#313).
- Reviews that stall while the computer sleeps now fail on wake and retry instead of staying running forever (#308).

## [0.5.5] - 2026-10-30

### Changed

- Record changelog entries as one `.changes/*.md` file per PR instead of editing
  `CHANGELOG.md`. Slicing a release folds them into the version section, deletes
  them, bumps every version field and tags after main CI passes (#291).
- Releases run end to end in CI from one dispatch of the Changesets workflow:
  it picks the version from pending changesets when none is given (`added` bumps
  the minor version, anything else the patch), lands the release PR through
  auto-merge, tags after exact-commit CI, and retries Homebrew tap publication on
  notarization ticket lag. Re-dispatching resumes an unfinished release (#296).

### Fixed

- Query the Chocolatey community feed with an Atom/XML-only `Accept` header; the feed rejects any request that allows JSON with HTTP 406, which blocked `choco-publish` before push (#288).
- Autonomous release no longer fails `land` on the release PR's approval-pending `pull_request` runs; it approves them and waits for them to finish (#296).

## 0.5.4 - 2026-10-30

Recovery release: parked reviews name what failed and how to fix it, Retry all
and Review again in the Queue, live window refresh, and fewer forced handoffs.

### Added

- Queue › **Needs attention** shows **Retry all** for every retryable parked
  row, Credentials included, and a **Retry** on every failed row. While paused,
  re-armed rows leave the list until resume (#281).
- New MCP tool `retry_all` re-arms every parked review in one identified
  mutation and returns what was retried and skipped (#274).
- **Review again** in a reviewed PR's detail starts a new pass first in line,
  matching MCP `watch_pull_request` `review_again` (#277).
- Failed queue items carry a typed failed operation and remedy: the detail shows
  an **Operation** fact, MCP `list_queue` / `read_evidence` expose
  `failed_operation` and `remedy`, and failure notifications name the cause
  (for example `Model rejected`, `Sign in needed`, `No access`) (#285).
- Azure DevOps assignments with the Approve grant approve by setting the bound
  identity's reviewer vote. Approve & Merge is never offered for Azure DevOps
  and is refused by MCP save and validate (#251).

### Fixed

- A Copilot session refusal (runtime 401/403, model not offered or retired)
  parks as **Model** instead of **Credentials**: the row names the Agent, model
  and HTTP status, and **Fix** / **Change model** opens that Agent's model
  picker. **Fix** for a real credentials failure routes to the account it
  recorded (#272, #282).
- Every committed change refreshes open Settings, Queue, automation,
  notification and theme views live, including MCP saves; an edited draft keeps
  its changes and offers **Reload** (#279).
- A clean review whose only gate is pending CI no longer hands off to a human:
  `lgtm` is accepted and parked on the revision (**Parked LGTM**), then
  approves or merges once CI is green without another AI run. A new head, base,
  comment, thread or red CI revokes it. A failed Rubber Duck call settled by a
  later verdict on the same target no longer blocks `wait`, and
  `ready_for_human` is refused once when `lgtm` is due (#265).
- Accept a primary's correction of a mistaken resolution, or its acceptance of
  an author's won't-fix, as any reply on that own thread instead of requiring
  the reply to repeat the disposition rationale verbatim, and let
  `ready_for_human` hand off an uncorrected mistaken resolution that has no
  standing PR Sniper resolution, naming the thread in its summary, so a refused
  reply never leaves `panic_exit` as the only exit (#293).
- Sign review bodies, replies and approvals with `🔫 PR Sniper automated review`
  instead of a Private Use Area icon glyph that GitHub and Azure DevOps render as
  an unknown character. Comments signed the old way stay recognized (#289).

## 0.5.3 - 2026-10-28

Website Windows installation switcher and NuGet dependency range verification for Chocolatey packages.

### Added

- Add a `macOS` / `Windows` install platform switcher on the project site for
  switching between Homebrew (`brew install --cask jdylanmc/pr-sniper/pr-sniper`)
  and Chocolatey (`choco install pr-sniper`) commands and setup steps (#269).

### Fixed

- Accept NuGet's normalized minimum-inclusive `webview2-runtime` dependency
  version in `verify_choco_nupkg` and validate packed `.nupkg` archives during
  `windows-publish` (#268).

## 0.5.2 - 2026-10-27

Windows release asset publication and unsigned-public Chocolatey distribution.

### Added

- Add an explicit unsigned-public Chocolatey distribution mode (`PublicUnsigned`)
  with commit-pinned MIT license metadata, `webview2-runtime` dependency
  provisioning, bounded WebView2 registration verification and visible trust
  disclosures while preserving signed-only verification for `Public` (#62, #64).
- Add tag-gated Windows release asset publication (`publish-windows`) that
  preserves macOS release assets and idempotent Chocolatey submission
  (`choco-publish`) that records `submitted`, `awaiting_moderation`, `rejected`
  and `publicly_approved` states separately, wired into `.github/workflows/release.yml`
  (`windows-build` -> `windows-publish` -> `chocolatey`) (#62, #64).

## 0.5.1 - 2026-10-26

Quieter reviews and notifications, and steadier retries.

### Added

- A [privacy statement](PRIVACY.md) describing what PR Sniper reads, stores
  locally and sends, including the repository catalog and CI logs.

### Fixed

- No more status chatter (#228): a review posts only its new inline findings
  with a marker-only body, at most once per head; unfixed findings stay
  silent, fixed ones resolve silently, approvals carry no comment, and CI
  turning green never re-runs a revision that already published. `lgtm`
  answers an accepted won't-fix on its thread.
- A stale revision superseded after publication no longer notifies as a
  failure, and a cause that flickers or returns never repeats its notification.
- A publication not yet visible on GitHub stays pending while its retries
  last instead of failing and notifying; it fails only once it parks.
- macOS notification outcome badges are a smaller, padded thumbnail instead of
  matching the app icon's size.
- Retries share one full-jitter backoff policy: rate-limit waits and action
  observation retries no longer retry in lockstep.
- Repository polls retry an `IncompleteRead` instead of parking the repository;
  oversized responses are reported as permanent limits, not retried.

## 0.5.0 - 2026-10-22

Agentic control over local MCP, a stricter `lgtm` sign-off, and a large set of
efficiency, merge-path and reliability fixes.

### Added

- Configure and control PR Sniper through local MCP tools and the human-invoked
  `/pr-sniper` Copilot CLI skill on macOS and Windows. The app ships the MCP
  server and Settings registers only its owned entry; install the skill with
  `npx skills add jdylanmc/pr-sniper --skill pr-sniper -g -a github-copilot`.
  Settings shows whether the skill is detected; login setup stays human-managed.
- MCP queue views report each item's exit, progress and typed merge pending,
  each review's exit and denied exits with reasons, saved retry times, finding
  dispositions (`author_wont_fix`, `no_longer_applies`, `signed_off`,
  `carried_forward`), typed Rubber Duck failure reasons and feedback-observation
  waits; evidence detail includes exit writes, and a pruned PR answers from its
  tombstone.
- `lgtm` sign-off exit for the primary: it accounts for every own open thread
  (`fixed` with evidence, `author_wont_fix`, `withdrawn` or `no_longer_applies`
  on a changed head), dismisses every teammate finding with a rationale,
  replies each disposition on and resolves those threads, then hands off,
  approves or approves and merges per the assignment's authority. An
  unaccounted thread, a finding that still applies or an undismissed teammate
  finding refuses it, listing the ids. Refused while another reviewer's thread
  is open, CI is red or pending, or the PR is draft; approve/merge wait for the
  resolutions and re-check fresh state.
- Watch exact PRs with persistent queue priority, explicit review-again and
  request-only Agent/doctrine selections; preserve pause, prerequisites and
  existing grants.
- Set up SOLID and Security teammates feeding a Maintainer primary using a
  shipped preset that preserves customized components.

### Changed

- Notifications are short and state-first: **Approved · repo#123** with the PR
  title as the body and at most one reason (e.g. **Needs your review**). Each
  carries a state badge: green check, amber `!`, blue crosshair or red `×`
  (macOS thumbnail, Windows app logo). Provider text drops every bidi control
  and the XML-invalid U+FFFE/U+FFFF, and a notice under a legacy item id still
  names its PR. A Failure notice keeps the failure cause it was sent with; its
  history entry never shows a later or changed reason.

### Fixed

- **Efficiency & resource use**
  - Saving a running review's progress no longer rewrites every saved review:
    `reviews.json` is a manifest of per-run files that store repeated agent and
    feedback snapshots once (the live 72 MB profile saves about 13 MB). Older
    review files migrate on the next save.
  - Far fewer disk writes: progress-only saves (phase label, duck calls) stay in
    memory and are written at most every 30 s, with the next transition or at
    quit; unchanged passes write nothing; a failed write is retried, never
    coalesced as progress.
  - Saved state is parsed once per change and shared: the panel and MCP read
    the same decoded snapshots, repeated selection and feedback snapshots are
    sent to the panel once (was 73 MB per 5 s poll at live size), unchanged
    activity hashes are reused, and the automation snapshot no longer holds the
    storage lock.
  - Closed and merged PRs are pruned automatically (reviews, publications,
    conversations, actions, notices, queue entries), one per pass once their
    work settles, never around an in-flight provider write or before an
    approval or merge-pending outcome is recorded; **Clean** still
    prunes on demand. Retention receipts keep 30 days of detail (newest 500)
    and a one-year per-PR safety tombstone; retired poll operations are capped
    at 64.
  - Large profiles no longer pin a CPU core or starve the panel. Coordinators
    run on saved transitions and saved retry times (60 s heartbeat), not on
    running-review progress; scans parse a frozen copy outside the storage
    lock; Queue projection and publication scans stay linear in history;
    unneeded retired Queue entries are compacted.
  - Backlog catch-up no longer pins a core or grows memory. Review attempts
    revalidate saved state only after its files change, not on every GitHub
    read; idle provider-action items are re-read once per heartbeat; probe
    planning reuses its last result until state changes; concurrent state
    snapshots share unchanged file bytes.
  - Attempt diagnostics write about a tenth of their former volume: each file
    records an attempt header and Duck identity once, unrecognized runtime
    chatter and successful nested Duck tool calls are counted, and coverage
    repeats are dropped. Failures stay itemized; older logs still read.
- **Merge path**
  - A branch behind its base or with conflicts no longer blocks approval: the
    sign-off approves, shows **Approved — merge pending (behind base/conflicts)**
    and keeps monitoring; the merge waits for the author to update the branch
    and the new head is reviewed, approved and merged afresh. PR Sniper never
    updates a branch.
  - Approve first reads the PR's reviews and reuses this account's approval on
    the head instead of posting another.
  - `fixed` was refused ("evidence actually read in this attempt") for a ref
    with no line or an `end_line` past the last line, even after the head file
    was read, and the error never named the thread or ref. Whole-file refs count
    once every page was served, past-end ranges run to the end, refusals list
    each unserved ref with its reason, and a `verify_fixed` duck call that could
    not back `fixed` is refused before it is spent.
  - A host marker or signature counts as PR Sniper's only from the acting
    account; a marked comment from anyone else is no longer skipped when
    checking the PR author's latest reply.
  - The primary may resolve its own finding when the PR author replied won't-fix
    and the primary accepts that rationale (`author_wont_fix`). The host verifies
    the reply is the PR author's latest by provider identity, that no one else
    spoke after it, and rechecks the unedited reply, thread and PR author at
    preflight, after persisting the resolve intent (undoing the resolution if it
    changed while landing) and after persisting the merge intent; the acceptance
    is replied on the thread.
  - Findings PR Sniper already resolved are carried forward while the thread
    stays resolved with unedited comments and no new non-PR-Sniper ones, the base
    and every non-source/doc/test file are unchanged, and every cited, read or
    searched file keeps its head blob: no reclassification and no Rubber Duck
    call. Any change re-opens it.
  - Rubber Duck `verify_fixed`: the original thread is served inside the duck
    packet when small; an unproven `confirmed` is refused at `submit_verdict` so
    the duck can read and resubmit, and otherwise ends `unverified` with a typed
    reason (`thread_unread`, `evidence_unserved`, …) the primary sees. Duck rules
    ask for a verdict, not coaching. Calls on 40+/100+ file PRs get 1.5x/2x the
    call timeout (≤600 s); the primary window grows one applied call timeout per
    own finding (≤`max_calls`, ≤120 min). Failed calls record tokens, tool calls
    and reason.
- **Review reliability**
  - CI check runs completing, mergeability and labels on an unchanged head no
    longer start a new PR state: a running primary is no longer superseded or
    tossed, and teammates no longer re-run. A CI wait woken by green CI reruns
    only the primary. Head, base, lifecycle and human feedback still do.
  - A primary whose sign-off is blocked only by pending CI can now `wait` for
    it whatever its permissions or tool list, so approve-only and no-permission
    primaries sign off (approve or Ready) once CI is green instead of stopping.
    This holds beside its own open findings and for a merge primary behind base
    or with conflicts. `lgtm` stays callable while only CI blocks it, so CI
    turning green mid-run still signs off; a local Ready sign-off whose CI is
    pending again at the final read is tossed. A Ready sign-off that resolves
    its own threads and finds CI pending or red after its writes runs the
    primary again instead of consuming the state.
  - CI turning green after a primary's non-sign-off exit judged without it (no
    checks yet after a push, still pending, or red then re-run green) wakes the
    primary once on the same head; teammates do not re-run. Repositories with no
    CI never wait for it.
  - An exit whose exit-time PR re-read failed was refused with "PR state
    unreadable now. Try again."; the provider error was discarded, the agent
    retried, gave up with `panic_exit` and the run parked as **Panic** (seen
    reviewing #220). The run now ends with the typed provider failure (network,
    rate limit, ...) and its retry policy; the attempt log records each refused
    exit's typed cause.
  - A host panic in a review attempt, its preparation, the review worker, a
    review tool, a Rubber Duck call or a blocking step (pre-invocation gate,
    final eligibility, local-exit check) fails the run as a host fault with its
    source location instead of killing the worker; a read-tool or Rubber Duck
    (call, read or exit tool) panic ends the run at once, never as a timeout or
    a missing verdict. Only
    the location is recorded in the attempt log and `diagnostics.jsonl`, never
    the panic message.
  - A failed or pending feedback observation no longer fails a finished review
    permanently: the result is tossed and retried through the normal budget, and
    no new attempt starts until a clean poll. Old permanent failures recover on
    upgrade.
  - Reviews retry with fresh context when owned-feedback observations change
    during analysis, instead of failing permanently after one attempt. Recovery
    remains bounded, rejects stale results and restores affected failures after
    upgrade.
  - Poll and lifecycle reads of the same second are ordered by sequence, so an
    older Closed read can no longer undo a newer reopen.
- **Startup and Copilot CLI**
  - A login item left pointing at a moved or deleted build no longer stays
    "registration invalid": an installed app re-registers itself at launch while
    Open at login is on, and Settings offers **Repair**. Dev builds never rewrite
    it; Off never registers.
  - The Copilot MCP entry follows a moved or updated app the same way.
  - A symlinked `~/.copilot` or `mcp-config.json` (for example, dotfiles) no
    longer shows Unavailable/Conflict on macOS: the real file is updated, the
    link is kept, and a retargeted link conflicts instead of writing blindly.
  - The `/pr-sniper` skill installs and updates through the skills CLI
    (`~/.agents/skills` or `~/.copilot/skills`) instead of being written by the
    app, so Settings never overwrites or deletes a customized skill.
- **Settings**
  - Settings editors (repository detail, Agent, assignment) no longer show a
    second scrollbar beside their own when the Settings list behind them is
    long; the editor body is the panel's only scroll container.

## 0.4.2 - 2026-10-20

### Added

- Primary **Wait** exit yields for pending CI, drafts or required reviews without
  holding AI capacity or handing work to you. Repository polling resumes fresh
  review automatically when actionable; explicit tool selections stay unchanged.

### Fixed

- Settings Back preserves newer in-page focus when delayed tab navigation completes.
- Review packets honor the configured Include self choice and distinguish
  permitted own-PR merges from approval votes instead of defaulting to handoff.
- All PR CI workflows cancel superseded runs for the same PR without cancelling
  main-branch or release runs.
- Stale Queue entries can be dismissed locally across refreshes and restarts.
  Later PR changes remain eligible; history and provider-effect evidence stay
  intact. Entries with in-flight or uncertain work cannot be dismissed.
- Queue reload failures retain paired screenshots, renderer/build context and bounded WebKit CI artifacts for diagnosis.
- Reviews and repository checks suspend during verified service outages and
  resume without spending retry budgets. Replacement work retains Copilot probes;
  reconnected parked repository polls recover their configured schedule.
- Stalled reviews expire after a saved inactivity timeout (default 15 minutes),
  without extending total review budgets.
- Copied diagnostics include publication mismatches, typed provider failures, replacement attempts and nested Rubber Duck outcomes.

## 0.4.1 - 2026-10-18

### Added

- Project website at https://jdylanmc.github.io/pr-sniper/: a terminal-style
  landing page with What (and install steps), Why, How, this changelog and
  the interactive v2 design prototype as its demo. It deploys from `site/` to GitHub Pages.
- Website **Thematic** toggle (header button or H): off by default, a
  single-page Nord landing site matching https://jdylanmc.github.io/ with an
  animated miniature of the app's queue in the hero and the full desktop demo
  on its own page; on restores the tabbed terminal with themes, boot and
  sound. The header links home to dylan mccurry.

### Fixed

- Repeated review findings and one-time correction acknowledgments stay on their
  original threads; resolving findings requires current-code evidence and
  configured independent verification.
- Merge notifications now appear once per pull request across saved iterations,
  restarts and cleanup; upgrading no longer replays historical merges.
- Repository saves completed from another destination now dismiss the retained
  editor without moving focus; returning to Settings no longer reopens it.
- WebKit CI gives the cold frontend/Store build and the full browser suite
  separate execution budgets instead of timing out after passing every test.
- Reviews no longer fail with `IncompleteRead` when branch protection requires
  status checks but does not require approving reviews.
- Queue › Saved evidence: the status card no longer covers the bottom of the
  "Saved evidence" title; the title keeps clear space above the card at every
  panel size, including the short-panel layout.
- Running no longer lists disabled-repository or superseded jobs as queued
  work; their saved evidence stays available.
- A PR revision changing during a repository poll now retries the read without
  parking the repository or marking its PRs failed.
- Cancelled, failed or timed-out Copilot model discovery now reaps its owned
  macOS runtime before returning.

## 0.4.0 - 2026-10-15

### Added

- Per-type notification switches appear under Notifications while it is on;
  every type starts on.
- Settings › Preferences **Copy diagnostics** copies the content-free
  diagnostic export to the clipboard.
- Voices: an optional per-Agent writing style for comments, replies and
  summaries people read. Settings › Voices ships Caveman, Gilfoyle and Merlin,
  accepts custom Voices and has a per-Voice "Fixed guardrails" switch, on by
  default. Teammate reports stay caveman; permissions, gates and exits are
  unchanged.
- Optional Rubber Duck for the primary Agent: pick any Agent on the primary
  assignment, and the primary can send a finding for a confirmed, revise,
  rejected or unverifiable verdict before posting. Call, timeout and run-window
  limits live in Settings › Preferences; if the duck can't start, the job parks
  in Needs attention.
- Themes: Settings › Preferences › Appearance picks Light, Dark or OS. The
  choice applies right away in every window, and OS follows system changes
  live. Defaults to Light, which looks the same as before.
- Per-repository schedules: the repository editor has a Schedule builder
  (Every 5–30 min or 1–4 h, Hourly at :MM, Daily at listed times, each on chosen
  days, or an Advanced cron) with the next three runs in your time zone.
  Repository rows show each schedule. New repositories poll every 30 minutes.

### Changed

- Time zone is a dedicated dropdown of host time zones; new profiles start in
  the system time zone, falling back to UTC. Every repository schedule runs in
  it.
- Upgrading moves the saved global cron onto each existing repository. A legacy
  interval, or a cron that never runs, leaves repositories paused on Every
  30 min until monitoring is turned back on.
- Settings home groups into General (Accounts, Repositories, Preferences) and
  Review behavior (Agents, Doctrines, Voices); collections render as single
  lists.

### Fixed

- Keep the retained panel visible after display changes: recompute each opening
  against current work areas, prefer the clicked tray display and resize to fit
  smaller screens.
- Turning notifications on no longer sends alerts for events that already
  existed or happened while off; it sends one confirmation instead.
- Preferences heading no longer hides under the header band, and AI capacity
  matches the other fields.
- The in-app Changelog uses the shared page header and renders bold and code.
- Counts use the singular for one item, such as "1 repository".
- Repository polls no longer stay parked: an interrupted poll restarts after
  relaunch, and a parked poll retries on its repository's next scheduled run or
  Check Now; credential failures wait for reconnect.
- A review whose PR moved to a new head or base, closed, merged, left draft
  scope or whose Agent assignment changed is superseded instead of parked as a
  permanent failure. It waits for the next successful poll instead of retrying,
  then queues the new revision without spending an attempt; each new base gets
  at most one review. Draft PRs are reviewed when Review drafts is on, and runs
  already parked this way recover on restart.

### Removed

- Settings test-notification destination and Send test notification controls.
- The Status and Diagnostics screens and their tray items. Check Now stays in
  the tray; queue-item failures stay in Queue › Needs attention, and parked
  repository polls recover on their repository's next scheduled run or Check
  Now.
- The Settings Global pause card; use the header Monitoring switch.
- The global Cron expression and Schedule helper in Preferences; schedules
  live on each repository.
- The duplicate Concurrent reviews Settings entry; AI capacity stays in
  Preferences.

## 0.3.1 - 2026-10-14

### Fixed

- Reduce panel-opening and navigation stalls with accumulated review history:
  load feedback evidence once per queue snapshot and read automation state
  off the native UI thread.

## 0.3.0 - 2026-10-13

### Added

- Assignment **Tools** selects host-owned investigation and terminal exits;
  unset selections use role defaults. Add draft-PR review and opt-in
  **Include self** for Approve & Merge.
- Page changed files, source, threads, checks, repository paths and code-search
  results. `read_check_log` reads available CI job logs in bounded pages,
  including tail-first access; tool descriptions explain paging.
- Primary comment exits support PR-level and inline comments, replies and
  own-thread resolutions, subject to separate grants and ownership checks.

### Changed

- Every review uses a fresh PR-state packet and exactly one terminal exit.
  The host owns investigation tools and all provider writes; exit gates are
  checked again against current state and permissions.
- Teammates report before the primary runs on the same PR state. Teammates
  cannot publish, reply, approve or merge; the primary receives their reports.
- Scheduled heartbeats track head/base, PR text, lifecycle, CI and conversation
  changes, coalescing pending work to one queue entry per PR. Successful exits
  baseline the host's own writes instead of retriggering reviews.
- Read coverage is recorded for diagnostics, never mandatory. Agents choose
  what to investigate; complete all-file coverage is not an exit requirement.
- Rate limits defer work as backpressure without spending failure attempts.
  Transient failures retry, then park with typed causes and cooldown recovery;
  credential failures resume after reconnect. **Retry** and **Retry all**
  target affected polls and reviews.
- Admission uses **All pull requests** or ordered **Filtered pull requests**
  rules for assignment, mentions, users and paths. First enabled match wins.
  Existing repositories migrate with monitoring off; review configuration
  before enabling them.
- Queue detail shows **Activity**, packet exits, tosses and failures with
  Agent/Result/Provider facts. Confirmed current-head approval appears as
  **Approved** in Reviewed; terminal PR detail can be cleaned while retaining
  receipts and uncertain-write records.

### Removed

- Remove legacy JSON reviews, separate primary-final and Reply/Mention runs,
  and once-per-head/lens re-review. Old records remain readable; unfinished
  legacy work is cancelled at startup.

### Fixed

- Toss moved-state results and invalid comment publications rather than consume
  them; bounded retries park for human attention. Validate inline diff lines
  and reconcile uncertain writes without blindly replaying provider actions.
- GitHub reconnect shows the device code before browser focus and renews the
  same account without losing repository bindings.
- Reviewed pages beyond the first result set. Fix clipped scrolling, wrapping
  error details and editor/panel layout; errors no longer overlay controls.

## 0.2.1 - 2026-10-11

### Fixed

- Launching the app again (Finder, Spotlight, Dock) now opens the panel instead
  of doing nothing.
- Open the panel under the tray icon of the screen that was clicked, at the
  right size and position on mixed-density multi-screen setups. Size and place
  it in logical points of the target screen, and apply the placement again
  after showing, so it no longer appears on another screen first.
- `npm run dev:signed` (macOS) signs dev builds with a stable identity so
  keychain "Always Allow" survives rebuilds.
- Set `PR_SNIPER_PANEL_DEBUG=1` to log each screen, the tray rectangle and the
  chosen frame when the panel opens.

## 0.2.0 - 2026-10-10

### Added

- Add `/wrap-up` (`.agents/skills/wrap-up/`): a human-invoked checkpoint that
  freezes scope, makes tests, lint, docs and the visual POC true, true-ups with
  `main`, and lands one green PR marked ready (never merged).
- Expand `{{token}}` placeholders (`pr_title`, `pr_number`, `pr_author`,
  `head_sha`, `base_sha`, `changed_files`, `changed_file_count`, `agent_name`)
  in Agent and repository prompts when a review or reply runs. Unknown tokens
  are left unchanged. The Agent editor lists them and inserts on click.
- Default Agent signature `🔫 pr-sniper(<agent>:<model>)` with a reset icon.
- In-app Changelog from the footer version; a standard macOS Edit menu so
  copy, paste and the emoji picker reach text fields.
- Install the `pull-request` and `create-pull-request` skills project-locally and
  require agents to use `/pull-request` for PR bodies (what/why/how, evidence,
  blast radius).
- Configure Agents with advertised reasoning-effort and context-tier choices,
  explicit Provider defaults and visible unsupported selections. Preserve
  deliberate choices and immutable job evidence, and verify actual session
  configuration before inference. (#128)

### Changed

- Redesign the panel to be icon-first with minimal prose and consistent
  navy-band overlap: pinned Queue title with toggle cards and grouped lists,
  drill-in titles with the back arrow in the band, 8px rounded window corners
  (transparent native window; enables the macOS private API), floating primary
  buttons, slim switches, a three-card Agent editor with a Doctrines drill-in,
  compact repository editor, and error toasts.
- Copilot and GitHub accounts connect without a manual confirm step and
  disconnect with an icon. A disconnected Copilot account is now forgotten, so
  it can be reconnected without a duplicate-account error.
- Adapt repository Joe-mode orchestration to the visible CMUX Maestro cockpit.
  Retire Paseo adapter files, retain shared team and independent merge gates,
  and keep activation human-only with no unattended CMUX scheduler.

- Replace Automation overrides with repository-assignment capabilities:
  independent Publish Comment and primary Reply Comment, plus Approve or
  Approve & Merge after confirmed approval. Route eligible admitted-PR
  conversations to the primary without replaying history or changing original
  feedback ownership, and preserve actual job snapshots and uncertain-write
  recovery. (#122)
- Automatically queue and run eligible admitted reviews without manual-start
  preferences or a per-PR Start click. Preserve pause, disabled repositories,
  account/assignment availability, shared capacity, retries and independent
  comment/reply and approval capabilities; legacy start flags no longer block
  work or rewrite captured evidence. (#120)
- Update the browser-only visual prototype with account/organization repository
  browsing, URL entry, and compact drill-in rows. Newly added repositories open
  configuration with monitoring off.
- Bring the repository prototype into Settings and Genie: browse GitHub by
  connected account and personal or organization owner, add verified URLs, and
  configure compact drill-in rows. Repository Save authorizes all currently open
  and future matching PRs, persisted atomically with the configuration, while
  preserving global pause and independent action permissions. (#114)
- Use saved Agent assignments and repository configuration as ongoing review
  consent. Remove repeated revision-trust prompts from normal/retry, conversation
  and final reviews without changing read-only execution, revision validation or
  separate comment/reply and approval capabilities. Existing blocked queue records
  can proceed under the current execution gates.
- Group Accounts into AI Tooling and Git Repository provider lists before
  showing individual integration details. Preserve sign-in flows and nested
  Back focus; label unavailable providers Coming soon without setup actions.
- Use the ten shipped app doctrines consistently across Agents and reviews.
  Reconcile unversioned pre-alpha libraries once, report cleared obsolete
  selections and catalog revisions, and preserve later edits, captured job
  evidence and provider safety state. (#131)
- Preserve active PR evidence with stable, bounded native result paging. Clean
  provider-confirmed terminal detail automatically only after workers and
  uncertain writes settle; retain compact ownership/action receipts, safe
  same-head reopening and exact cleaned destinations. Reviewed renderer wiring
  remains a separate delivery.
- Re-home GitHub repository and Copilot AI connections in compact, role-labelled
  account panels with native device-code waiting, explicit identity confirmation,
  consent details and visible retry/disconnect states. Keep future direct
  providers disabled and existing account/model choices and references intact.
- Present shared-style repository editors for
  real account binding, watched identities and assignments.
  Expose the independent reviewer-request override, guarded account unbinding
  and the saved global schedule without adding scoped polling controls.
  Preserve explicit assignment capabilities, primary roles, resource
  save guards and session drafts; ambiguous binding requires explicit account choice.
- Match the approved compact Agent and doctrine libraries with shared-resource
  editors, full prompt/principles, explicit account/model choices, filter-retained
  doctrine selections and visible shared-use/deletion consequences. Save applies
  only the resource; Back/Cancel preserves earlier saves and unrelated drafts.
- Re-home global schedule, machine AI capacity and automation defaults in compact
  Preferences. Clearly separate draft-backed saves from immediate native pause,
  notification opt-in and startup; keep Status/recovery and redacted Diagnostics
  reachable through existing routes.
- Harden Windows CI with main-owned Rust dependency caching, superseded-PR
  cancellation, bounded command steps and labelled Chocolatey fault logs while
  retaining all native, installer and recovery checks.
- Apply the approved compact navy/orange/teal shell, supplied header artwork
  and persistent four-destination bottom navigation. Monitoring uses native
  pause state; unavailable snapshots never retain a successful work badge.
- Present human Queue as compact PR cards, separate from Agent work, with
  complete ordered file guides, external personal-review links and retained
  publication/provider recovery. Automatic approval remains a personal handoff,
  not a claim of human review.
- Show one continuous list of actual shared-capacity jobs: active work first,
  waiting/blocked work in arrival order, static reduced-motion states and one
  exact inspector for normal, final, reply and mention work. Preserve captured
  configuration, canonical iteration, work ordinals and separate retry counts.

### Removed

- Remove local-checkout discovery, folder scanning, and separate repository-scope
  preview/confirmation. Existing configurations and legacy admission data remain
  readable; merely browsing or adding a repository does not start monitoring.

### Fixed

- Edit the selected shared Agent or create one directly from repository
  assignments in Settings and Genie. Retain repository and assignment drafts,
  select newly saved Agents without granting capabilities, and confirm before
  discarding unsaved Agent or assignment fields. (#129)
- Run `npm run test:packaging:windows` on a default Windows client, where the
  `Restricted` PowerShell policy refused the script. The npm script now bypasses
  policy for its own process only; Windows development and packaging docs show
  the same for other repository scripts.
- Remove the persistent doctrine-reset message from Settings without leaving
  an empty notice area. Keep reconciliation counts in Diagnostics, preserving
  one-time reconciliation, later edits and current error notices. (#146)
- Verify pending GitHub review comments using their diff positions and frozen
  revisions when line/side are absent, while retaining identity and content
  checks. Keep publication failures on the affected PR instead of the Settings
  banner, without hiding direct or nested host storage failures if a later
  error-record save succeeds. Intentional policy refusals stay item-local;
  no existing remote drafts are reset or discarded. (#154)
- Preserve bounded, rotated review-attempt diagnostics with correlated sessions,
  tool outcomes, file coverage, runtime failures and cleanup evidence. Retain
  committed failed-analysis decisions and correlate cancellation/retry history
  with the same operation rather than a replacement. Diagnostics
  shows redacted metadata and explicit unavailable evidence; newer retry,
  connectivity and publication producers remain separate integrations. (#153)

- Resolve GitHub pull-request URLs to the exact PR and queue it immediately
  after valid repository Save, even outside watch filters. Reuse unchanged
  iteration work while preserving pause, disabled repositories, account/Agent
  availability, capacity, revisions and independent action permissions; show
  intake failures with explicit retry. (#119)
- Infer a sole confirmed GitHub repository connection from URL intake, with a
  compact identity and Change action. Require explicit choice across accounts,
  preserve saved actors through disconnect/recovery, and never borrow Copilot
  or CLI identity for repository access. (#117)
- Restore the approved compact Queue summaries, handoff cards and designed empty
  state, with truthful ready/attention counts, exact read-only evidence navigation
  and Agent execution kept in Running. Preserve keyboard focus, accessibility
  media and small-panel layouts. (#130)
- Make repository monitoring an explicit, persistent Enabled/Disabled control
  in repository lists and Settings/Genie. Keep configuration drafts and global
  pause separate, enable valid new configurations on Save, and preserve
  deliberate disablement with guarded, actionable enablement failures. (#118)
- Distinguish hidden or absent organization repositories from read denial,
  and surface selected-account scope and organization authorization recovery
  without changing access grants. (#125)
- Fix connected corporate-account repository browsing for enterprise-managed
  usernames. Retain accessible results with explicit partial authorization,
  metadata and pagination warnings, and make Retry use the selected account
  without losing a verified connection. (#124)
- Match the approved grouped Settings overview with live resource summaries,
  separate Accounts and Repositories, retained editor drafts and Back focus,
  and continued Genie access. (#106)
- Show the running native application version beside Status and Diagnostics
  on every panel tab, with explicit unavailable metadata and readable compact
  footer layouts. (#107)
- Recover owned interrupted retention stages without deleting unowned files.
  Keep missing human-closed roots unavailable and settle full/compact replies
  consistently without hiding uncertain writes. Revalidate legacy terminal
  records explicitly and count saved mention intent once in result ordering.
- Keep save success aligned with the replacement commit point; recover ownership
  housekeeping separately without rolling back a committed login preference.
  Capture mentions from tracked iterations without requiring jobs, retain their
  cleanup deduplication keys, and prevent superseded unstarted intent from
  blocking current clearance. Expose ambiguous legacy result associations.
- Keep account keyboard focus through native state updates, reject stale GitHub
  reads after account actions, and expose retry for unavailable account reads
  and failed GitHub credential deletion. Device-code controls remain fully
  scrollable in compact windows without changing native authentication.
- Require explicit repository Save/Cancel before account unbinding, without
  consuming pending assignments, overrides or enablement. Label retained legacy
  intervals as blocked until a global cron is chosen, and expose late-preview
  cleanup failures in the active editor without replacing resource-save errors.
- Keep late monitoring-scope status reads from replacing newer preview errors,
  cancel previews after repository edits or dismissal, and lock scope selection
  while confirmation is pending.
- Keep native pending operations and rejection messages visible across unrelated
  preference saves, distinguish startup registration from the saved request, and
  label unreadable notification authorization as unknown rather than stale success.
- Synchronize the global cron helper with saved and edited expressions without
  changing time-zone semantics, legacy schedules or repository action permissions.
- Keep evidence polling alive across Status and Diagnostics, including delayed
  or failed utility reads.
- Match the approved Job details hero, facts and readable configuration cards;
  separate the selected job's state from sibling activity and PR-wide outcomes.
- Retain historical job ordinals after later same-commit work and show planned
  configuration for failures before the first execution attempt.
- Distinguish failed/retrying conversation analysis, intentional cancellation
  and pending/unknown reply publication; analysis completion is not a receipt.
- Keep selected job controls intact during unrelated polling and retain keyed
  focus and configuration disclosures through the selected job's own updates.
- Restore actual row and Settings dialog openers on WebKit pointer activation,
  including nested, replacement and asynchronously opened editors.
- Prevent delayed navigation frames from taking newer keyboard focus after
  Settings saves; retain initial route focus, exact Back positioning and
  hide/reopen drafts while rejecting stale route and focus ownership.

## 0.1.2 - 2026-10-01

### Added

- A single retained tray panel for Queue, Running, Reviewed and Settings, with
  exact work-item navigation, preserved drafts and native hide/reopen behavior.
- Shared AI capacity and durable pause/resume across normal reviews, targeted
  conversations and the primary Agent's final full review.
- Cross-iteration feedback, human-closed concern preservation and top-level
  acting-account mentions routed to the repository's primary Agent.
- Independent opt-in GitHub approval and primary-only merge after final review,
  current repository gates and durable provider-intent reconciliation.
- Resource-scoped Settings saves, multiple doctrines and immutable execution
  configuration evidence.

### Changed

- Poll enabled repositories on one global cron schedule, then reconcile each
  Agent's missing review work. Preserve sticky admission and distinct reopened
  iterations, including reopening at the same commit.
- Publish verified Homebrew cask updates through the dedicated tap-owned
  publisher and its disposable installation checks.

### Distribution

- This release publishes signed, notarized **macOS Apple Silicon** binaries
  for macOS 13.5+ through GitHub and Homebrew.
- Windows platform and unsigned installer/Chocolatey candidate work is present
  in source and CI, but this tag does **not** publish a public Windows package.
- Quit PR Sniper before upgrading. Saved settings and credentials remain
  preserved; existing inert approval flags do not become new permissions.
- The broader visual overhaul, paged history/storage cleanup and Genie UI are
  separate follow-ups, not part of this release.

## Historical development log

The entries below preserve incremental implementation history, including work
released before 0.1.2. Their stage-specific limitations are historical; the
versioned release section above defines the 0.1.2 distribution scope.

### Fixed

- Make the sidebar regression explicitly wait for notification state: disabled
  while loading, enabled but opted out after loading. Stop treating the shipped
  notification control as a retired placeholder.

- Dispatch verified releases to the dedicated tap-owned publisher rather than
  running Homebrew under the application release wrapper. Confirm exact cask
  bytes before reporting success; retain an unconfirmed state on timeout.
  Tap CI audits and verifies a disposable install without accessing Apple
  signing credentials or replacing published release assets.

- Stop browser-test polling and drain accepted native Store calls before
  deleting each isolated fixture directory, preventing late writes from racing
  cleanup. Keep application behavior, assertions, retries and timeouts unchanged.

- Add the owned CI signing keychain to the user search list before signing,
  verify the change and verify restoration afterward. Report native operation,
  exit code and fixed error category without echoing credentials or raw native
  output. Prepare version 0.1.1 for the first-release recovery; the failed
  v0.1.0 tag is preserved and has no published release assets.

- Keep an assignment's frequency selector synchronized with advanced interval
  edits, so the displayed timer matches the draft that will be saved.

- Persist the complete 23-doctrine starter library on first settings load,
  independent of tab order or which section is saved first. Preserve edited,
  custom and deliberately empty libraries across restarts; existing legacy
  settings without a doctrine field remain unchanged.

- Keep GitHub accounts and sign-in controls within the Settings window, with
  readable account details and wrapping actions. Show a prominent selectable
  one-time code beside **Copy code**, preserve clipboard feedback and keyboard
  focus during authorization polling, and explain manual copying if clipboard
  access fails.

### Changed

- Replace separate native Queue/Settings/Status/Diagnostics windows with one
  hidden-at-start tray panel. Four retained destinations, one exact job-detail
  layer and Back preserve drafts, row/scroll/focus context and current evidence
  without reloading. Native notifications route to the saved identity or an
  explicit missing state, never another PR.
- Anchor the compact panel to the actual tray monitor/work area with DPI-aware
  clamping. Outside/Escape/close hide without stopping background work; native
  pickers retain focus ownership and tray toggles avoid the dismissal/reopen
  race. Secondary-menu recovery and explicit Quit remain available. Reviewed
  uses the existing evidence projection, without adding history storage/purge.
- Replace assignment timers with one durable global cron scan. Capture the scan's
  assignments and read each account/repository binding once before fanning out
  individual Agent jobs. Preserve retry budgets, manual-check coalescing and
  existing owned-thread polling.
- Keep PR admission after author/reviewer filters change; explicit reviewer
  requests can admit older PRs. Persist iteration identity, FIFO metadata and
  separate normal/reply ordinals. Verified closure/merge is terminal; reopening,
  even at the same head, creates fresh work. Preserve historical review keys,
  publication receipts and queue destinations without replaying completed passes.

- Require macOS 13.5 or later for the application, matching the bundled Copilot
  runtime's minimum.

- Anchor Settings to the approved compact sidebar, with repository selection,
  readable GitHub people lookup, preserved model selections, local review
  presets and separate review/publication switches. Settings drafts save together
  and detect conflicting updates; existing custom prompts, cron schedules and
  per-field overrides remain supported. Discovery reads only metadata beneath an
  explicitly chosen folder, never repository code. Review execution health
  remains unavailable; no automation or approval is enabled by this change.
  Dialogs include an accessible older-WebKit fallback with viewport sizing
  preserved in production builds; delayed replies preserve
  open forms and cannot restore dismissed repository edits. Multiple local
  clones share one repository checkbox while retaining searchable clone paths.
  Conflicting drafts now offer explicit discard-and-reload recovery, custom
  schedule controls stay synchronized, and repeated remote URLs preserve Git's
  fetch identity while ambiguous remotes remain unavailable.
  See the [approved Settings design](docs/agent/design/settings-default.md).

### Added

- Add primary final full reviews through shared AI capacity after current
  aggregate Agent/feedback clearance. Capture peer and human context, validate
  full-file coverage, and preserve separate final evidence and attempt history.
- Execute independent opt-in GitHub approval and primary-only exact-head merge
  through native capability/policy gates and one serialized mutation owner.
  Retain frozen intents, definitive receipts and bounded no-resend reconciliation;
  preserve personal-review handoff after approval and terminal merge history.
- Present publication-off normal findings as local-only evidence, without
  manufacturing author-wait or manual-publication tasks. Retain real pending
  publication recovery and distinguish action outcomes in notifications.

- Retain verified owned feedback across PR iterations, including closure
  tombstones and explicit evidence-backed reassessment. Keep immutable original
  publication/root provenance separate from current conversation analysis;
  missing or unavailable ownership never becomes clearance.
- Route top-level acting-account mentions to one repository primary through the
  existing constrained conversation engine and shared AI capacity. Preserve
  same-account human replies, stable deduplication, independent publication gates
  and exact lost-response reconciliation without replacement posts.
- Show current feedback disposition, blocked mention routing, captured context
  and held-local ambiguous findings in existing read-only evidence surfaces.

- Share AI capacity across normal reviews and owned-thread analysis, default
  four, with oldest-eligible ordering and completion-driven refill. Persist
  manual requests before capacity waiting and start the first AI retry window
  at actual execution.
- Add durable global pause/resume and real occupied/stopping/waiting/blocked
  controls. Pause and capacity reduction discard partial AI work without
  consuming failure retries, retain stopping reservations through teardown,
  preserve genuine failures and reconcile existing provider effects.

- Add resource-scoped Settings saves and validation over the existing Store,
  with a shared saved-configuration readiness contract for future setup flows.
  Preserve unrelated drafts, reject stale same-resource writes, guard referenced
  resource deletion and update doctrine references atomically on rename.
- Support ordered zero/one/many doctrines and immutable execution configuration
  evidence, with explicitly planned jobs and honest legacy missing snapshots.
- Save global cron/time-zone and capacity preferences, repository primary
  selection and independent approval/merge opt-ins. Preserve legacy settings
  without turning inert approval flags into grants. Global scheduling,
  concurrency, provider actions and Genie UI remain separate deliveries.

- Add current-user Windows installer candidates and checksum-pinned Chocolatey
  package tooling, with scoped rollback, removal checks and separate unsigned
  test packages. Public distribution remains gated on trusted signing, publisher
  setup and native lifecycle acceptance; the existing macOS release path stays
  unchanged. See [#62](https://github.com/jdylanmc/pr-sniper/issues/62) and
  [#63](https://github.com/jdylanmc/pr-sniper/issues/63).

- Add the native Windows system-tray host, opt-in current-user startup
  registration and Windows notification activation, preserving the existing
  review interface and human-owned decisions. Windows CI now builds the full
  application, exercises native/browser checks and publishes unsigned,
  commit-identified executable artifacts. Public signing and Chocolatey
  distribution remain separate. Explicit notification opt-in initializes
  Windows' first-use status with a persisted, suppressed setup notice and
  exact cleanup. Runtime lifecycle checks wait for observed fixture stages
  without changing application deadlines. See
  [#59](https://github.com/jdylanmc/pr-sniper/issues/59),
  [#60](https://github.com/jdylanmc/pr-sniper/issues/60) and
  [#61](https://github.com/jdylanmc/pr-sniper/issues/61).

- Add Windows Credential Manager storage for independent repository and Copilot
  accounts, preserving shared token-pair and registry behavior with explicit
  native capacity errors without partially replacing a reconnect. Port the
  constrained Copilot runtime environment, bounded cleanup after process-tree
  termination and the bundled offline handshake. Full
  Windows application acceptance remains separate. See
  [#58](https://github.com/jdylanmc/pr-sniper/issues/58).

- Add Windows-native private persistence with current-user-only access controls,
  atomic file replacement and explicit permission/locking failures. Preserve
  denied-read errors without changing existing permissions; keep embedded
  doctrine bytes canonical across Windows checkouts. Windows CI now exercises
  the production persistence, policy and discovery foundations;
  the native application still requires its account, tray and notification
  adapters. See [#57](https://github.com/jdylanmc/pr-sniper/issues/57) and
  [Windows development](docs/windows-development.md).

- Add credential-free Windows pull-request and main-push checks for the
  production frontend and portable release/workflow contracts. Native app
  validation and runnable artifacts remain separate follow-ups. See
  [#65](https://github.com/jdylanmc/pr-sniper/issues/65) and
  [#61](https://github.com/jdylanmc/pr-sniper/issues/61).

- Add stable-tag macOS release automation for Developer ID signing,
  notarization/stapling, verified versioned archives and automatic dedicated
  Homebrew cask updates. Gate signing on exact-commit main CI; keep Apple and
  tap credentials separate from PR builds. Initial distribution targets
  Apple Silicon on macOS 13.5+. The first release/install remains a separate
  human-authorized acceptance step. See [release operations](docs/releases.md)
  and [#12](https://github.com/jdylanmc/pr-sniper/issues/12).

- Add an inspectable, standalone vNext design POC with configured and
  fresh-install demos, guided Genie setup, browser-local mock review workflows,
  and synthetic screenshots. No production integration. See
  [#52](https://github.com/jdylanmc/pr-sniper/issues/52).

- Add opt-in macOS notifications for operator confirmation, human input,
  final review and failure, with generic private banner text and exact saved
  destinations. Persist transition deduplication and pre-send intent across
  restart; show denied, failed, uncertain and OS-accepted-but-unconfirmed
  delivery in Review Queue. Notification clicks only navigate, never approve,
  publish or merge. Local/CI bundles use bundle-bound ad-hoc signing for macOS
  notification identity; Developer ID signing and notarization remain out of
  scope. See [#15](https://github.com/jdylanmc/pr-sniper/issues/15).

- Put machine-cleared PRs and operator-input work first in Review Queue, while
  published findings wait on the PR author. Aggregate all current assignments
  without hiding publication failures, uncertain outcomes or stale revisions.
  Preserve exact selection across restart, complete guide/file navigation,
  evidence and gated recovery actions. Fix assignment matching so one Agent's
  detection cannot mask another's review/publication/follow-up state. See
  [#2](https://github.com/jdylanmc/pr-sniper/issues/2).

- Follow published external comments in verified PR Sniper-owned unresolved
  threads with a constrained, evidence-backed reply, silence or a human-input
  wait. Preserve per-thread/comment/revision identities and separate bounded
  analysis/publication budgets; reconcile lost reply responses without blind
  duplicates. Review Queue exposes the complete conversation, source evidence,
  explicit start/publication gates, cancellation and recovery. Private drafts
  and machine replies cannot self-trigger. See
  [#24](https://github.com/jdylanmc/pr-sniper/issues/24).

- Publish validated review findings as one signed, revision-bound GitHub
  `COMMENT` batch through independent automatic/manual publication gates.
  Persist mutation intent and receipts, reconcile uncertain outcomes without
  blind duplicate posting, retain unmappable findings locally, and discard
  stale owned pending reviews. Review Queue exposes confirmation withdrawal,
  reconciliation/retry, and stale-after-publication status; provider approval
  and merging remain unavailable. See
  [#23](https://github.com/jdylanmc/pr-sniper/issues/23).

- Run assignment-bound Copilot reviews with the configured AI account, model,
  prompt and doctrine, manually or through the automatic-start gate. Require
  exact-revision trust confirmation for forks and untrusted authors; expose only
  verified immutable read tools, never target code execution or publication.
  Review Queue provides cancellation, durable bounded retries, complete ordered
  file guides, structured findings, machine decisions and session/usage details.
  Invalid, incomplete or stale results fail visibly. See
  [#22](https://github.com/jdylanmc/pr-sniper/issues/22).

- Persist each repository poll's operation identity, attempt count and
  15-minute retry deadline before provider work. Interrupted polls retain the
  same budget across restart; transient failures receive at most three bounded
  retries, while expired or non-retryable operations stop visibly for explicit
  retry from Review Queue. Detection-only operations explicitly contain no
  attempted mutation or provider receipt. See
  [#7](https://github.com/jdylanmc/pr-sniper/issues/7).

- Poll enabled, account-bound GitHub repositories from the active menu-bar
  process using each saved assignment's fixed interval or five-field cron
  schedule in an explicit time zone, with the effective repository policy as a
  legacy fallback when no assignments exist. **Check Now** covers every eligible
  account and assignment while serializing reads of the same remote repository.
  Require explicit monitoring-scope confirmation before any enabled repository
  admits new detections. Settings previews the real filtered backlog and lets
  the user choose new pull requests only or selected existing revisions plus
  new work; existing configurations pause safely after upgrade while retaining
  history. Native activation persists the bound account/repository, filter,
  creation watermark, initial/observed heads and durable admitted-head identity
  so unchanged unselected old revisions stay excluded while selected or matching
  new heads remain admitted across polls and restart. An empty watched-author
  filter means all authors after activation without making those authors trusted;
  requested-reviewer matching applies only when that trigger is enabled.
  Filter-only edits preserve the confirmed boundary and admitted-head history
  while each poll uses the current filter; stale previews and in-flight results
  remain fenced to their original filter.
  Persist acting-account and assignment schedule health plus revision-keyed
  detection history, deduplicate repeat observations, and retain superseded,
  ineligible or configuration-invalidated revisions as visibly non-actionable.
  A revision absent from one created-ascending open-pull-request scan remains a
  nonterminal "not seen" record and becomes active again if observed later.
  Health labels distinguish disabled, checking, blocked, unavailable and
  scheduled repositories instead of presenting an unusable schedule as active.
  Disconnects fence late provider results before queue or cursor commits, while
  offline startup, rate limits and ordinary provider failures remain visible
  and retryable without discarding a verified account; warnings retain an
  explicit reconnect escape, failed reconnect attempts preserve the usable
  stored grant, and successful verification clears the warning. Definite invalid,
  expired or revoked refresh grants still require reconnect, and repository
  retry warnings never make an unverified Copilot account appear connected or
  selectable. Reviewer-only work outside the trusted watchlist waits for
  confirmation; detection never starts an agent or publishes a review. See
  [#3](https://github.com/jdylanmc/pr-sniper/issues/3).

- Manage independent Copilot connections in Settings with browser sign-in,
  explicit account confirmation and Keychain storage. Each Agent selects its
  own connected account and a model returned by Copilot. Disconnect retains
  dependent Agents and assignments needing reconnect, without switching
  accounts. The green check verifies sign-in only; it does not test a
  subscription or run a prompt. Failed credential deletion stays visible and
  retryable, including when cancelling another sign-in. Late state reads cannot
  undo account actions, and failed refreshed-credential saves mark only the
  affected account unavailable.
  See [Copilot Settings](docs/copilot-settings.md).

- Connect through the registered PR Sniper GitHub OAuth App in the default browser
  using GitHub's secretless device authorization flow, a provider-issued one-time
  user code, bounded polling/cancellation/expiry, actionable
  disabled-registration failures and explicit stable-identity confirmation
  before persistence. Multiple provider accounts retain
  account-addressed credentials with absolute expirations in macOS Keychain and
  independent serialized rotation boundaries. Restart restores and validates
  every account, retry-safely migrates the prior active-account layouts without
  orphaning secrets, recovers interrupted first-time account additions, and
  removes only the selected account on disconnect. OAuth App credentials use a
  generation-specific Keychain namespace; superseded GitHub App credentials
  require explicit reconnect and are cleaned only after the new pair is
  durable. A cleanup failure remains explicit retryable debt without
  misreporting the already-confirmed account as pending. Each OAuth session requests
  the broad `repo` scope, explains its public/private repository consent, lists
  paginated affiliated repositories and can directly validate any known
  accessible repository with the selected account, requires explicit
  selection, and backs identity, people, repository verification and
  pull-request metadata reads without requiring GitHub CLI credentials. Failed
  operations retain the last confirmed credential state and report specific
  reconnect causes. Settings never treats sign-in as permission to review,
  publish, notify or merge. Deterministic provider fixtures and isolated native
  Keychain restart coverage protect this foundation; live browser sign-in
  remains separate acceptance. See
  [#5](https://github.com/jdylanmc/pr-sniper/issues/5).

- Verify configured GitHub repositories with the connected OAuth account and
  stable identities, distinguish read access from comment scope, and read
  complete paginated PR, reviewer and changed-file metadata in Settings.
  Every repository is explicitly bound to a provider account and stable
  repository identity; obsolete installation bindings become unbound and
  require explicit reselection. Overlapping access never auto-selects an acting
  account and can retain separate bindings and policies for each account.
  Account failure or removal marks only that account's bindings as needing
  attention, disables their provider actions, and clears their cached
  verification and metadata until reconnection or explicit rebinding. Identity,
  permission, rate-limit and incomplete-read failures remain visible; no
  provider mutation or automation enablement occurs.
  See [#5](https://github.com/jdylanmc/pr-sniper/issues/5).

- Manage watched GitHub repositories from Settings, with canonical duplicate
  protection, stable identities, rename/enable controls and confirmed removal
  persisted across restarts. Configure global review-policy defaults and
  per-repository overrides with visible inherited sources and independent
  automatic agent-start and comment-publication gates. This configures future monitoring;
  it does not connect to GitHub or start reviews. See [#4](https://github.com/jdylanmc/pr-sniper/issues/4)
  and [#11](https://github.com/jdylanmc/pr-sniper/issues/11).
  Invalid schedules, identities and supported credential patterns are rejected
  before saving; failed configuration writes preserve existing data. Committed
  settings remain visible if diagnostics fails, with an explicit warning.
  Unrelated saves and asynchronous focus refreshes preserve unsaved policy edits.

- Locally buildable macOS menu-bar foundation with a font-independent crosshair,
  queue/status/setup placeholders, persistent startup preference, explicit
  opt-in launch at login, and redacted host diagnostics accessible from Settings.
  Closing windows keeps the tray alive; Quit ends the host. Includes developer
  setup, storage regression coverage and a macOS build/check pipeline. This
  foundation does not yet monitor repositories or perform reviews. See [#12](https://github.com/jdylanmc/pr-sniper/issues/12).
