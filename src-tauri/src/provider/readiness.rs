//! Provider-neutral merge readiness, check status and reviewer outcomes.
//! Each provider maps its review, check and merge state onto these shapes
//! using the shared state vocabulary (`OPEN`, `MERGEABLE`, `SUCCESS`, ...).

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

use super::threads::TopComment;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Approve,
    Merge,
}

/// A provider's typed refusal of a sent write: nothing was applied. GitHub
/// names it by the GraphQL error `type` of a mutation whose payload is null.
/// Typed provenance; never parsed from message text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderRefusal {
    Unprocessable,
    Forbidden,
    NotFound,
    InsufficientScopes,
    /// GitHub's asynchronous merge of the pinned head ended `failed`.
    MergeFailed,
}

impl ProviderRefusal {
    /// The GraphQL error `type`s that mean the mutation was refused whole.
    pub fn graphql(kind: &str) -> Option<Self> {
        match kind {
            "UNPROCESSABLE" => Some(Self::Unprocessable),
            "FORBIDDEN" => Some(Self::Forbidden),
            "NOT_FOUND" => Some(Self::NotFound),
            "INSUFFICIENT_SCOPES" => Some(Self::InsufficientScopes),
            _ => None,
        }
    }
}

/// An OAuth scope a refused write needed and the acting token lacks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OAuthScope {
    /// Create or update `.github/workflows` files, e.g. by a merge.
    Workflow,
}

/// Longest provider refusal message kept, in characters.
pub const REFUSAL_MESSAGE_CHARS: usize = 300;

/// A provider's whole refusal of a sent write. `kind` and `missing_scope` are
/// typed (error `type`, token scope header) and drive every decision; `message`
/// is the provider's own text, sanitized and bounded, for humans only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteRefusal {
    pub kind: ProviderRefusal,
    pub missing_scope: Option<OAuthScope>,
    pub message: String,
}

/// Provider text made safe to keep and show: control characters and runs of
/// whitespace become one space, capped at [`REFUSAL_MESSAGE_CHARS`].
pub fn refusal_message(text: &str) -> String {
    let flat = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if flat.chars().count() <= REFUSAL_MESSAGE_CHARS {
        return flat;
    }
    let mut cut: String = flat.chars().take(REFUSAL_MESSAGE_CHARS - 1).collect();
    cut.push('\u{2026}');
    cut
}

/// GitHub stack membership of a PR as read. A stacked PR merges only through
/// GitHub's asynchronous merge, which also merges every open downstack PR.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "membership", rename_all = "snake_case", deny_unknown_fields)]
pub enum Stack {
    /// Not read: an observation older builds recorded.
    #[default]
    Unknown,
    Unstacked,
    /// `downstack`: the open PRs below this one, bottom first.
    Member {
        position: u32,
        downstack: Vec<u64>,
    },
}

impl Stack {
    pub fn stacked(&self) -> bool {
        matches!(self, Self::Member { .. })
    }
    /// The nearest open PR below this one: merging now would merge it too.
    pub fn waiting_on(&self) -> Option<u64> {
        match self {
            Self::Member { downstack, .. } => downstack.last().copied(),
            _ => None,
        }
    }
}

/// Merge blocker while an open PR sits below this one in its stack.
pub fn stack_blocker(below: u64) -> String {
    format!("Waiting for stack \u{b7} #{below}: the stack merges bottom-up; merging now would also merge every open PR below.")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MergeMethod {
    Merge,
    Rebase,
    Squash,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderReview {
    pub id: String,
    pub actor_id: String,
    pub head: String,
    pub state: String,
    pub body: String,
    pub submitted_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HumanThread {
    pub id: String,
    pub resolved: bool,
    pub outdated: bool,
    pub resolved_by: Option<String>,
    pub comments: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub write_capability: bool,
    pub node_id: String,
    pub repository_id: String,
    pub pull_request_id: String,
    pub account_id: String,
    pub author_id: String,
    pub head_repository_id: Option<String>,
    pub head: String,
    pub base: String,
    pub base_name: String,
    pub merge_rules: Option<Vec<Value>>,
    pub merge_rules_error: Option<String>,
    pub state: String,
    pub draft: bool,
    pub permission: String,
    pub mergeable: String,
    pub merge_state: String,
    pub review_decision: Option<String>,
    pub checks: Option<String>,
    pub check_contexts: Vec<Value>,
    pub in_merge_queue: bool,
    /// The base branch requires a merge queue: merge enqueues, never merges directly.
    #[serde(default)]
    pub merge_queue: bool,
    pub method: Option<MergeMethod>,
    pub protection: Value,
    pub threads: Vec<HumanThread>,
    pub reviews: Vec<ProviderReview>,
    pub comments: Vec<TopComment>,
    pub merged_by: Option<String>,
    pub merged_at: Option<String>,
    pub merge_commit: Option<String>,
    /// The provider accepts the author's own approval (Azure DevOps). Whether
    /// PR Sniper casts it is the assignment's Include self ([`crate::exits::gates`]).
    #[serde(default)]
    pub author_may_approve: bool,
    #[serde(default)]
    pub stack: Stack,
}

/// Merge blocker when branch protection needs an up-to-date branch.
pub const BEHIND_BASE: &str =
    "Branch is behind base; the author must update it. PR Sniper never updates branches.";

impl Observation {
    pub fn common_blocker(&self) -> Option<String> {
        if self.state != "OPEN" {
            return Some(format!("GitHub reports {}.", self.state));
        }
        if self.draft {
            return Some("Draft pull requests cannot be approved or merged.".into());
        }
        if !self.write_capability
            || !matches!(self.permission.as_str(), "WRITE" | "MAINTAIN" | "ADMIN")
        {
            return Some(
                "The acting account lacks verified repository write/review authority.".into(),
            );
        }
        self.pending_review_blocker()
    }
    fn pending_review_blocker(&self) -> Option<String> {
        self.reviews.iter().any(|r| r.state == "PENDING").then(|| {
            "An account review is still pending; it will not be submitted or replaced by automation.".into()
        })
    }
    /// Others' threads and requested changes block merge, never approval.
    pub fn discussion_blocker(&self) -> Option<String> {
        if let Some(reason) = self.pending_review_blocker() {
            return Some(reason);
        }
        if self.threads.iter().any(|t| !t.resolved) {
            return Some(
                "Unresolved provider discussions remain, including outdated threads.".into(),
            );
        }
        let mut latest = std::collections::BTreeMap::new();
        for review in &self.reviews {
            if review.state == "APPROVED"
                || review.state == "CHANGES_REQUESTED"
                || review.state == "DISMISSED"
            {
                latest.insert(&review.actor_id, review);
            }
        }
        if latest.values().any(|r| r.state == "CHANGES_REQUESTED") {
            return Some("A provider reviewer is still requesting changes.".into());
        }
        None
    }
    pub fn blocker(&self, action: Action) -> Option<String> {
        if let Some(reason) = self.common_blocker() {
            return Some(reason);
        }
        match action {
            Action::Approve if self.author_id == self.account_id && !self.author_may_approve => {
                Some("Own PR: GitHub takes no author approval vote; Include self merges it without one.".into())
            }
            Action::Approve => None,
            Action::Merge if self.discussion_blocker().is_some() => self.discussion_blocker(),
            Action::Merge if self.in_merge_queue => {
                Some("This PR is already in the provider merge queue.".into())
            }
            Action::Merge if self.merge_rules_error.is_some() => self.merge_rules_error.clone(),
            Action::Merge if self.merge_rules.is_none() => {
                Some("Active repository rules could not be verified for direct merge.".into())
            }
            // A merge queue picks its own method; only a direct merge needs one.
            Action::Merge if !self.merge_queue && self.method.is_none() => {
                Some("No provider-selected supported merge method is available.".into())
            }
            Action::Merge if self.checks.as_deref() != Some("SUCCESS") => {
                Some("Current-head CI has not been verified green.".into())
            }
            // PR Sniper never updates a branch; only the author can. A merge queue
            // tests the PR on the latest base, so behind is no blocker there.
            Action::Merge if !self.merge_queue && self.merge_state == "BEHIND" => {
                Some(BEHIND_BASE.into())
            }
            Action::Merge
                if self.mergeable != "MERGEABLE"
                    || !(self.merge_state == "CLEAN"
                        || self.merge_queue && self.merge_state == "BEHIND") =>
            {
                Some(format!(
                    "Provider merge readiness is {}/{}; no bypass is permitted.",
                    self.mergeable, self.merge_state
                ))
            }
            Action::Merge
                if self.review_decision.as_deref() == Some("REVIEW_REQUIRED")
                    || self.review_decision.as_deref() == Some("CHANGES_REQUESTED")
                    || (self.protection["requiresApprovingReviews"] == true
                        && self.review_decision.as_deref() != Some("APPROVED")) =>
            {
                Some("Provider-required reviews are not satisfied.".into())
            }
            Action::Merge => self.stack.waiting_on().map(stack_blocker),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
/// A reviewer outcome the provider recorded: an approval or a merge.
pub struct OutcomeReceipt {
    pub id: String,
    pub actor_id: String,
    pub head: String,
    pub action: Action,
    pub merge_commit: Option<String>,
    /// GitHub's asynchronous merge request this receipt answers: still running
    /// (`pending`), merged (`merge_commit`) or enqueued (neither).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge_request: Option<MergeRequest>,
}

/// A GitHub asynchronous merge request (`merge-async`): the UUID its result is
/// read by, and whether it was still running when last read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MergeRequest {
    pub uuid: String,
    #[serde(default)]
    pub pending: bool,
    /// Taken over from GitHub's `409` (a request already running, possibly
    /// someone else's): followed to its end, never attributed to this account.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub adopted: bool,
}

/// The result of an asynchronous merge request, read by its UUID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeResult {
    Pending,
    Merged {
        commit: String,
    },
    /// Added to the base's merge queue; the merge itself is observed later.
    Enqueued,
    /// Finished unmerged; GitHub's text, sanitized, for humans only.
    Failed {
        message: String,
    },
    /// Expired (kept 24 hours) or unknown: only a PR read can settle it.
    Unavailable,
}

// PR state for the heartbeat diff. `PrSnapshot` is the raw read.
// `NormalizedSnapshot` keeps only fields that change when a human-visible PR
// state changes: sorted, no timestamps, no transient provider values. Its hash
// is what the heartbeat compares.

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotCheck {
    pub name: String,
    pub status: String,
    pub conclusion: String,
    /// The app that reported a check run (`""` when unknown); `None` for a legacy
    /// status. Only [`PrSnapshot::normalize`] reads it, to drop superseded runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotComment {
    pub id: String,
    pub body: String,
    pub commit: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotThread {
    pub id: String,
    pub resolved: bool,
    pub outdated: bool,
    pub comments: Vec<SnapshotComment>,
    pub comment_total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotReview {
    pub actor: String,
    pub state: String,
    pub head: Option<String>,
}

/// Raw provider read of one PR. Public so the packet builder and exits can
/// re-read fresh state at consume time and after their own writes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrSnapshot {
    pub number: u64,
    pub pull_request_id: String,
    pub title: String,
    pub body: String,
    pub labels: Vec<String>,
    /// Source branch name; information for the packet, never part of the state hash.
    #[serde(default)]
    pub head_ref: String,
    pub head: String,
    pub base: String,
    pub state: String,
    pub draft: bool,
    pub mergeable: String,
    /// The base requires an up-to-date branch and the head is behind it (GitHub
    /// `BEHIND` outside a merge queue). Azure DevOps has no such state.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub behind: bool,
    pub review_decision: Option<String>,
    pub reviews: Vec<SnapshotReview>,
    pub checks: Vec<SnapshotCheck>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_checks: Vec<String>,
    pub check_total: u64,
    pub threads: Vec<SnapshotThread>,
    pub thread_total: u64,
    pub comments: Vec<SnapshotComment>,
    pub comment_total: u64,
}

/// A thread that arrived already resolved, as it arrived: comment id -> body digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuietThread {
    pub id: String,
    pub comments: BTreeMap<String, String>,
}

impl QuietThread {
    /// `bodies` are exactly the comments this thread arrived with.
    pub fn as_arrived<'a>(&self, bodies: impl Iterator<Item = &'a str>) -> bool {
        let mut now: Vec<String> = bodies.map(digest).collect();
        let mut then: Vec<String> = self.comments.values().cloned().collect();
        now.sort();
        then.sort();
        now == then
    }

    pub fn of(thread: &SnapshotThread) -> Self {
        Self {
            id: thread.id.clone(),
            comments: thread
                .comments
                .iter()
                .map(|c| (c.id.clone(), digest(&c.body)))
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NormalizedComment {
    pub id: String,
    pub body_hash: String,
    pub resolved: bool,
    pub outdated: bool,
    pub commit: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NormalizedSnapshot {
    pub head: String,
    pub base: String,
    pub text_hash: String,
    pub lifecycle: String,
    pub mergeable: String,
    pub review_decision: Option<String>,
    pub approvals: Vec<(String, String)>,
    pub labels: Vec<String>,
    pub checks: Vec<(String, String, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_checks: Vec<String>,
    pub check_total: u64,
    pub comments: Vec<NormalizedComment>,
    pub thread_total: u64,
    pub comment_total: u64,
}

fn digest(value: &str) -> String {
    format!("{:x}", Sha256::digest(value.as_bytes()))
}

impl PrSnapshot {
    /// Threads that arrived already resolved: none of their comments is in `known`.
    /// Status and policy bots post these; they ask nothing of a review.
    pub fn closed_on_arrival<'a>(
        &'a self,
        known: impl Fn(&str) -> bool + 'a,
    ) -> impl Iterator<Item = &'a SnapshotThread> + 'a {
        self.threads.iter().filter(move |t| {
            t.resolved && !t.comments.is_empty() && t.comments.iter().all(|c| !known(&c.id))
        })
    }

    /// Resolved threads none of whose comments `known` holds, as they arrived: the
    /// heartbeat's `recorded` arrival when there is one (a later reply or edit is
    /// then no part of it), else the thread as it is now.
    pub fn arrivals(
        &self,
        known: impl Fn(&str) -> bool,
        recorded: &[QuietThread],
    ) -> Vec<QuietThread> {
        self.closed_on_arrival(known)
            .map(|t| {
                recorded
                    .iter()
                    .find(|q| q.id == t.id)
                    .cloned()
                    .unwrap_or_else(|| QuietThread::of(t))
            })
            .collect()
    }

    /// Ids of the comments in `arrivals` that are still as they arrived.
    pub fn quiet_comments(&self, arrivals: &[QuietThread]) -> std::collections::BTreeSet<String> {
        self.threads
            .iter()
            .filter(|t| t.resolved)
            .filter_map(|t| Some((t, arrivals.iter().find(|q| q.id == t.id)?)))
            .flat_map(|(t, q)| {
                t.comments
                    .iter()
                    .filter(|c| q.comments.get(&c.id) == Some(&digest(&c.body)))
                    .map(|c| c.id.clone())
            })
            .collect()
    }

    /// This snapshot without the comments `quiet` recorded at arrival, while their
    /// thread stays resolved. A later reply or edit stays; an emptied thread goes.
    pub fn without_quiet(&self, quiet: &[QuietThread]) -> Self {
        let mut snapshot = self.clone();
        let mut removed_threads = 0;
        snapshot.threads.retain_mut(|t| {
            let Some(arrival) = quiet.iter().find(|q| q.id == t.id).filter(|_| t.resolved) else {
                return true;
            };
            let before = t.comments.len();
            t.comments
                .retain(|c| arrival.comments.get(&c.id) != Some(&digest(&c.body)));
            t.comment_total = t
                .comment_total
                .saturating_sub((before - t.comments.len()) as u64);
            let keep = !t.comments.is_empty();
            removed_threads += u64::from(!keep);
            keep
        });
        snapshot.thread_total = snapshot.thread_total.saturating_sub(removed_threads);
        snapshot
    }

    /// Stable view: sorted, deduplicated, no timestamps. A re-read of an
    /// unchanged PR yields an identical value whatever order the provider used.
    pub fn normalize(&self) -> NormalizedSnapshot {
        // PR Sniper's own sign-off comments are no PR change: never a re-review.
        let own = |c: &SnapshotComment| crate::signoff::is_sign_off(&c.body);
        let top: Vec<&SnapshotComment> = self.comments.iter().filter(|c| !own(c)).collect();
        let threads: Vec<&SnapshotThread> = self
            .threads
            .iter()
            .filter(|t| t.comments.is_empty() || !t.comments.iter().all(own))
            .collect();
        let hidden_threads = (self.threads.len() - threads.len()) as u64;
        // A sign-off reply in a thread a human also wrote in is hidden on its own.
        let hidden_comments = (self.comments.len() - top.len()) as u64
            + self
                .threads
                .iter()
                .filter(|t| !t.comments.is_empty())
                .map(|t| {
                    if t.comments.iter().all(own) {
                        t.comment_total
                    } else {
                        t.comments.iter().filter(|c| own(c)).count() as u64
                    }
                })
                .sum::<u64>();
        let lifecycle = match self.state.as_str() {
            "MERGED" => "merged",
            "CLOSED" => "closed",
            _ if self.draft => "draft",
            _ => "open",
        };
        // UNKNOWN is a transient provider computation, not a PR change.
        let mergeable = if self.mergeable == "CONFLICTING" {
            "conflicting"
        } else if self.behind {
            "behind"
        } else {
            "ok"
        };
        let mut labels = self.labels.clone();
        labels.sort();
        labels.dedup();
        let mut approvals: Vec<_> = self
            .reviews
            .iter()
            .filter(|r| r.state == "APPROVED")
            .map(|r| (r.actor.clone(), r.head.clone().unwrap_or_default()))
            .collect();
        approvals.sort();
        approvals.dedup();
        // A cancelled run superseded by a passed same-app run is a duplicate, not CI.
        let signals: Vec<_> = self
            .checks
            .iter()
            .map(|c| super::ci::CheckSignal {
                name: &c.name,
                app: c.app.as_deref(),
                outcome: if c.status == "COMPLETED" && c.conclusion == "CANCELLED" {
                    super::ci::CheckOutcome::Cancelled
                } else if c.status == "COMPLETED"
                    && matches!(c.conclusion.as_str(), "SUCCESS" | "NEUTRAL" | "SKIPPED")
                {
                    super::ci::CheckOutcome::Passed
                } else {
                    super::ci::CheckOutcome::Pending
                },
            })
            .collect();
        let mut checks: Vec<_> = self
            .checks
            .iter()
            .zip(&signals)
            .filter(|(_, signal)| !super::ci::superseded(signal, &signals))
            .map(|(c, _)| {
                (
                    c.name.clone(),
                    check_status(&c.status).to_string(),
                    c.conclusion.to_ascii_lowercase(),
                )
            })
            .collect();
        checks.sort();
        checks.dedup();
        let mut required_checks = self.required_checks.clone();
        required_checks.sort();
        required_checks.dedup();
        let mut comments: Vec<_> = top
            .iter()
            .map(|c| NormalizedComment {
                id: c.id.clone(),
                body_hash: digest(&c.body),
                resolved: false,
                outdated: false,
                commit: c.commit.clone(),
            })
            .collect();
        for thread in &threads {
            for c in thread.comments.iter().filter(|c| !own(c)) {
                comments.push(NormalizedComment {
                    id: c.id.clone(),
                    body_hash: digest(&c.body),
                    resolved: thread.resolved,
                    outdated: thread.outdated,
                    commit: c.commit.clone(),
                });
            }
        }
        comments.sort_by(|a, b| a.id.cmp(&b.id));
        comments.dedup_by(|a, b| a.id == b.id);
        NormalizedSnapshot {
            head: self.head.clone(),
            base: self.base.clone(),
            text_hash: digest(&format!("{}\n{}", self.title, self.body)),
            lifecycle: lifecycle.into(),
            mergeable: mergeable.into(),
            review_decision: self.review_decision.clone(),
            approvals,
            labels,
            checks,
            required_checks,
            check_total: self.check_total,
            comments,
            thread_total: self.thread_total.saturating_sub(hidden_threads),
            comment_total: (self.comment_total
                + self.threads.iter().map(|t| t.comment_total).sum::<u64>())
            .saturating_sub(hidden_comments),
        }
    }
}

fn check_status(status: &str) -> &'static str {
    match status {
        "COMPLETED" | "SUCCESS" | "FAILURE" | "ERROR" => "done",
        _ => "pending",
    }
}

impl NormalizedSnapshot {
    /// The head's CI verdict ([`super::ci`]). [`PrSnapshot::normalize`] already
    /// dropped superseded runs, so every cancelled check left waits for a rerun.
    fn ci_verdict(&self) -> super::ci::CiVerdict {
        use super::ci::CiVerdict;
        let failed = |c: &str| {
            matches!(
                c,
                "failure" | "error" | "timed_out" | "action_required" | "startup_failure"
            )
        };
        if self.checks.is_empty() {
            CiVerdict::None
        } else if self.checks.iter().any(|(_, _, c)| failed(c)) {
            CiVerdict::Red
        } else if self
            .checks
            .iter()
            .any(|(_, status, c)| status == "pending" || c == "cancelled")
        {
            CiVerdict::Pending
        } else {
            CiVerdict::Green
        }
    }

    pub fn ci_pending(&self) -> bool {
        !self.ci_failed()
            && (self.ci_verdict() == super::ci::CiVerdict::Pending
                || self
                    .required_checks
                    .iter()
                    .any(|required| !self.checks.iter().any(|(name, _, _)| name == required)))
    }

    /// No check reported and none required: CI not created yet, or no CI at all.
    /// Not pending: a local sign-off judged on it (conflicts) must not toss.
    pub fn ci_unknown(&self) -> bool {
        self.checks.is_empty() && self.required_checks.is_empty()
    }

    /// CI settled green: checks reported, none pending or failed.
    pub fn ci_green(&self) -> bool {
        !self.checks.is_empty() && !self.ci_failed() && !self.ci_pending()
    }

    /// CI failed on the head: a check concluded as a failure. A cancelled check is
    /// never a failure: superseded it is ignored, else it awaits a rerun.
    pub fn ci_failed(&self) -> bool {
        self.ci_verdict() == super::ci::CiVerdict::Red
    }

    /// The review revision: what a review reads. CI progress and results,
    /// mergeability and labels are provider metadata for the same code and
    /// conversation; exit gates read them fresh instead.
    pub fn review_view(&self) -> Self {
        Self {
            mergeable: String::new(),
            labels: Vec::new(),
            checks: Vec::new(),
            required_checks: Vec::new(),
            check_total: 0,
            ..self.clone()
        }
    }

    /// Hash of the review revision ([`Self::review_view`]); what the heartbeat compares.
    pub fn hash(&self) -> String {
        digest(&serde_json::to_string(&self.review_view()).expect("normalized snapshot serializes"))
    }

    /// Hash of the whole snapshot, as baselines were recorded before
    /// [`Self::hash`] left out CI and metadata. Only translates stored hashes.
    pub fn legacy_hash(&self) -> String {
        digest(&serde_json::to_string(self).expect("normalized snapshot serializes"))
    }
}

/// Compact packet-time state: enough to tell the host's own writes from anyone
/// else's change after an exit, without comment authors.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateMarks {
    /// Acting account as snapshot reviews name it (GitHub login, Azure DevOps id):
    /// its approval is an own write.
    pub actor: String,
    /// Digest of the review revision's non-conversation fields except the review
    /// decision and own approval. CI, mergeability and labels are not review changes.
    pub fields: String,
    pub review_decision: Option<String>,
    /// The acting account approved the head.
    pub own_approval: bool,
    /// Comment id -> body digest.
    pub comments: BTreeMap<String, String>,
    pub resolved_threads: Vec<String>,
}

/// Ids the host itself wrote after the packet: comments (batch and replies),
/// threads it resolved and threads it reopened.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OwnWrites {
    pub comments: std::collections::BTreeSet<String>,
    pub resolved_threads: std::collections::BTreeSet<String>,
    pub reopened_threads: std::collections::BTreeSet<String>,
}

impl StateMarks {
    pub fn of(snapshot: &PrSnapshot, actor: &str) -> Self {
        let n = snapshot.normalize();
        let approvals: Vec<_> = n.approvals.iter().filter(|(a, _)| a != actor).collect();
        let fields =
            digest(&json!([n.head, n.base, n.text_hash, n.lifecycle, approvals]).to_string());
        let comments = snapshot
            .comments
            .iter()
            .chain(snapshot.threads.iter().flat_map(|t| &t.comments))
            .map(|c| (c.id.clone(), digest(&c.body)))
            .collect();
        Self {
            actor: actor.into(),
            fields,
            review_decision: snapshot.review_decision.clone(),
            own_approval: snapshot.reviews.iter().any(|r| {
                r.actor == actor
                    && r.state == "APPROVED"
                    && r.head.as_deref() == Some(&snapshot.head)
            }),
            comments,
            resolved_threads: snapshot
                .threads
                .iter()
                .filter(|t| t.resolved)
                .map(|t| t.id.clone())
                .collect(),
        }
    }

    /// `fresh` holds a change that is not one of `own`: a new or edited comment,
    /// a thread resolved or reopened by someone else, or any other field.
    /// Threads that arrived resolved (`recorded` by the heartbeat, or none of whose
    /// comments the packet or `own` holds) are no change while still as they arrived.
    pub fn external(&self, fresh: &PrSnapshot, own: &OwnWrites, recorded: &[QuietThread]) -> bool {
        let now = Self::of(fresh, &self.actor);
        let quiet = fresh.quiet_comments(&fresh.arrivals(
            |id| self.comments.contains_key(id) || own.comments.contains(id),
            recorded,
        ));
        if now.fields != self.fields
            || (now.review_decision != self.review_decision
                && now.own_approval == self.own_approval)
        {
            return true;
        }
        if now
            .comments
            .iter()
            .any(|(id, body)| match self.comments.get(id) {
                Some(before) => before != body,
                None => !own.comments.contains(id) && !quiet.contains(id),
            })
        {
            return true;
        }
        fresh.threads.iter().any(|t| {
            // A thread the host wrote must hold the state that write set; others the
            // packet state.
            let expected = if own.reopened_threads.contains(&t.id) {
                false
            } else if own.resolved_threads.contains(&t.id)
                || t.comments.iter().any(|c| quiet.contains(&c.id))
            {
                true
            } else {
                self.resolved_threads.contains(&t.id)
            };
            t.resolved != expected
        })
    }
}

/// Raw check log bytes; `truncated_head` when only the tail was kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobLog {
    pub bytes: Vec<u8>,
    pub truncated_head: bool,
}
