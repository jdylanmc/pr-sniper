# PR Sniper

PR Sniper monitors configured provider repositories and prepares review work while keeping provider identity, repository access, review execution, and publication authority explicit.

## Language

### Identity and access

**Provider Account**:
A stable user identity within one source-control provider. Provider name and provider-issued account ID together form its identity. Carries repository and publication identity only; independent of **Copilot AI Account**. Connect saves identity on browser sign-in completion, assigns no repositories, picks no model, enables no automation. Disconnect forgets the account; reconnect allowed.
_Avoid_: Active account, current account

**Copilot AI Account**:
Independent GitHub Copilot identity used only for AI model access. Each **Agent** selects one account and one model explicitly. Never decides **Acting Identity**. Direct Claude, Codex, Grok integrations are disabled; models reached through Copilot are distinct from them. Disconnecting keeps dependent Agents and assignments.
_Avoid_: AI login, Provider Account (for Copilot)

**Repository Account Binding**:
The explicit association between one configured repository and the provider account used for every provider action on that repository. Never auto-picks an account, never falls back to another account or CLI login. Unbind keeps assignments, grants and completed evidence; provider actions need a new explicit binding. Same remote may be bound to different accounts.
_Avoid_: Default account, inferred account, fallback account

**Acting Identity**:
The provider account visibly named at the point where PR Sniper performs or proposes a repository action. Chosen explicitly in Settings; a different account fails visibly.
_Avoid_: Logged-in user

**Provider Repository Identity**:
The provider-issued stable repository ID bound to one explicit Provider Account.
_Avoid_: Repository name

**Azure DevOps Repository Identity**:
`{organization}/{project ID}/{repository ID}`: lowercase organization and project and repository GUIDs, stable across renames. Resolved from a project/repository pick, a pasted `dev.azure.com` or `*.visualstudio.com` URL, or the ID itself, only in the connected organization as the Bound Azure DevOps Identity.
_Avoid_: Repository URL as identity

**Teammate Search**:
Azure DevOps people autocomplete (`PeopleSearch`): debounced IdentityPicker prefix search over users; when the directory fails, the repository's recent pull request authors and reviewers. A pick saves identity ID (GUID) plus display name.
_Avoid_: Login lookup (GitHub)

**Provider Read Interface**:
Provider-neutral reads: account identity and people (`AccountReader`), repository discovery and resolution (`RepositoryReader`), pull request listing, polling, detail, changed files and file content (`PullRequestReader`). Each provider implements them over neutral Person, repository, pull request, Revision and changed-file types. Feature code reads only through them.
_Avoid_: GitHub client (for reads)

**Provider Write Interface**:
Provider-neutral threads, publication, outcomes and readiness: review threads read, reply and resolve (`ThreadReader`, `ThreadWriter`), top-level comments (`CommentReader`, `CommentWriter`), review publication with inline threads (`PublicationReader`, `ReviewPublisher`), approve and approve-and-merge (`ReviewerOutcome`), merge readiness and check status (`ReadinessReader`, `PullRequestStateReader`, `CheckLogReader`). Neutral Thread, Comment, Observation and PrSnapshot types. Feature code holds a `ProviderSession` (all of them) or a guarded read-only `ProviderReads`, never a concrete client.
_Avoid_: GitHub client (for writes)

**Provider Capability**:
What PR Sniper offers for one provider, per operation: available, or unavailable with a cause (not implemented yet, or not supported). Replaces provider-ID gates. Discovery (repositories, people) gates adding a repository; read gates monitoring (polling, admission); review (read, threads, publish, readiness) gates running a review, so admitted work waits until it is available. Approve-and-merge is a capability a provider can lack: its exit is then denied and a sign-off only approves. Azure DevOps offers review (threads, publication, readiness: policy evaluations and PR statuses) and approve (reviewer vote 10); approve-and-merge never: not offered in Settings, refused by MCP save/validate (`unsupported_provider_action`), its exit denied.
_Avoid_: GitHub-only check

**Accessible Repository**:
A repository returned for a connected Provider Account through its granted authorization, including repositories owned by another user or organization. Accessibility does not configure or monitor the repository; organization, project, tenant and provider policy can further restrict it.
_Avoid_: Installed repository

**Needs Attention**:
Two linked meanings, one name. (1) Queue group listing every **Parked failure**, each with a cause chip (Credentials, Permission, Network, Failed) and row actions: **Fix** plus **Retry** for credentials, **Retry** otherwise; **Retry all** re-arms every row that needs no human decision. (2) Account-level cause behind a credentials failure: a repository binding or provider account that cannot authorize reads and needs explicit reconnect or rebind. Fix opens the account the failure recorded (Copilot or GitHub); checks and publications open GitHub; older records open Accounts. A runtime 401 or 403 from an already-verified Copilot session is the Agent's model refusing service (Model class), not credentials. No Blocked state exists.
_Avoid_: Blocked, Disconnected repository, Failures

**OAuth Device Authorization Attempt**:
A single bounded GitHub device-flow operation containing a provider-issued one-time user code, a secret device code retained only in the native host, browser launch, polling, cancellation, and expiry.
_Avoid_: Login session, callback flow

**One-Time User Code**:
The short provider-issued code shown to the user for manual entry at GitHub's verified device authorization page. It is transient UI data, not the secret device code used for token polling.
_Avoid_: Device token, access code

**Pending Account Confirmation**:
A validated stable GitHub account ID and login whose credentials remain only in memory until the user explicitly confirms.
_Avoid_: Connected account

**Token Source**:
Supplier of short-lived Azure DevOps bearer tokens per **Resource Tenant**. The Azure CLI token source asks the user's signed-in Azure CLI; Azure CLI owns the refresh token. Tokens stay in memory, refresh before expiry, one Azure CLI run per tenant at a time; a 401 drops the rejected token and retries once. Never interactive in the background. Failures are typed causes, never Azure CLI text. PR Sniper stores no Azure DevOps secret. See [ADR 0026](docs/adr/0026-azure-devops-auth-via-azure-cli.md).
_Avoid_: Azure DevOps login, PAT, app registration

**Resource Tenant**:
The Microsoft Entra tenant that owns an Azure DevOps organization, read from the unauthenticated `X-VSS-ResourceTenant` header. Distinct outcomes: found, organization not found, missing tenant, all-zero tenant. Several organizations may share one tenant.
_Avoid_: Home tenant, directory

**Azure DevOps Setup**:
The Settings drill-in state machine: Azure CLI (Missing, Failed, Too old, Installing, Ready) → organization (Not found, Tenant unknown, Offline, Tenant known) → account (Signed out, Interaction required, Tenant access blocked, Connected, Wrong identity). Probing is never interactive; install and `az login` run only from a user action, sign-in after confirmation. PR Sniper never runs `az logout`.
_Avoid_: Azure DevOps onboarding, login wizard

**Bound Azure DevOps Identity**:
The `connectionData` identity first seen for the saved organization; it is the Azure DevOps provider account. Another signed-in identity is Wrong identity until the user signs in as the bound one or chooses **Use** to bind the shown identity.
_Avoid_: Current az account

### Agents and grants

**Agent**:
Saved review configuration: prompt, signature, ordered zero-or-more **Doctrines**, zero-or-one **Voice**, one **Copilot AI Account** and model. No count cap; **AI Capacity** limits concurrent work, not Agents. Missing, unavailable or legacy selections stay visible, never silently replaced. Referenced Agent cannot be deleted. Holds no permissions; grants live on repository assignments.
_Avoid_: Bot, reviewer, development agent

**Doctrine**:
Shared, editable plain-text review principle: ID, title, body. Agents reference it by ID, in their own order; rename changes the title only, never Agents. Titles unique (case-insensitive). Referenced Doctrine cannot be deleted; a reference with no entry shows as unavailable until removed. Edits and deletions, even an empty library, survive restart; the library is never topped up. Holds no credentials.
_Avoid_: Skill, prompt snippet

**Voice**:
Shared, editable plain-text writing style: ID, title, body and Fixed guardrails flag, selected per Agent by ID (zero or one; default none). Same library rules as **Doctrine**: referenced Voice cannot be deleted; rename never touches Agents; edits and deletions, even an empty library, survive restart; seeds added once, never topped up. Holds no credentials. Tone only for the Primary Agent's human-facing text (comments, replies, exit body); reports and agent-to-agent text stay caveman. Fixed guardrails (default on) add the host's guard. Never changes rules, tools, permissions, gates or exits. See [ADR 0022](docs/adr/0022-voices.md).
_Avoid_: Persona, tone prompt

**Primary Agent**:
The repository assignment responsible for eligible conversation assessments and the final full review before permitted provider actions. Runs last, after every teammate report for the same PR state; its packet has the Teammate reports section. A sole assignment is primary automatically; multiple assignments have at most one explicit primary. No primary means no reply, approve or merge; normal reviews and permitted initial comments continue. Selecting primary grants no capabilities and does not change original feedback ownership.
_Avoid_: Global primary, thread owner as responder

**Tools** (assignment):
Packet tool ids an assignment may use: investigation tools, `rubber_duck` (primary with a **Rubber Duck**) plus exits. Every run is packet mode. Absent = role default: primary gets investigation tools, `rubber_duck` when a Rubber Duck is set, granted exits, `ready_for_human`, `wait`, `panic_exit`; teammate gets investigation tools, `submit_report`, `panic_exit`. Set = validated explicit list, never automatically expanded. Effect exits and `wait` primary only; `submit_report` teammate only; exits need their grant. Set by switches in the assignment's Tools list.
_Avoid_: Skills, plugins

**Rubber Duck**:
Optional Agent selected on the primary assignment (may be the primary's own Agent). Offered to the primary as host-owned tool `rubber_duck`: the primary chooses when to send a new finding for checking; a configured duck must independently confirm proposed `fixed` dispositions of existing findings. Each **Duck call** is a fresh, read-only session over the primary's PR state, ending on `submit_verdict`. Borrows the primary's **AI Capacity** slot; calls run one at a time, bounded by Saved Preferences (calls, timeout, primary window). Setup failure at job start is a job error (park path, `failed_duck`); a failed call is a typed tool error for the primary. Teammates have none. See [ADR 0023](docs/adr/0023-rubber-duck-verification.md) and the [finding reconciliation contract](docs/review-packet.md#finding-reconciliation).
_Avoid_: Reviewer, gate, sub-agent

**Verdict**:
A duck call's structured answer: `confirmed`, `revise` (with `revised_body`), `rejected` or `unverifiable`, caveman rationale and evidence refs. Untrusted data for the primary, which decides. Never publishes or grants authority; a configured duck's independent confirmation is required evidence for `fixed` dispositions. Never reused across attempts or PR states.
_Avoid_: Approval, decision

**Packet**:
The one text an agent is given per run, built by the host from fresh PR state: Meta, fixed Rules, PR, Conversation, Files manifest, Teammate reports (primary), Directive, Voice (primary with a Voice), Exits. Untrusted content is fenced; nothing is cut without a marker. Same state, same text, same `packet_hash`. Stored content-free as the run's packet record. See [Review packet](docs/review-packet.md).
_Avoid_: Prompt

**Exit**:
The one terminal tool call that ends an agent run: `leave_comments`, `ready_for_human`, `wait`, `approve_pull_request`, `approve_and_merge`, `panic_exit`, or a teammate's `submit_report`. Offered or denied by the gates at packet build, re-checked at exit. The host is the only writer; the agent never writes.
_Avoid_: Decision, verdict

**Teammate**:
A non-primary assignment of a repository. Runs first, ends with `submit_report`, never has an effect exit. Its report is untrusted data for the primary. Teammate fail = whole PR-state run set fail: primary blocked (`BlockedBy::Teammate`) until every teammate has a report for same state. Good reports kept on retry. State move re-runs all.
_Avoid_: Secondary agent, peer

**Review drafts** (repository):
Repository switch, default off. On: draft pull requests are reviewed too, and a draft never supersedes a run.

**Revision sign-off comments** (repository):
Repository switch, default off. On, with the primary's Publish Comment: one fixed PR-level comment per PR and acting account, kept up to date. After the primary's `lgtm`, clean `ready_for_human`, or confirmed approve or merge on an Iteration, it names that short head SHA (hidden `<!-- pr-sniper:signoff:{head} -->` marker) plus the signature; a later Iteration whose findings were published adds a fixed "has new findings" line. GitHub edits the comment; Azure DevOps replies in its thread, kept closed. Host text, never agent text. Not **Status chatter**: once per revision. See [provider writes](docs/provider-writes.md#revision-sign-off-comments).
_Avoid_: Summary comment, approval comment

**Include self** (Approve & Merge; Azure DevOps: Approve):
Repository-assignment option, default off: the acting account's own PRs may merge (GitHub) or get the Approve vote (Azure DevOps, which permits self-approval; still never merges). The packet carries this choice explicitly. After a clear review, use an offered merge or approve exit; on GitHub the host merges an own PR without an approval vote. Other gates still apply. A denied approval exit does not deny an offered merge exit. A branch policy refusing the requester's vote parks the item (`exit_failed`, Permission), with no re-review.

**Assignment Capability**:
An explicit repository-scoped grant on an assignment: Publish Comment for any assignment; independent Reply Comment and Approve or Approve & Merge for the primary only. New assignments start with Comment, Approve and Merge off. Publish Comment off: findings stay local. Reply Comment gates exit replies and resolutions. For another author's PR, merge follows confirmed current-head approval; an existing provider vote is not fabricated as a new PR Sniper vote. For the acting account's own PR, Include self permits merge without posting an approval vote (GitHub) or the Approve vote (Azure DevOps). Obsolete secondary action grants show disabled, never auto-promoted. Legacy start, default and override settings are inert history. These product grants never authorize development agents to publish, approve or merge.
_Avoid_: Automation override, reusable Agent permission, merge-only grant

**Authorization Boundary**:
Saving a repository with Agent assignments authorizes ongoing read-only reviews of admitted PRs, including forks and later revisions. **All** and **Filtered** modes consider open and future PRs; **Explicit PRs only** admits individually requested PRs, never repository-wide work. Save is one atomic settings replacement and reads no backlog. Unrelated saves and watch requests never enable an unconfigured or disabled repository.
_Avoid_: Scope prompt, trust prompt

### Admission and scheduling

**Admission rule**:
Per-repository decision of which open PRs become tracked **Iterations**. Modes: **All pull requests**, or **Filtered pull requests**: ordered, reorderable on/off rules; first enabled matching rule decides; no match rejects. Rules: Assigned to me, Mentioning me, Include users, Exclude users. Path scoping is the separate **Path gate**. Admission is sticky: an admitted PR stays tracked after rule edits. Still gated by account, pause, capacity and grants. Existing repositories migrated with monitoring off until reviewed.
_Avoid_: Reviewer requests, People you watch, watch filter

**Listing scope**:
The open PRs a poll lists: a superset of what the **Admission rule** can admit (Include users authors, the account as reviewer, or every PR; every PR when GitHub's mention scan can admit, its search cannot serve the query, or **Paths mode** is OR), read in resumable batches; tracked PRs are read by ID. Repository size is never a failure. See [ADR 0028](docs/adr/0028-scale-is-never-a-failure.md).

**Path gate**:
Repository `paths`: include globs and `!` excludes, last match wins. ANDed with admission and explicit intake, per revision. Empty: no gate. See [ADR 0027](docs/adr/0027-path-globs.md).

**Paths mode**:
How repository `paths` combine with the **Admission rule**: `and` (default, the **Path gate**) or `or` (rules admit, or a changed file matches; paths never block). Exclude users beats a path match. No effect in Explicit or with empty `paths`. OR widens the **Listing scope** to every open PR. See [ADR 0029](docs/adr/0029-paths-or-admission.md).

**Secondary trigger**:
A teammate's `paths`: it reviews a revision only when a file changed since its own last completed review matches; otherwise its entry is retired as **Skipped: no matching files**. The primary has none.

**Secondary scope**:
The same `paths` limit what a triggered teammate reviews: changed files, patches, packet file list, `read_changes`, `search_code`, comments and report findings. Out-of-scope comments or findings are refused (`out_of_scope`). `read_source` still reads any file. `!**/*.md` alone: every file except Markdown.

**Complete changed-file list**:
Path and parking decisions use only a complete list: listing, then tree diff, then scoped tree diff (globs only). None complete: parked for a human (`incomplete_files`). Transient read failures retry, never decide.

**Explicit PR Intake**:
PR URL entered at **+ URL** resolves its repository and that exact PR. After a valid repository Save the PR is admitted at once, outside admission rules, with no schedule wait. Same URL and same Iteration reuse existing work. Normal gates still apply. A plain repository URL creates no PR work. Failed intake never undoes a committed Save.
_Avoid_: Manual scan, force review

**Agentic Control**:
Human-invoked `/pr-sniper` skill and typed local stdio MCP tools for validated native
operations. App owns configuration, scheduling, execution and provider gates.
Existing connected accounts only; no credentials or login operations. See
[control contract](docs/agentic-control.md) and [ADR 0025](docs/adr/0025-local-agentic-control.md).

**Explicit PRs only**:
Repository admission mode that rejects automatic admission, including mentions
and reviewer requests. Native explicit intake admits one PR; already tracked
PRs retain heartbeat monitoring across revisions. Existing repository scope
does not change when a single PR is watched.

**Request override**:
Existing Agent and/or ordered Doctrine references attached to never-started
work for one request. Shared configuration and assignment grants do not change.
Execution captures the selected content normally; subsequent passes use shared
configuration unless overridden again. Pending override references prevent deletion.

**Repository Schedule**:
Each repository's five-field cron (new repositories: every 30 minutes), built in its editor (Every, Hourly, Daily, Advanced; days of the week; no working hours), evaluated in the one saved **Time Zone**. No per-Agent schedule. One provider read per account/repository binding fans out to per-Agent jobs. Missed or sleep occurrences collapse to one poll; no catch-up. Replaced the single global cron ([ADR 0024](docs/adr/0024-repository-schedules.md)); a saved global cron migrated onto every repository; a legacy interval or never-firing cron migrated repositories paused.
_Avoid_: Global schedule, global scan, polling interval, assignment timer, per-Agent poll

**Time Zone**:
The single saved IANA zone (Preferences) that every **Repository Schedule** runs in.

**Check Now**:
Polls every enabled repository now and retries any parked poll. Coalesces with a running poll per repository. Never bypasses **Backpressure** or an existing **Retry budget**; keeps each **Repository Schedule**. Scoped to one `repository_id`, it scans only that enabled repository. Only queues admitted work; never starts reviews, enables a repository or widens scope. UI: Running and repository editor **Scan**.
_Avoid_: Force review, rescan from zero

**Pause Automation**:
Persisted global gate, separate from repository enablement and grants. Blocks new polling, AI admission and provider writes. Active workers are signalled and keep their slot, **stopping**, until teardown ends. Partial AI output is discarded. An already-sent remote request is not undone; intents and receipts are kept.

**AI Capacity**:
Machine-wide count of concurrent AI job slots, positive integer, default 4. Shared by all review runs (primaries and teammates) in one FIFO order across retries and pauses. A **Duck call** runs inside its primary's slot, never a slot of its own. Primary-final, reply and mention kinds are history only. Limits work, not Agent count. A free slot fills at once. Reducing stops the newest excess workers. Does not raise provider-write concurrency.
_Avoid_: Concurrency limit

**Saved Preferences**:
**Time Zone**, **AI Capacity**, review inactivity minutes (default 15), Rubber Duck limits and comment-publication defaults, saved with Settings. **Immediate Controls**: pause, notification opt-in and per-type switches, launch at login apply natively; theme applies to the panel and persists on change. None use Save or Reset. A saved request is shown apart from actual OS registration; unknown registration is never shown as enabled.
_Avoid_: Startup checkbox as effective state

### Reviews and iterations

**Iteration**:
One tracked revision of a PR. A new head SHA starts a new Iteration (Azure DevOps: the latest provider iteration's source commit, so each push is one) and supersedes older work; a verified reopen after cleanup starts a new one even at the same SHA. Earlier Iterations remain history. Merged or closed PRs move to Reviewed.
_Avoid_: Revision (as tracked unit; "revision" means the provider commit)

**One-review-per-head rule**:
Each head SHA gets one review per assigned Agent unless meaningful **PR state**
changes or the human explicitly requests **Review again**. Added Agents get
missing jobs at the next scan; unchanged completed passes never repeat merely
because a watch request is duplicated. Review again creates new pass identities,
retains completed evidence and receipts, and never bypasses running work or Wait.
Agent context is PR description, changed files and all comments, plus prior
feedback. See **PR state** detection ([polling.md](docs/polling.md#heartbeat-pr-state)).
_Avoid_: Re-review, manual re-run

**PR state**:
Normalized, sorted, timestamp-free view of a PR: head/base, text, lifecycle, mergeable class (`ok`, `conflicting`, `behind`), review decision, approvals, CI array, comments and threads, labels. Compared by the review-revision hash, which leaves out CI, mergeable class and labels: they never queue a review, supersede a run or re-run teammates. Persisted per PR in `pr-state.json`.

**Heartbeat**:
The scheduled read of PR state for tracked open PRs. It only adds a PR to the queue (hash differs from baseline and pending) or removes it (merged/closed before its turn). Its latest snapshot also decides a **Ready hold**. One queue entry per PR, whatever the number of changes while queued.

**Baseline**:
Hash of the last consumed PR state, including the host's own writes, so own comments never retrigger.

**Consume** / **Toss**:
A successful exit consumes the state it read and sets the Baseline. A state that moved during the run tosses the result: error count +1, re-queue, park at 3. Honoured when: `ready_for_human` completes, comments publish, approve/merge confirm. Baseline = fresh snapshot after the write. Head moved, PR closed, merged or no longer admitted, or assignment removed or replaced, before or during the run: superseded, no budget spent, never parked; the next scan queues the new revision or retires the work. A superseded run waits for the repository's next successful poll, never a timer. Waiting work whose entry a scan retired (merged, closed, superseded, out of scope, assignment removed) ends quietly as superseded and leaves Running; a primary never waits on such a teammate. Base moved: superseded, never parked; after an AI run it waits for a poll that saw another base, so each base gets at most one AI attempt.

**Clean** (Reviewed):
Per-PR and Clean all. Deletes persisted PR state, packet and result detail of terminal PRs only. Receipts and uncertain-write records stay. The same cleanup runs automatically for PRs observed closed or merged.

**Job**:
One unit of AI work for one Agent on one exact Iteration. Kind: normal (packet run). Legacy kinds load as history, never run. Running counts jobs, not triggers: 7 Agents at capacity 4 means 4 active, 3 waiting. Carries an immutable **Execution Snapshot**.
_Avoid_: Trigger, task

**Execution Snapshot**:
Immutable record of Agent, account, model, prompt, Doctrine bodies, primary Voice (title, body, guardrails), primary Rubber Duck (Agent and Doctrine bodies), repository and assignment authority at job start. Evidence, never current grant, never rewritten by edits or restart. Legacy missing fields show unavailable, never rebuilt. A never-started failure keeps its planned configuration and claims no execution.
_Avoid_: Current config, Execution Configuration

**Normal Pass**:
The completed normal review of an Iteration by one Agent. Retries are **Review Attempts**; completed retries do not add Normal Passes. Per-Agent pass ordinals are stored in the queue state; reply work has its own ordinal.
_Avoid_: Review run

**Review Attempt**:
Every try at a review, including retries. Fixed-schema bounded local **Diagnostic Attempt Record** excludes prompts, bodies, transcripts and credentials; logging failure never changes outcome.

**Host-owned tools**:
The only tools Copilot gets in a review: the run's investigation tools (changed-file reads, source reads, threads, checks, CI job logs, tree, code search) and its offered exits, over immutable base/head trees. No checkout, commands, builds, tests, hooks, installs or provider mutations. Runtime tool catalog must exactly equal the allowlist before inference or the review is blocked. Constrained current-user process, not an OS sandbox.
_Avoid_: Sandbox, agent tools

**Validated review result**:
The one exit the run ended on (or a teammate report), runtime metadata, informational **Read coverage**. Legacy results (synopsis, file guide, findings, machine decision) load as history only. Head, base, lifecycle and inputs are rechecked before invoke; stale results are rejected. Stays local until publication gate admits.

**Final Review**:
Record of the primary's approve exit (packet `FinalReview`) that authorizes Approve or Merge. No separate final review run. Legacy final-review records load as history, authorize nothing; unfinished ones are cancelled.
_Avoid_: Approval review, second pass

**Action Clearance**:
Gate before any provider action. Every current assignment has its own completed pass for the tracked Iteration. Old evidence never covers an added or replaced assignment. Pending conversations, held findings, human-input decisions, incomplete admission and unknown mutations block.
An own finding assessed `still_applies` or `unverifiable` blocks approval and merge even when its provider thread is resolved or an earlier correction was acknowledged; no-write human handoff remains available. `fixed`, `withdrawn`, `author_wont_fix`, `no_longer_applies` and `signed_off` do not block clearance, but provider merge still needs every thread resolved.
_Avoid_: Auto-merge approval

### Failure and retry

**Offline suspension**:
Verified service reachability loss, scoped to the GitHub or Copilot account. Queued work waits; active reviews stop and keep their slots through teardown. Retry deadlines, backoff and cooldown clocks freeze without clearing genuine failures. Bounded credential-free checks resume eligible work automatically. Running rows show Offline and the last successful check; authentication, permission and invalid-result errors are not offline.

**Credential expiry**:
A GitHub or Copilot account expires only on a definitive GitHub answer: a refresh GitHub rejects, or a 401 on a token refreshed after an earlier 401. A 401 first refreshes once and resends. Network, DNS, timeout, TLS, 5xx and rate-limit failures, including during that refresh, stay transient; the account stays connected. A later verified identity clears an expiry.

**Backpressure**:
A rate limit (GitHub 403/429, Copilot/model 429) is a signal to wait, not a failure. No attempt spent, no failure count, no Park, never Needs attention. The provider account is gated in `backpressure.json` until Retry-After/reset, else 30s x2^n (cap 15 min, deterministic jitter); a success clears it. Queue shows a quiet clock row with the local resume time.
_Avoid_: Rate-limit failure

**Host error**:
A background failure with no PR or screen of its own, shown in the Settings error banner. Typed by source (`host_errors::Source`); never inferred from text. One failing episode of a source is one occurrence with one id: dismissal hides it across reads, saves and reloads until the source recovers and fails again. The next success of the same kind clears it. Shown once per window; a Settings save or refresh never re-shows it. Failures saved on their PR (publication, exit write, reply, provider action) and panel navigation failures are never host errors.
_Avoid_: Global error, app error

**Read coverage**:
Recorded count of changed files the agent read in full ("N of M files read"). Informational only: never rejects, fails or retries a review.
_Avoid_: Coverage gate

**Retry budget**:
Persisted per operation: attempt count, retry deadline, state. Survives restart and resume without reset. Transient failures auto-retry with backoff; 3 failed attempts then **Park**. A repository poll's transient failures never park: capped backoff, no attempt limit, schedule kept (ADR 0028); its failure is the repository's, never a PR item's. The AI review window starts when the worker starts, not at enqueue. Credentials, permission and permanent failures park at once. Parked retry starts a new operation, keeping history. Cooldown cycles (30m, 1h, 2h, 4h, 8h; `resume_cycle`, `resume_at`) grant each resumable failure a fresh budget, up to five.
_Avoid_: Retry count, unlimited retry

**Failure class**:
Cause label on a failed item: Credentials, Permission, Model, Network, Failed. Decides the row action: Credentials and Model get **Fix** and **Retry**, others **Retry**. Model: an Agent's model refused a verified account's call (runtime 401/403, not offered, retired); the item names Agent, model and HTTP status, and Fix opens that Agent's model picker.
_Avoid_: Error type

**Parked failure**:
Operation that exhausted its **Retry budget** or failed non-transiently. Listed in Queue under **Needs Attention**, never in Running. Auto-resumes: network, provider, timeout and permission failures after a cooldown (five cycles, then a human); credentials when the account connects again, or after a cooldown when every account the run uses already reads connected. Permanent failures wait for the user.
_Avoid_: Blocked, dead job

**Stopping slot**:
AI slot held by a worker told to stop until teardown ends. A worker whose final outcome cannot be saved keeps its slot until storage is repaired and the app restarted.

### Queue and handoff

**Queue Item**:
One Review Queue entry bound to account, repository, PR, revision and trigger policy. Stable ID derives from those identities, never list position or mutable login. Every currently assigned Agent must finish before **Machine-cleared**; a new assignment inherits no result. Navigation never confirms, starts, publishes, approves or merges. Detail shows a status block (PR title, short state or failure label, Fix, Retry or Open) and a collapsed Details disclosure for the rest.
_Avoid_: Row, list position

**Ready for you**:
Queue group of PRs where the Agents reviewed the latest head, have nothing to add (no findings, held findings or open concerns) and did **not** approve, because they lack Approve permission: the human decides. A PR the acting account approved (confirmed receipt for the current head) is not Ready: it leaves the Queue and shows **Approved** in Reviewed (**Merged** once merged). A new head voids that approval. No Agent lane. Active and queued jobs belong in Running; external waits appear as PR rows without AI slots. Completed reviews stay Ready despite config drift or a disabled repository; they go **Stale** only on a new head or base. Ready also needs the latest read of the same head to be mergeable, else a **Ready hold**. Its notification waits until any authorized approve or merge settles, and is sent once per Iteration.
_Avoid_: Agent lane

**Ready hold**:
A signed-off PR (or approval with merge pending) whose latest heartbeat read of the same head is not mergeable: **Waiting for PR author** with typed `hold` (`draft`, `conflicts`, `changes_requested`, `ci_failed`, `behind_base`), never Ready. With merge authority, an open PR below it in its GitHub stack holds it as `stack` (`hold_on`: that PR; **Waiting for stack · #N**) from the action read: the stack merges bottom-up ([ADR 0031](docs/adr/0031-stacked-merges-bottom-up-async.md)). GitHub and Azure DevOps facts alike. Projection only: no review, comment, write or notification; never Needs attention. Merge state is not a finding. Cleared on the same head, it returns to Ready (no second Ready notice); leaving draft or new requested changes queue the normal pass; a new head is a new Iteration. See [ADR 0030](docs/adr/0030-ready-follows-merge-facts.md).
_Avoid_: Stale, rest, finding

**Handoff**:
Queue entry asking a human to act. One current handoff per account/repository PR. Human comments and reviews stay on GitHub. Confirmed approval is not personal review; confirmed merged PRs are not actionable. Marker on every cleared unmerged PR, kept after confirmed auto-approval. Automation never asserts personal review done.
_Avoid_: Human approval

**Machine-cleared**:
All current assigned Agents signed off. Automated sign-off only; never human approval, GitHub approval, mergeability or checks guarantee.
_Avoid_: Approved, reviewed by human

**Ready for your final review**:
Queue state. All current assigned reviews signed off and enabled comment publication has a confirmed receipt. Operator still inspects the PR and decides on GitHub.
_Avoid_: Approved, mergeable

**External wait**:
Primary `wait` exit for pending CI, draft status or required reviews blocking an enabled action. Persistent host-owned state; no AI slot or human handoff. Running shows **Waiting on CI**, **Waiting on draft** or **Waiting on reviews**. Existing Repository Schedule observes it. Pending CI progress alone does not review again; completion (including failure), new head/base or other meaningful state queues fresh review once. A wake by CI alone reuses the teammate reports of that revision. Waiting never grants clearance. Known defects, uncertain evidence, failed tools and permission failures keep their existing routes. Wait is selectable and in primary defaults; explicit tool lists stay unchanged. A CI wait is offered to every primary when pending CI alone blocks its sign-off, whatever its authority or tool list.

**CI verdict**:
The head's CI state every gate reads (`provider::ci`): any failed check is red; anything running is pending; else green. A cancelled check run is **superseded**, and ignored, when a same-name check run from the same app passed on the head (a duplicate run, e.g. cancelled by a concurrency group); a legacy status never supersedes a check run. Any other cancelled check, required or not, is pending a rerun, never red: no sign-off acts through it, and PR Sniper never reruns it. Required-ness and provider merge state are not inputs, so the action read and the poll snapshot agree. An empty legacy combined status holds nothing.
_Avoid_: CI red for a cancelled check

**Parked LGTM**:
A primary `lgtm` accepted while pending CI alone blocks its approve or merge: the sign-off decision recorded for that revision (head SHA and state sequence). No AI slot, no wait record, no provider write. The action pipeline acts on it once CI is green on the same revision, with no further AI run. A new head, base change, new human comment or reply, new or reopened thread, any other review-revision change, or red CI revokes it before its first effect; a normal review of the new state follows. Queue: out of Ready (`waiting_on_ci`, Running **Waiting on CI**, no Ready notice), blocker `LGTM pending on revision <sha>`; **Approving**/**Merging** only once CI is green. A local Ready sign-off (no approve or merge authority) never parks; it uses a CI wait.
_Avoid_: Ready for human, external wait

**Waiting for PR author**:
Queue state. Findings or questions were successfully published, now or on an earlier pass with an own finding that still applies; author must respond or update. Sign-off summary alone never creates it.

**Needs your input**:
Queue state. Follow-up needs human judgment, findings remain local, or some findings are unpublished. Never implies the author saw unpublished feedback.
_Avoid_: Needs attention (that term is the failure group)

**Stale**:
Review superseded by a new head or base. Stale after publication is the same condition on a **Publication**: receipt kept, labeled stale, no publish against a different diff. Base move without new head needs explicit Review again. Settled stale work is never in Needs attention, its count or notifications: rests with a typed reason (superseded, awaiting change, closed, merged, repository removed or disabled, account unbound, not admitted) until the PR changes; the next head starts a new Iteration. Unsettled work (uncertain or in-flight) or a pending human decision on the PR (failure, question, confirmation) keeps it in Needs attention. Closed/merged reason follows the tracked PR lifecycle, not older closed Iterations. Projection only: upgrade reclassifies saved items; history, receipts and dismissals stay.
_Avoid_: Outdated review

**Dismiss stale review**:
Local visibility acknowledgement (full Queue view, MCP) for one exact stale PR state, scoped to its account and repository binding. Persists across refresh and restart; later head, base or meaningful PR-state changes remain eligible. Keeps history and receipts; never consumes a review baseline, retries work, ignores the PR or dismisses a GitHub review. Uncertain or in-flight work prevents dismissal and overrides an earlier acknowledgement.

**Destination**:
Exact PR, Iteration or job identity addressed by a panel route, notification or provider link. Unavailable exact identity is a missing destination; never substitutes another item.

### Publication and feedback

**Publication**:
Host-owned posting of frozen validated findings. Findings map only to verified diff lines. One pending review with explicit commit SHA, submitted as `COMMENT`; its body is the marker and canonical ` PR Sniper` only. Out-of-diff findings stay local. At most one per head per assignment unless the human asks to **Review again**. Never approves or merges. Copilot credentials never publish.
_Avoid_: Posting, sync

**Status chatter**:
Never restate open findings, report CI progress, summarize counts, or re-announce unchanged state. A revision gets exactly one of: new inline findings (optionally a findings line on the **Revision sign-off comment**), a sign-off (optionally updating that comment), or nothing. Open own threads are the record; unfixed findings stay silent, fixed ones resolve silently. Replies only answer.
_Avoid_: Summary review, still-unfixed reply, CI status comment

**Native Mutation Owner**:
Single native writer for every comment, reply, approval and merge, serial and independent of **AI Capacity**. Pause cannot undo an accepted remote write. Approval and merge are native operations, never Agent tools.
_Avoid_: Agent tool, publisher

**Approval**:
One acting-account provider vote, not one per Agent. GitHub takes no vote from the PR author (an own PR merges without one under Include self); never replaces an existing vote; an own Azure DevOps PR needs Include self. Pins `commit_id` (GitHub). Approve alone never merges.
_Avoid_: Agent vote

**Merge Readiness**:
Conditions for Approve & Merge: confirmed current-revision approval from an eligible reviewer, green current-head checks, satisfied provider rules, conflict-free CLEAN, no unresolved threads, provider-selected enabled merge method. A base that requires a merge queue is merged by enqueueing the pinned head (no method, behind allowed); a dequeue is a typed, non-parking outcome reconciled by a fresh read before a bounded re-enqueue. Admin bypass is neither queried nor used. Absent or partial evidence blocks. Merge pins `expectedHeadOid`. A merge GitHub refuses for a token lacking the `workflow` scope (typed `FORBIDDEN`, `X-OAuth-Scopes` without it, and a changed `.github/workflows/` file) is `missing_scope`: it spends no attempt and waits for a reconnect, which re-arms it. GitHub's refusal message is kept for humans, never read.
_Avoid_: Mergeable

**Unknown Publication Outcome**:
Publication or reply whose result is unconfirmed. Keeps original reconciliation controls; never shown as Done. Reconcile keeps original key and body and checks the full remote thread before any effect. An uncertain reply never authorizes another POST.
_Avoid_: Resend

**Owned Feedback**:
Feedback rooted in a comment PR Sniper published, verified by saved review, receipts, repository/account identity, commit and exact root body. Username match is insufficient. Records original owner. Unassigning keeps unresolved feedback and blocks clearance. Missing, tampered or incomplete observation is never resolved. **Agent resolve**: a Packet-mode primary may resolve only owned threads, through its `leave_comments` exit and a host `resolveReviewThread` write; never others' threads. **Reopen**: a `still_applies` reply on an own resolved thread (a correction) also unresolves it, so the provider shows the finding open. Resolvable: `fixed` with current-head evidence, `author_wont_fix` (the PR author's latest reply, by provider identity, declines and the primary accepts it with a same-thread reply), or `signed_off` (**Sign-off**: the primary's `lgtm` exit resolves its own open threads on its judgment, then acts on the assignment's authority (own PR: approves or merges only where Include self and the provider permit it, else local Ready); never others' threads). **Carried forward**: an own finding PR Sniper resolved stays settled while the thread is resolved, has no new non-PR-Sniper comment and every anchored file keeps its head blob. Legacy follow-ups never resolved.
_Avoid_: Own thread by author name, thread owner as responder

**Feedback clearance**:
Local reassessment of an owned concern needing rationale and verified source evidence, recorded by legacy reviews (history). Shown apart from provider closure; a packet exit may resolve owned threads only. Closure leaves a durable **Tombstone**; a new finding on a closed concern's file is **Held locally** for human judgment, never republished.
_Avoid_: Resolved

**Conversation Trigger**:
Eligible other-user comment on an admitted open PR, assessed by the Primary Agent alone, including unowned and non-mention threads. First observation is a baseline; history is context, not backlog. Key excludes responder role and later head. Comments between polls coalesce to the latest. PR Sniper signed replies and same-account comments never trigger.
_Avoid_: Backlog

**Follow-up**:
Legacy reply work on one external comment thread. Retired: the packet reads comments and answers through exit `reply_comments`. None admitted; unanalyzed records cancelled on startup, analyzed replies still publish and reconcile. Immutable target apart from current context. Outcomes: reply, **Quiet response** (nothing to say, never clears a concern), or human input required (no publishable body, pauses auto follow-ups for the thread). Reply posts only to a verified root, ends ` PR Sniper`, never resolves, approves or merges. Host revalidates before and after mutation.
_Avoid_: Reply job

**Acting-account mention**:
Standalone `@login` of the repository acting identity in another user's top-level comment. Routes one response to the current Primary Agent; never the Copilot identity or all Agents. Mention intent is keyed by provider, account, repository, PR and comment, not by primary, and belongs to its exact Iteration. Executed evidence is never replayed under another Agent. May admit an otherwise unadmitted PR.
_Avoid_: Mention (as generic trigger)

**Receipt**:
Minimal surviving record of a publication, action or operation: provider ownership IDs, root-body fingerprints, sticky human closures. Not an archive.

**Terminal Cleanup**:
Removal of PR detail after provider-confirmed closure or merge, established only by returned lifecycle fields of an explicit read. Absence, 404, failed read, disabled config or lost account never qualify. Keeps receipts and records of uncertain external writes. Reopen before cutover cancels; after cutover starts a new Iteration.
_Avoid_: Archive, purge

**Comment permission unverified**:
State when classic OAuth scope evidence (`repo` or `public_repo`) cannot be checked against repository visibility, or token is fine-grained. Scope is not publication authorization. No mutation probe.
