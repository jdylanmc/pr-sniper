//! Pure gate table: which exits the host offers for a PR state, and why not.
//! Run at packet build (offered set + reasons in the packet) and again at exit time.

use super::{Exit, ExitCall, LgtmAction, WaitReason};
use crate::provider::{Action, Observation, ProviderCapabilities};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ci {
    Red,
    Pending,
    Green,
    /// No checks reported, or not verifiable.
    Unknown,
}

/// A merge blocker only the PR author can clear by updating the branch. PR Sniper
/// never updates a branch; it approves and leaves the merge pending.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeBlock {
    /// Branch protection requires an up-to-date branch and the head is behind base.
    BehindBase,
    Conflicts,
    /// An open PR sits below this one in its GitHub stack. Not the author's to
    /// fix: the stack merges bottom-up, so it clears when the PRs below merge.
    Stack,
}

impl MergeBlock {
    pub fn label(self) -> &'static str {
        match self {
            Self::BehindBase => "behind base",
            Self::Conflicts => "conflicts",
            Self::Stack => "stack",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Grants {
    pub comment: bool,
    pub reply: bool,
    pub approve: bool,
    pub merge: bool,
    pub include_self: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    pub open: bool,
    pub draft: bool,
    pub ci: Ci,
    pub conflicts: bool,
    pub required_reviews_unmet: bool,
    pub changes_requested: bool,
    pub unresolved_threads: bool,
    pub author_is_acting: bool,
    pub already_approved: bool,
    /// Provider reason approve is unavailable beyond the table (e.g. no write access).
    pub approve_blocker: Option<String>,
    /// Provider reason merge is unavailable beyond the table (queue, rules, method).
    pub merge_blocker: Option<String>,
    /// Gates remaining after only observable external prerequisites are satisfied.
    pub wait_approve_blocker: Option<String>,
    pub wait_merge_blocker: Option<String>,
    /// Mergeability only the author can fix (behind base, conflicts).
    pub merge_pending: Option<MergeBlock>,
    /// The provider merge blocker were the branch mergeable (and, with conflicts
    /// and no checks reported, CI not run because of them).
    pub merge_blocker_if_mergeable: Option<String>,
    /// The facts once a sign-off resolved its own open threads ([`sign_off_facts`]).
    /// `None`: unknown, so a sign-off is judged on the facts as they are.
    pub sign_off: Option<Box<Facts>>,
}

impl Default for Facts {
    fn default() -> Self {
        Self {
            open: true,
            draft: false,
            ci: Ci::Green,
            conflicts: false,
            required_reviews_unmet: false,
            changes_requested: false,
            unresolved_threads: false,
            author_is_acting: false,
            already_approved: false,
            approve_blocker: None,
            merge_blocker: None,
            wait_approve_blocker: None,
            wait_merge_blocker: None,
            merge_pending: None,
            merge_blocker_if_mergeable: None,
            sign_off: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct GateInput {
    /// The assignment's configured tool ids.
    pub tools: Vec<String>,
    pub primary: bool,
    pub grants: Grants,
    pub review_drafts: bool,
    /// What the repository's provider offers; an unavailable outcome is denied.
    pub capabilities: ProviderCapabilities,
    pub facts: Facts,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "offer", content = "reason", rename_all = "snake_case")]
pub enum Offer {
    Offered,
    Denied(String),
}

impl Offer {
    pub fn is_offered(&self) -> bool {
        matches!(self, Offer::Offered)
    }
}

impl Facts {
    /// Normalize a provider observation. Unknown CI is never green.
    pub fn from_observation(o: &Observation) -> Self {
        // Test only whether other gates forbid waiting. Action gates always use `o`.
        let mut actionable = o.clone();
        actionable.draft = false;
        actionable.checks = Some("SUCCESS".into());
        actionable.mergeable = "MERGEABLE".into();
        actionable.merge_state = "CLEAN".into();
        actionable.review_decision = Some("APPROVED".into());
        actionable.stack = crate::provider::Stack::Unstacked;
        let conflicts = o.mergeable == "CONFLICTING" || o.merge_state == "DIRTY";
        let merge_pending = if conflicts {
            Some(MergeBlock::Conflicts)
        } else if o.merge_state == "BEHIND" && !o.merge_queue {
            Some(MergeBlock::BehindBase)
        } else if o.stack.waiting_on().is_some() {
            Some(MergeBlock::Stack)
        } else {
            None
        };
        let mut mergeable = o.clone();
        mergeable.mergeable = "MERGEABLE".into();
        mergeable.merge_state = "CLEAN".into();
        mergeable.stack = crate::provider::Stack::Unstacked;
        if conflicts && ci_not_run(o) {
            mergeable.checks = Some("SUCCESS".into());
        }
        let mut latest = std::collections::BTreeMap::new();
        for review in &o.reviews {
            if matches!(
                review.state.as_str(),
                "APPROVED" | "CHANGES_REQUESTED" | "DISMISSED"
            ) {
                latest.insert(review.actor_id.as_str(), review);
            }
        }
        Self {
            open: o.state == "OPEN",
            draft: o.draft,
            ci: ci(o),
            conflicts,
            required_reviews_unmet: o.review_decision.as_deref() == Some("REVIEW_REQUIRED")
                || (o.protection["requiresApprovingReviews"] == true
                    && !matches!(
                        o.review_decision.as_deref(),
                        Some("APPROVED" | "CHANGES_REQUESTED")
                    )),
            changes_requested: o.review_decision.as_deref() == Some("CHANGES_REQUESTED")
                || latest
                    .iter()
                    .any(|(actor, r)| *actor != o.account_id && r.state == "CHANGES_REQUESTED"),
            unresolved_threads: o.threads.iter().any(|t| !t.resolved),
            author_is_acting: o.author_id == o.account_id,
            already_approved: latest
                .get(o.account_id.as_str())
                .is_some_and(|r| r.state == "APPROVED" && r.head == o.head),
            approve_blocker: o.blocker(Action::Approve),
            merge_blocker: o.blocker(Action::Merge),
            wait_approve_blocker: actionable.blocker(Action::Approve),
            wait_merge_blocker: actionable.blocker(Action::Merge),
            merge_pending,
            merge_blocker_if_mergeable: mergeable.blocker(Action::Merge),
            sign_off: None,
        }
    }
}

/// The facts as they will be once a sign-off resolved `own` (this assignment's open
/// threads): those threads resolved, and a provider merge state `BLOCKED` while they
/// were open read as clean, since resolving them may be what unblocks it. Every other
/// gate is unchanged; the action re-reads the real state before approving or merging.
pub fn sign_off_facts(o: &Observation, own: &[String]) -> Facts {
    let mut after = o.clone();
    let mut resolved = false;
    for thread in after
        .threads
        .iter_mut()
        .filter(|t| !t.resolved && own.contains(&t.id))
    {
        thread.resolved = true;
        resolved = true;
    }
    if resolved && after.merge_state == "BLOCKED" && after.threads.iter().all(|t| t.resolved) {
        after.merge_state = "CLEAN".into();
    }
    Facts::from_observation(&after)
}

/// GitHub reported no check run or status at all for the head.
pub fn ci_not_run(o: &Observation) -> bool {
    o.checks.is_none() && o.check_contexts.is_empty()
}

/// The checks CI waits for: unfinished check runs, pending statuses, and cancelled
/// checks that need a rerun ([`crate::provider::ci`]). A status marked `ci: false`
/// (an Azure DevOps status, not a build) never holds the vote.
pub fn pending_checks(o: &Observation) -> Vec<String> {
    let mut pending: Vec<String> = o
        .check_contexts
        .iter()
        .filter(|c| c["ci"] != false)
        .filter_map(|c| match c["__typename"].as_str() {
            Some("CheckRun") if c["status"] != "COMPLETED" => c["name"].as_str(),
            Some("StatusContext")
                if matches!(c["state"].as_str(), Some("PENDING" | "EXPECTED")) =>
            {
                c["context"].as_str()
            }
            _ => None,
        })
        .map(str::to_owned)
        .collect();
    let signals = ci_signals(o);
    pending.extend(
        crate::provider::ci::needs_rerun(&signals)
            .into_iter()
            .map(|name| format!("{name}: cancelled, needs a rerun")),
    );
    pending
}

fn ci_signals(o: &Observation) -> Vec<crate::provider::ci::CheckSignal<'_>> {
    o.check_contexts
        .iter()
        .map(crate::provider::ci::context_signal)
        .collect()
}

/// A cancelled check is never red: superseded it is ignored, else CI waits for its
/// rerun ([`crate::provider::ci`]).
fn ci(o: &Observation) -> Ci {
    match o.checks.as_deref() {
        Some("SUCCESS") => Ci::Green,
        Some("FAILURE" | "ERROR") => Ci::Red,
        Some(_) => {
            if crate::provider::ci::verdict(&ci_signals(o)) == crate::provider::ci::CiVerdict::Red {
                Ci::Red
            } else {
                Ci::Pending
            }
        }
        None => Ci::Unknown,
    }
}

/// The exits this assignment is offered, in a stable order, each offered or denied with a
/// short reason. Exits outside the assignment's tool set or role are absent.
pub fn offered(input: &GateInput) -> Vec<(Exit, Offer)> {
    let f = &input.facts;
    Exit::ALL
        .into_iter()
        .filter(|exit| {
            *exit == Exit::Lgtm
                || input.tools.iter().any(|tool| tool == exit.id())
                // Any primary may hold for CI that alone blocks its sign-off.
                || (*exit == Exit::Wait && ci_blocks_only_sign_off(input))
        })
        .filter(|exit| match exit {
            Exit::SubmitReport => !input.primary,
            Exit::SubmitVerdict => false,
            Exit::PanicExit => true,
            _ => input.primary,
        })
        .map(|exit| {
            let offer = match exit {
                Exit::SubmitReport
                | Exit::SubmitVerdict
                | Exit::PanicExit
                | Exit::ReadyForHuman => Offer::Offered,
                Exit::LeaveComments => {
                    if !input.grants.comment {
                        Offer::Denied("No Publish Comment grant.".into())
                    } else if !f.open {
                        Offer::Denied("PR is closed or merged.".into())
                    } else if f.draft && !input.review_drafts {
                        Offer::Denied("PR is draft and Review drafts is off.".into())
                    } else {
                        Offer::Offered
                    }
                }
                Exit::ApprovePullRequest => {
                    approve_denial(input).map_or(Offer::Offered, Offer::Denied)
                }
                Exit::ApproveAndMerge => merge_denial(input).map_or(Offer::Offered, Offer::Denied),
                // Judged on the state after its own resolutions; ownership is
                // re-verified on a fresh read when it is called.
                Exit::Lgtm => {
                    let mut after = input.clone();
                    if let Some(facts) = &f.sign_off {
                        after.facts = (**facts).clone();
                    }
                    match lgtm_denial(&after) {
                        None => Offer::Offered,
                        // Parked LGTM: the host acts once CI is green on this revision.
                        Some(_) if lgtm_parks(input) => Offer::Offered,
                        // Still callable: its exit-time gate re-reads CI.
                        Some(_) if ci_blocks_only_sign_off(input) => {
                            Offer::Denied(CI_PENDING_SIGN_OFF.into())
                        }
                        Some(reason) => Offer::Denied(reason),
                    }
                }
                Exit::Wait => {
                    if wait_reasons(input).is_empty() {
                        Offer::Denied(
                            "No observable external prerequisite to an enabled action.".into(),
                        )
                    } else {
                        Offer::Offered
                    }
                }
            };
            (exit, offer)
        })
        .collect()
}

/// Pending CI is the only gate between this primary and its sign-off, whatever its
/// authority (local Ready, approve or merge) and tool set.
pub fn ci_blocks_only_sign_off(input: &GateInput) -> bool {
    if !input.primary || input.facts.ci != Ci::Pending {
        return false;
    }
    let mut green = input.clone();
    if let Some(facts) = &input.facts.sign_off {
        green.facts = (**facts).clone();
    }
    // Provider blockers as they would read with CI green, on the same facts the
    // sign-off is judged on; other gates still deny. The would-be-mergeable merge
    // blocker drops its CI part too: behind base or conflicts never refuse a sign-off.
    green.facts.ci = Ci::Green;
    green.facts.approve_blocker = green.facts.wait_approve_blocker.clone();
    green.facts.merge_blocker = green.facts.wait_merge_blocker.clone();
    green.facts.merge_blocker_if_mergeable = green.facts.wait_merge_blocker.clone();
    lgtm_denial(&green).is_none()
}

/// A sign-off that pending CI alone blocks, with an approve or merge to defer: the
/// host records it as a **Parked LGTM** for this revision and acts once CI is green
/// (`actions::packet`), with no further AI run. A local Ready sign-off has nothing to
/// defer and still waits for CI.
pub fn lgtm_parks(input: &GateInput) -> bool {
    ci_blocks_only_sign_off(input) && lgtm_action(input) != LgtmAction::Ready
}

/// `lgtm`'s denial while pending CI alone blocks it. The exit stays callable so a
/// run whose CI turns green before it exits can still sign off.
pub const CI_PENDING_SIGN_OFF: &str =
    "CI is pending. Wait for it, or call lgtm if it turns green before you exit.";

/// The exits a run may call: the offered ones, plus `lgtm` while pending CI alone
/// blocks it, so CI settling mid-run never strands the primary.
pub fn callable(input: &GateInput, exits: &[(Exit, Offer)]) -> Vec<Exit> {
    exits
        .iter()
        .filter(|(exit, offer)| {
            offer.is_offered() || (*exit == Exit::Lgtm && ci_blocks_only_sign_off(input))
        })
        .map(|(exit, _)| *exit)
        .collect()
}

pub fn wait_reasons(input: &GateInput) -> Vec<WaitReason> {
    let mut reasons = gated_wait_reasons(input);
    if !reasons.contains(&WaitReason::Ci) && ci_blocks_only_sign_off(input) {
        reasons.insert(0, WaitReason::Ci);
    }
    reasons
}

fn gated_wait_reasons(input: &GateInput) -> Vec<WaitReason> {
    let f = &input.facts;
    if !input.primary
        || !f.open
        || f.conflicts
        || f.ci == Ci::Red
        || f.changes_requested
        || f.unresolved_threads
    {
        return vec![];
    }
    let merge = input.grants.merge
        && input.capabilities.approve_and_merge.is_available()
        && input.tools.iter().any(|t| t == Exit::ApproveAndMerge.id())
        && (!f.author_is_acting || input.grants.include_self)
        && f.wait_merge_blocker.is_none();
    let approve = (input.grants.approve || input.grants.merge)
        && input.capabilities.approve.is_available()
        && input
            .tools
            .iter()
            .any(|t| t == Exit::ApprovePullRequest.id())
        && !(f.author_is_acting && self_approval_denial(input).is_some())
        && f.wait_approve_blocker.is_none();
    let mut reasons = Vec::new();
    if merge && f.ci == Ci::Pending {
        reasons.push(WaitReason::Ci);
    }
    if (approve || merge) && f.draft {
        reasons.push(WaitReason::Draft);
    }
    // Do not wait for a vote this assignment can supply itself.
    if merge && f.required_reviews_unmet && (f.already_approved || !approve) {
        reasons.push(WaitReason::RequiredReviews);
    }
    reasons
}

/// Denial of an outcome the repository's provider does not offer.
pub const UNSUPPORTED: &str = "The repository's provider does not offer this action.";

/// Denial of an action on the acting account's own PR while Include self is off.
pub const SELF_EXCLUDED: &str =
    "Own PR: Include self is off. Turn it on in the assignment to act on own PRs.";

/// Why the acting account casts no approval vote on its own PR, and what happens
/// instead: the provider takes no author vote (merge without one under Include
/// self), or it permits one and Include self is off.
fn self_approval_denial(input: &GateInput) -> Option<String> {
    let include_self = input.grants.include_self;
    match input.capabilities.self_approval_denial {
        Some(fact) if !include_self => Some(format!(
            "Own PR: {fact} Include self is off; turn it on to merge own PRs without a vote."
        )),
        Some(fact)
            if input.grants.merge && input.capabilities.approve_and_merge.is_available() =>
        {
            Some(format!(
                "Own PR: {fact} Include self is on: use the merge exit, which merges without a vote."
            ))
        }
        Some(fact) => Some(format!(
            "Own PR: {fact} Include self merges own PRs only with Approve & Merge."
        )),
        None if !include_self => Some(SELF_EXCLUDED.into()),
        None => None,
    }
}

fn approve_denial(input: &GateInput) -> Option<String> {
    let f = &input.facts;
    Some(if !(input.grants.approve || input.grants.merge) {
        "No Approve grant.".into()
    } else if !input.capabilities.approve.is_available() {
        UNSUPPORTED.into()
    } else if !f.open {
        "PR is closed or merged.".into()
    } else if f.draft {
        "PR is draft. Do not approve.".into()
    } else if f.conflicts {
        // PR-state reasons first: they tell the agent what to comment.
        "Merge conflicts. Do not approve. Say so with resolution advice.".into()
    } else if f.ci == Ci::Red {
        "CI is red. Do not approve. Comment the fix if you know it.".into()
    } else if let Some(reason) = self_approval_denial(input).filter(|_| f.author_is_acting) {
        reason
    } else {
        return f.approve_blocker.clone();
    })
}

fn merge_denial(input: &GateInput) -> Option<String> {
    let f = &input.facts;
    if !input.grants.merge {
        return Some("No Approve & Merge grant.".into());
    }
    if !input.capabilities.approve_and_merge.is_available() {
        return Some(UNSUPPORTED.into());
    }
    if !f.author_is_acting {
        if let Some(reason) = approve_denial(input) {
            return Some(reason);
        }
    }
    Some(if !f.open {
        "PR is closed or merged.".into()
    } else if f.draft {
        "PR is draft. Do not merge.".into()
    } else if f.conflicts {
        "Merge conflicts. Do not merge.".into()
    } else if f.ci == Ci::Red {
        "CI is red. Do not merge.".into()
    } else if f.author_is_acting && !input.grants.include_self {
        // An own PR merges without an approval vote, only under Include self.
        SELF_EXCLUDED.into()
    } else if f.ci == Ci::Pending {
        "CI is pending. Cannot merge yet.".into()
    } else if f.ci == Ci::Unknown {
        "CI not verified green. Cannot merge.".into()
    } else if f.required_reviews_unmet {
        "Required reviews unmet. Cannot merge.".into()
    } else if f.changes_requested {
        "Changes requested by a reviewer. Cannot merge.".into()
    } else if f.unresolved_threads {
        "Unresolved threads remain. Cannot merge.".into()
    } else {
        return f.merge_blocker.clone();
    })
}

/// Include self casts the Approve vote on an own PR: the provider permits
/// self-approval and the sign-off approves. Grants and provider decide it, never
/// the tool list or this revision's gates.
pub fn self_approves(input: &GateInput) -> bool {
    input.grants.include_self
        && input.capabilities.self_approval_denial.is_none()
        && lgtm_action(input) == LgtmAction::Approve
}

/// The sign-off's action: the strongest granted authority this PR can ever take. The
/// tool list only gates the legacy explicit approve exits. On its own PR the acting
/// account approves only when the provider permits it under Include self, and merges
/// only with Include self; otherwise its sign-off is a local Ready, so a clean review
/// still settles instead of waiting on the author.
pub fn lgtm_action(input: &GateInput) -> LgtmAction {
    let capabilities = &input.capabilities;
    let own = input.facts.author_is_acting;
    if input.grants.merge
        && capabilities.approve_and_merge.is_available()
        && (!own || input.grants.include_self)
    {
        LgtmAction::Merge
    } else if (input.grants.approve || input.grants.merge)
        && capabilities.approve.is_available()
        && (!own || self_approval_denial(input).is_none())
    {
        LgtmAction::Approve
    } else {
        LgtmAction::Ready
    }
}

/// Why a sign-off is refused on these facts: the facts after its own resolutions.
/// Mergeability only the author can fix (behind base, conflicts) never refuses it:
/// it approves and leaves the merge pending. Merge itself still needs every gate.
pub fn lgtm_denial(input: &GateInput) -> Option<String> {
    let f = &input.facts;
    Some(if !input.primary {
        "lgtm is primary-only.".into()
    } else if !f.open {
        "PR is closed or merged.".into()
    } else if f.draft {
        "PR is draft. Do not sign off.".into()
    } else if f.ci == Ci::Red {
        "CI is red. Do not sign off.".into()
    } else if f.ci == Ci::Pending {
        "CI is pending. Do not sign off until it is green.".into()
    } else if f.ci != Ci::Green && !(f.conflicts && f.ci == Ci::Unknown) {
        // With conflicts GitHub may run no checks at all: approval proceeds, merge waits.
        "CI not verified green. Do not sign off.".into()
    } else if f.changes_requested {
        "Changes requested by a reviewer. Do not sign off.".into()
    } else if f.unresolved_threads {
        "Unresolved threads not rooted in your own findings remain. They need the author's fix or reply; lgtm cannot clear them.".into()
    } else {
        let approvable = mergeable(input);
        return match lgtm_action(input) {
            LgtmAction::Ready => None,
            LgtmAction::Approve => approve_denial(&approvable),
            // Self-authored: nothing to approve, so the merge is the whole action.
            // A stack below clears by itself (bottom-up), so it never refuses the sign-off.
            LgtmAction::Merge
                if f.author_is_acting && f.merge_pending != Some(MergeBlock::Stack) =>
            {
                merge_denial(input)
            }
            LgtmAction::Merge => merge_denial(&approvable),
        };
    })
}

/// `input` as if the author had updated the branch: the gates a sign-off's
/// approval and the rest of its merge are judged on.
fn mergeable(input: &GateInput) -> GateInput {
    let mut out = input.clone();
    if out.facts.conflicts && out.facts.ci == Ci::Unknown {
        out.facts.ci = Ci::Green;
    }
    if out.facts.conflicts || out.facts.merge_pending.is_some() {
        out.facts.conflicts = false;
        out.facts.merge_blocker = out.facts.merge_blocker_if_mergeable.clone();
    }
    out
}

/// The approval half of a sign-off's action: mergeability never blocks it.
pub fn sign_off_approval(input: &GateInput) -> GateInput {
    mergeable(input)
}

/// Approving a head we already approved is a successful no-op.
pub fn approve_is_idempotent(input: &GateInput) -> bool {
    input.facts.already_approved
}

/// Exit-time check: the call must still be offered and its parts granted.
pub fn check_call(input: &GateInput, call: &ExitCall) -> Result<(), String> {
    match offered(input).into_iter().find(|(e, _)| *e == call.exit()) {
        None => return Err("Exit not available. Pick another.".into()),
        Some((_, Offer::Denied(reason))) => return Err(reason),
        Some((_, Offer::Offered)) => {}
    }
    if let ExitCall::Wait { reason } = call {
        if !wait_reasons(input).contains(reason) {
            return Err(
                "That external prerequisite is not currently observed for an enabled action."
                    .into(),
            );
        }
    }
    if let ExitCall::LeaveComments {
        reply_comments,
        resolve_own_threads,
        ..
    } = call
    {
        if !reply_comments.is_empty() && !input.grants.reply {
            return Err("No Reply Comment grant. Drop reply_comments.".into());
        }
        if !resolve_own_threads.is_empty() && !input.grants.reply {
            return Err("No grant to resolve threads. Drop resolve_own_threads.".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
