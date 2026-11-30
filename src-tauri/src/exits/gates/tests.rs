use super::*;
use crate::exits::ReplyComment;
use crate::github::actions::{HumanThread, ProviderReview};
use crate::storage::ProviderId;
use serde_json::json;

const ALL_TOOLS: [&str; 6] = [
    "leave_comments",
    "ready_for_human",
    "approve_pull_request",
    "approve_and_merge",
    "panic_exit",
    "submit_report",
];

fn base() -> GateInput {
    GateInput {
        tools: ALL_TOOLS.map(String::from).to_vec(),
        primary: true,
        grants: Grants {
            comment: true,
            reply: true,
            approve: true,
            merge: true,
            include_self: false,
        },
        review_drafts: false,
        capabilities: ProviderCapabilities::of(&ProviderId::Github),
        facts: Facts::default(),
    }
}

fn offer(input: &GateInput, exit: Exit) -> Option<Offer> {
    offered(input)
        .into_iter()
        .find(|(e, _)| *e == exit)
        .map(|(_, o)| o)
}

fn is_offered(input: &GateInput, exit: Exit) -> bool {
    offer(input, exit).is_some_and(|o| o.is_offered())
}

#[test]
fn wait_requires_a_concrete_prerequisite_to_an_enabled_action() {
    let mut input = base();
    input.tools.push("wait".into());
    input.facts.ci = Ci::Pending;
    assert_eq!(wait_reasons(&input), [WaitReason::Ci]);
    assert!(is_offered(&input, Exit::Wait));
    type Edit = fn(&mut GateInput);
    // Pending CI alone blocking the sign-off is a wait for any primary,
    // whatever its authority or tool set.
    let any_primary: [Edit; 5] = [
        |i| i.grants.merge = false,
        |i| i.tools.retain(|t| t != "approve_and_merge"),
        |i| i.tools.retain(|t| t != "wait"),
        |i| {
            i.grants.merge = false;
            i.grants.approve = false;
            i.tools.clear();
        },
        // Own PR without Include self: a local Ready sign-off, still blocked by CI.
        |i| i.facts.author_is_acting = true,
    ];
    for edit in any_primary {
        let mut primary = input.clone();
        edit(&mut primary);
        assert_eq!(wait_reasons(&primary), [WaitReason::Ci], "{primary:?}");
        assert!(is_offered(&primary, Exit::Wait), "{primary:?}");
    }
    let denied: [Edit; 6] = [
        |i| i.primary = false,
        |i| i.facts.ci = Ci::Red,
        |i| i.facts.ci = Ci::Unknown,
        |i| i.facts.unresolved_threads = true,
        |i| i.facts.changes_requested = true,
        |i| i.facts.wait_merge_blocker = Some("Permission unavailable".into()),
    ];
    for edit in denied {
        let mut blocked = input.clone();
        edit(&mut blocked);
        assert!(!is_offered(&blocked, Exit::Wait), "{blocked:?}");
    }
    input.facts.ci = Ci::Green;
    input.facts.required_reviews_unmet = true;
    assert!(
        !is_offered(&input, Exit::Wait),
        "supply the permitted own vote before waiting"
    );
    assert!(is_offered(&input, Exit::ApprovePullRequest));
    input.facts.already_approved = true;
    assert_eq!(wait_reasons(&input), [WaitReason::RequiredReviews]);
    input.grants.merge = false;
    assert!(
        !is_offered(&input, Exit::Wait),
        "approve-only must not wait for reviews"
    );
    input.facts.draft = true;
    assert_eq!(wait_reasons(&input), [WaitReason::Draft]);
    input.grants.approve = false;
    assert!(
        !is_offered(&input, Exit::Wait),
        "comment-only must not wait for merge"
    );
}

#[test]
fn the_decided_scenario_table() {
    use Exit::{
        ApproveAndMerge as Merge, ApprovePullRequest as Approve, LeaveComments as Comment,
        ReadyForHuman as Ready,
    };
    type Row = (&'static str, fn(&mut GateInput), [bool; 4]);
    // Columns: comment, ready, approve, approve_and_merge.
    let rows: [Row; 17] = [
        ("green, clean", |_| {}, [true, true, true, true]),
        (
            "CI red",
            |i| i.facts.ci = Ci::Red,
            [true, true, false, false],
        ),
        (
            "merge conflicts",
            |i| i.facts.conflicts = true,
            [true, true, false, false],
        ),
        (
            "CI pending",
            |i| i.facts.ci = Ci::Pending,
            [true, true, true, false],
        ),
        (
            "CI unknown",
            |i| i.facts.ci = Ci::Unknown,
            [true, true, true, false],
        ),
        (
            "required reviews unmet",
            |i| i.facts.required_reviews_unmet = true,
            [true, true, true, false],
        ),
        (
            "changes requested by others",
            |i| i.facts.changes_requested = true,
            [true, true, true, false],
        ),
        (
            "others' unresolved threads",
            |i| i.facts.unresolved_threads = true,
            [true, true, true, false],
        ),
        (
            "draft, review_drafts off",
            |i| i.facts.draft = true,
            [false, true, false, false],
        ),
        (
            "draft, review_drafts on",
            |i| {
                i.facts.draft = true;
                i.review_drafts = true
            },
            [true, true, false, false],
        ),
        (
            "closed",
            |i| i.facts.open = false,
            [false, true, false, false],
        ),
        (
            "self-authored",
            |i| i.facts.author_is_acting = true,
            [true, true, false, false],
        ),
        (
            "self-authored, include_self",
            |i| {
                i.facts.author_is_acting = true;
                i.grants.include_self = true
            },
            [true, true, false, true],
        ),
        (
            "already approved",
            |i| i.facts.already_approved = true,
            [true, true, true, true],
        ),
        (
            "no comment grant",
            |i| i.grants.comment = false,
            [false, true, true, true],
        ),
        (
            "approve only grant",
            |i| i.grants.merge = false,
            [true, true, true, false],
        ),
        (
            "no approve grants",
            |i| {
                i.grants.approve = false;
                i.grants.merge = false
            },
            [true, true, false, false],
        ),
    ];
    for (name, change, expected) in rows {
        let mut input = base();
        change(&mut input);
        let got = [Comment, Ready, Approve, Merge].map(|e| is_offered(&input, e));
        assert_eq!(got, expected, "{name}: {:?}", offered(&input));
    }
}

#[test]
fn denials_carry_a_short_directive_reason() {
    let mut input = base();
    input.facts.ci = Ci::Red;
    match offer(&input, Exit::ApprovePullRequest).unwrap() {
        Offer::Denied(reason) => assert!(reason.contains("CI is red") && reason.len() < 100),
        Offer::Offered => panic!("offered"),
    }
    input.facts.ci = Ci::Pending;
    assert_eq!(
        offer(&input, Exit::ApproveAndMerge),
        Some(Offer::Denied("CI is pending. Cannot merge yet.".into()))
    );
    input.facts = Facts {
        author_is_acting: true,
        ..Facts::default()
    };
    let reason = match offer(&input, Exit::ApprovePullRequest).unwrap() {
        Offer::Denied(reason) => reason,
        Offer::Offered => panic!("offered"),
    };
    assert!(reason.contains("Include self is off"), "{reason}");
}

#[test]
fn own_github_pr_approve_denial_states_what_include_self_does() {
    let mut own = base();
    own.facts.author_is_acting = true;
    let reason = |input: &GateInput| match offer(input, Exit::ApprovePullRequest) {
        Some(Offer::Denied(reason)) => reason,
        other => panic!("{other:?}"),
    };
    let off = reason(&own);
    assert_eq!(
        off,
        "Own PR: GitHub takes no approval vote from the PR author. Include self is off; \
         turn it on to merge own PRs without a vote."
    );
    own.grants.include_self = true;
    let on = reason(&own);
    assert_eq!(
        on,
        "Own PR: GitHub takes no approval vote from the PR author. Include self is on: \
         use the merge exit, which merges without a vote."
    );
    assert!(is_offered(&own, Exit::ApproveAndMerge));
    own.grants.merge = false;
    let approve_only = reason(&own);
    assert!(approve_only.ends_with("Include self merges own PRs only with Approve & Merge."));
    // Never claims PR Sniper cannot act on its own PRs.
    for text in [off, on, approve_only, SELF_EXCLUDED.into()] {
        let lower = text.to_lowercase();
        assert!(
            !["can't", "cannot", "refuses", "self-approval"]
                .iter()
                .any(|w| lower.contains(w)),
            "{text}"
        );
    }
}

#[test]
fn self_authorship_never_masks_an_actionable_pr_state_reason() {
    // Live on the sandbox: a self-authored red PR showed only the self-approval reason,
    // so the agent never learned CI was red and handed off instead of commenting.
    for (fact, approve, merge) in [
        (
            (|f: &mut Facts| f.ci = Ci::Red) as fn(&mut Facts),
            "CI is red",
            "CI is red",
        ),
        (|f| f.conflicts = true, "Merge conflicts", "Merge conflicts"),
        (
            |_| {},
            "Own PR: GitHub takes no approval vote",
            "Include self is off",
        ),
    ] {
        let mut input = base();
        input.facts.author_is_acting = true;
        fact(&mut input.facts);
        for (exit, expected) in [
            (Exit::ApprovePullRequest, approve),
            (Exit::ApproveAndMerge, merge),
        ] {
            match offer(&input, exit).unwrap() {
                Offer::Denied(reason) => assert!(reason.contains(expected), "{reason}"),
                Offer::Offered => panic!("{exit:?} offered"),
            }
        }
    }
}

#[test]
fn provider_blockers_outside_the_table_still_deny() {
    let mut input = base();
    input.facts.merge_blocker = Some("Provider merge queue.".into());
    assert!(is_offered(&input, Exit::ApprovePullRequest));
    assert!(!is_offered(&input, Exit::ApproveAndMerge));
    input.facts.approve_blocker = Some("No write access.".into());
    assert!(!is_offered(&input, Exit::ApprovePullRequest));
}

#[test]
fn roles_and_assignment_tools_intersect_with_the_gates() {
    let mut teammate = base();
    teammate.primary = false;
    let ids: Vec<_> = offered(&teammate).iter().map(|(e, _)| e.id()).collect();
    assert_eq!(ids, ["panic_exit", "submit_report"]);
    let primary: Vec<_> = offered(&base()).iter().map(|(e, _)| e.id()).collect();
    assert_eq!(
        primary,
        [
            "leave_comments",
            "ready_for_human",
            "approve_pull_request",
            "approve_and_merge",
            "panic_exit",
            "lgtm"
        ]
    );
    let mut narrow = base();
    narrow.tools = vec!["ready_for_human".into(), "read_changes".into()];
    let ids: Vec<_> = offered(&narrow).iter().map(|(e, _)| e.id()).collect();
    assert_eq!(ids, ["ready_for_human", "lgtm"]);
}

#[test]
fn a_provider_without_approve_and_merge_denies_it_and_signs_off_by_approval() {
    let mut input = base();
    input.capabilities = ProviderCapabilities::of(&ProviderId::AzureDevops);
    input.capabilities.approve = crate::provider::Capability::Available;
    assert_eq!(
        offer(&input, Exit::ApproveAndMerge),
        Some(Offer::Denied(UNSUPPORTED.into()))
    );
    assert_eq!(
        offer(&input, Exit::ApprovePullRequest),
        Some(Offer::Offered)
    );
    assert_eq!(lgtm_action(&input), LgtmAction::Approve);
    input.capabilities.approve =
        crate::provider::Capability::Unavailable(crate::provider::Unavailable::NotImplemented);
    assert_eq!(
        offer(&input, Exit::ApprovePullRequest),
        Some(Offer::Denied(UNSUPPORTED.into()))
    );
    assert_eq!(lgtm_action(&input), LgtmAction::Ready);
}

#[test]
fn lgtm_acts_on_the_granted_authority_whatever_the_tool_list() {
    let narrow_tool_sets: [&[&str]; 4] = [
        &ALL_TOOLS,
        &["ready_for_human", "read_changes"],
        &["leave_comments", "approve_pull_request"],
        &["read_changes"],
    ];
    for tools in narrow_tool_sets {
        let with = |approve: bool, merge: bool| {
            let mut input = base();
            input.tools = tools.iter().map(|t| t.to_string()).collect();
            input.grants.approve = approve;
            input.grants.merge = merge;
            input
        };
        assert_eq!(
            lgtm_action(&with(true, true)),
            LgtmAction::Merge,
            "{tools:?}"
        );
        assert_eq!(
            lgtm_action(&with(false, true)),
            LgtmAction::Merge,
            "{tools:?}"
        );
        assert_eq!(
            lgtm_action(&with(true, false)),
            LgtmAction::Approve,
            "{tools:?}"
        );
        assert_eq!(
            lgtm_action(&with(false, false)),
            LgtmAction::Ready,
            "{tools:?}"
        );
        assert_eq!(lgtm_denial(&with(false, false)), None, "{tools:?}");
        assert!(is_offered(&with(true, true), Exit::Lgtm), "{tools:?}");
    }
}

#[test]
fn lgtm_needs_verified_green_ci_for_every_action() {
    let mut no_rollup = observation();
    no_rollup.checks = None;
    let mut empty_rollup = observation();
    empty_rollup.checks = Some(String::new());
    empty_rollup.check_contexts = vec![];
    for (name, ci) in [
        ("unknown", Ci::Unknown),
        ("absent rollup", Facts::from_observation(&no_rollup).ci),
        ("empty rollup", Facts::from_observation(&empty_rollup).ci),
    ] {
        assert_ne!(ci, Ci::Green, "{name}");
        for (approve, merge) in [(false, false), (true, false), (true, true)] {
            let mut input = base();
            input.grants.approve = approve;
            input.grants.merge = merge;
            input.facts.ci = ci;
            let reason = lgtm_denial(&input)
                .unwrap_or_else(|| panic!("{name}: {:?} signed off", lgtm_action(&input)));
            assert!(reason.contains("CI"), "{name}: {reason}");
            // Pending CI parks an approve or merge sign-off; it acts only once green.
            assert_eq!(
                is_offered(&input, Exit::Lgtm),
                ci == Ci::Pending && approve,
                "{name}"
            );
            // A repository with no CI never holds a wait; green CI wakes it later.
            if ci == Ci::Unknown {
                assert!(wait_reasons(&input).is_empty(), "{name}");
            }
        }
    }
}

#[test]
fn lgtm_is_primary_only_and_refused_on_every_hard_gate() {
    let mut teammate = base();
    teammate.primary = false;
    assert_eq!(offer(&teammate, Exit::Lgtm), None);
    assert!(lgtm_denial(&teammate).unwrap().contains("primary-only"));
    // Own open threads are the sign-off's to resolve: judged on the state after them.
    let mut own_open = base();
    own_open.facts.unresolved_threads = true;
    own_open.facts.merge_blocker = Some("Unresolved provider discussions remain.".into());
    assert!(lgtm_denial(&own_open)
        .unwrap()
        .contains("not rooted in your own findings"));
    assert!(
        !is_offered(&own_open, Exit::Lgtm),
        "unknown ownership: as is"
    );
    own_open.facts.sign_off = Some(Box::new(Facts::default()));
    assert!(is_offered(&own_open, Exit::Lgtm));
    type Edit = fn(&mut GateInput);
    let cases: [(Edit, &str); 8] = [
        (|i| i.facts.open = false, "closed"),
        (|i| i.facts.draft = true, "draft"),
        (|i| i.facts.ci = Ci::Red, "CI is red"),
        (
            |i| {
                i.facts.ci = Ci::Pending;
                i.facts.draft = true;
            },
            "draft",
        ),
        (|i| i.facts.changes_requested = true, "Changes requested"),
        (|i| i.facts.ci = Ci::Unknown, "CI not verified green"),
        (
            |i| i.facts.merge_blocker = Some("Branch is out of date.".into()),
            "out of date",
        ),
        (
            |i| i.facts.required_reviews_unmet = true,
            "Required reviews",
        ),
    ];
    for (edit, expected) in cases {
        let mut input = base();
        edit(&mut input);
        match offer(&input, Exit::Lgtm).unwrap() {
            Offer::Denied(reason) => assert!(reason.contains(expected), "{reason}"),
            Offer::Offered => panic!("lgtm offered: {expected}"),
        }
    }
}

#[test]
fn sign_off_facts_resolve_only_own_threads_and_their_provider_block() {
    let thread = |id: &str| HumanThread {
        id: id.into(),
        resolved: false,
        outdated: false,
        resolved_by: None,
        comments: vec![],
    };
    let mut o = observation();
    o.merge_state = "BLOCKED".into();
    o.threads = vec![thread("own"), thread("theirs")];
    let mixed = sign_off_facts(&o, &["own".into()]);
    assert!(
        mixed.unresolved_threads,
        "another reviewer's thread stays open"
    );
    assert!(mixed.merge_blocker.is_some());
    o.threads.pop();
    let after = sign_off_facts(&o, &["own".into()]);
    assert!(!after.unresolved_threads);
    assert_eq!(after.merge_blocker, None);
    // Behind or dirty is never read as clean.
    o.merge_state = "BEHIND".into();
    assert!(sign_off_facts(&o, &["own".into()])
        .merge_blocker
        .unwrap()
        .contains("behind base"));
    // Nothing of its own open: the provider block stands.
    o.merge_state = "BLOCKED".into();
    assert!(sign_off_facts(&o, &[]).merge_blocker.is_some());
}

#[test]
fn lgtm_approves_past_author_only_merge_blockers_and_its_merge_waits() {
    let mut behind = observation();
    behind.merge_state = "BEHIND".into();
    let mut input = base();
    input.facts = Facts::from_observation(&behind);
    assert_eq!(input.facts.merge_pending, Some(MergeBlock::BehindBase));
    assert_eq!(
        input.facts.merge_blocker.as_deref(),
        Some(crate::github::actions::BEHIND_BASE)
    );
    // Approve + merge authority: signs off; only the merge is refused.
    assert_eq!(lgtm_action(&input), LgtmAction::Merge);
    assert_eq!(lgtm_denial(&input), None);
    assert!(merge_denial(&input).unwrap().contains("behind base"));
    input.grants.merge = false;
    assert_eq!(lgtm_denial(&input), None);
    // Self-authored: no approval to give, so the merge is the whole action.
    let mut own = base();
    own.facts = Facts::from_observation(&behind);
    own.facts.author_is_acting = true;
    own.grants.include_self = true;
    assert!(lgtm_denial(&own).unwrap().contains("behind base"));

    // Conflicts and GitHub ran no checks at all for the head: approval proceeds.
    let mut conflicted = observation();
    conflicted.mergeable = "CONFLICTING".into();
    conflicted.merge_state = "DIRTY".into();
    conflicted.checks = None;
    conflicted.check_contexts = vec![];
    assert!(ci_not_run(&conflicted));
    let mut input = base();
    input.facts = Facts::from_observation(&conflicted);
    assert_eq!(input.facts.merge_pending, Some(MergeBlock::Conflicts));
    assert_eq!(input.facts.ci, Ci::Unknown);
    assert_eq!(lgtm_denial(&input), None);
    assert!(merge_denial(&input).unwrap().contains("Merge conflicts"));
    assert_eq!(approve_denial(&sign_off_approval(&input)), None);
    // Any red or pending check still refuses it.
    for (checks, reason) in [("FAILURE", "CI is red"), ("PENDING", "CI is pending")] {
        conflicted.checks = Some(checks.into());
        input.facts = Facts::from_observation(&conflicted);
        assert!(lgtm_denial(&input).unwrap().contains(reason), "{checks}");
    }
}

#[test]
fn an_open_pr_below_in_its_stack_holds_only_the_merge_also_of_an_own_pr() {
    let mut upper = observation();
    upper.stack = crate::provider::Stack::Member {
        position: 2,
        downstack: vec![7],
    };
    for own in [false, true] {
        let mut input = base();
        input.facts = Facts::from_observation(&upper);
        input.facts.author_is_acting = own;
        input.grants.include_self = true;
        assert_eq!(input.facts.merge_pending, Some(MergeBlock::Stack));
        assert_eq!(input.facts.merge_blocker_if_mergeable, None);
        // The stack merges bottom-up by itself: the sign-off stands, the merge waits.
        assert_eq!(lgtm_denial(&input), None, "own {own}");
        assert!(merge_denial(&input)
            .unwrap()
            .starts_with("Waiting for stack \u{b7} #7"));
    }
}

#[test]
fn merge_primary_behind_base_or_conflicting_waits_for_ci_alone_blocking_its_sign_off() {
    let wait = ExitCall::Wait {
        reason: WaitReason::Ci,
    };
    for (mergeable, merge_state) in [("MERGEABLE", "BEHIND"), ("CONFLICTING", "DIRTY")] {
        let mut o = observation();
        o.mergeable = mergeable.into();
        o.merge_state = merge_state.into();
        o.checks = Some("PENDING".into());
        let mut input = base();
        input.tools = vec!["ready_for_human".into(), "panic_exit".into()];
        input.facts = Facts::from_observation(&o);
        input.facts.sign_off = Some(Box::new(sign_off_facts(&o, &[])));
        assert_eq!(lgtm_action(&input), LgtmAction::Merge);
        assert!(ci_blocks_only_sign_off(&input), "{merge_state}");
        assert_eq!(wait_reasons(&input), [WaitReason::Ci], "{merge_state}");
        assert!(is_offered(&input, Exit::Wait), "{merge_state}");
        assert_eq!(check_call(&input, &wait), Ok(()), "{merge_state}");
    }
}

#[test]
fn lgtm_stays_callable_while_pending_ci_alone_blocks_it() {
    let mut pending = base();
    pending.tools = vec!["ready_for_human".into(), "panic_exit".into()];
    pending.grants.approve = false;
    pending.grants.merge = false;
    pending.facts.ci = Ci::Pending;
    assert_eq!(lgtm_action(&pending), LgtmAction::Ready);
    assert_eq!(
        offer(&pending, Exit::Lgtm),
        Some(Offer::Denied(CI_PENDING_SIGN_OFF.into()))
    );
    let exits = offered(&pending);
    assert!(callable(&pending, &exits).contains(&Exit::Lgtm));
    // CI turns green before the exit: the fresh gate offers the sign-off.
    let mut green = pending.clone();
    green.facts.ci = Ci::Green;
    let lgtm = ExitCall::parse("lgtm", &json!({"comment":"ok"})).unwrap();
    assert_eq!(check_call(&green, &lgtm), Ok(()));
    assert!(check_call(&pending, &lgtm).is_err());
    // Any other denial keeps it out of the run.
    let mut red = pending.clone();
    red.facts.changes_requested = true;
    assert!(!callable(&red, &offered(&red)).contains(&Exit::Lgtm));
}

#[test]
fn pending_ci_alone_parks_an_own_pr_merge_sign_off_with_include_self() {
    let lgtm = ExitCall::parse("lgtm", &json!({"comment":"ok"})).unwrap();
    let mut own = base();
    own.tools = vec!["ready_for_human".into(), "panic_exit".into()];
    own.facts.author_is_acting = true;
    own.facts.ci = Ci::Pending;
    own.grants.include_self = true;
    assert_eq!(lgtm_action(&own), LgtmAction::Merge);
    assert!(lgtm_parks(&own));
    assert_eq!(offer(&own, Exit::Lgtm), Some(Offer::Offered));
    assert_eq!(check_call(&own, &lgtm), Ok(()));
    // GitHub takes no author vote; the denial points at the merge exit it leaves open.
    let mut with_approve = own.clone();
    with_approve.tools.push("approve_pull_request".into());
    assert!(matches!(
        offer(&with_approve, Exit::ApprovePullRequest),
        Some(Offer::Denied(reason)) if reason.contains("use the merge exit")
    ));
    assert!(lgtm_parks(&with_approve));
    // Anything beyond pending CI still refuses it.
    type Edit = fn(&mut GateInput);
    let refused: [Edit; 4] = [
        |i| i.grants.include_self = false,
        |i| i.facts.ci = Ci::Red,
        |i| i.facts.required_reviews_unmet = true,
        |i| i.facts.changes_requested = true,
    ];
    for edit in refused {
        let mut input = own.clone();
        edit(&mut input);
        assert!(!lgtm_parks(&input), "{input:?}");
        assert!(check_call(&input, &lgtm).is_err(), "{input:?}");
    }
}

#[test]
fn lgtm_on_an_own_pr_follows_include_self() {
    let mut own = base();
    own.facts.author_is_acting = true;
    // No approval is possible and merge needs Include self: a local Ready sign-off,
    // so a clean re-review settles instead of waiting on the author.
    assert_eq!(lgtm_action(&own), LgtmAction::Ready);
    assert_eq!(lgtm_denial(&own), None);
    assert_eq!(offer(&own, Exit::Lgtm), Some(Offer::Offered));
    own.grants.include_self = true;
    assert_eq!(lgtm_action(&own), LgtmAction::Merge);
    assert_eq!(lgtm_denial(&own), None);
    let mut approve_only = own.clone();
    approve_only.grants.merge = false;
    assert_eq!(lgtm_action(&approve_only), LgtmAction::Ready);
    assert_eq!(lgtm_denial(&approve_only), None);
    // Azure DevOps never completes; it self-approves only under Include self.
    let mut azure = own.clone();
    azure.capabilities = ProviderCapabilities::of(&ProviderId::AzureDevops);
    assert_eq!(lgtm_action(&azure), LgtmAction::Approve);
    azure.grants.include_self = false;
    assert_eq!(lgtm_action(&azure), LgtmAction::Ready);
    assert_eq!(offer(&azure, Exit::Lgtm), Some(Offer::Offered));
    // Hard gates still refuse it.
    azure.facts.ci = Ci::Red;
    assert!(lgtm_denial(&azure).unwrap().contains("CI is red"));
}

#[test]
fn exit_time_check_rechecks_gates_and_payload_grants() {
    let comments = ExitCall::LeaveComments {
        new_comments: vec![],
        reply_comments: vec![ReplyComment {
            thread_id: "T".into(),
            body: "b".into(),
        }],
        resolve_own_threads: vec![],
    };
    assert!(check_call(&base(), &comments).is_ok());
    let mut no_reply = base();
    no_reply.grants.reply = false;
    assert!(check_call(&no_reply, &comments).is_err());
    let mut red = base();
    red.facts.ci = Ci::Red;
    let approve = ExitCall::ApprovePullRequest {
        comment: "ok".into(),
    };
    assert!(check_call(&red, &approve)
        .unwrap_err()
        .contains("CI is red"));
    let mut none = base();
    none.tools = vec!["panic_exit".into()];
    assert_eq!(
        check_call(&none, &approve).unwrap_err(),
        "Exit not available. Pick another."
    );
}

#[test]
fn idempotent_approve_is_a_fact_of_the_gate_input() {
    let mut input = base();
    assert!(!approve_is_idempotent(&input));
    input.facts.already_approved = true;
    assert!(approve_is_idempotent(&input));
    assert!(is_offered(&input, Exit::ApprovePullRequest));
}

fn observation() -> Observation {
    serde_json::from_value(json!({
        "write_capability": true, "node_id": "n", "repository_id": "1", "pull_request_id": "2",
        "account_id": "7", "author_id": "8", "head_repository_id": "1",
        "head": "a".repeat(40), "base": "b".repeat(40), "base_name": "main",
        "merge_rules": [], "merge_rules_error": null, "state": "OPEN", "draft": false,
        "permission": "WRITE", "mergeable": "MERGEABLE", "merge_state": "CLEAN",
        "review_decision": "APPROVED", "checks": "SUCCESS", "check_contexts": [],
        "in_merge_queue": false, "method": "SQUASH",
        "protection": {"requiresApprovingReviews": false},
        "threads": [], "reviews": [], "comments": [],
        "merged_by": null, "merged_at": null, "merge_commit": null
    }))
    .unwrap()
}

#[test]
fn provider_observations_normalize_into_facts() {
    let green = Facts::from_observation(&observation());
    assert_eq!(green.ci, Ci::Green);
    assert!(green.open && !green.draft && !green.conflicts);
    assert!(green.approve_blocker.is_none() && green.merge_blocker.is_none());

    let mut o = observation();
    o.checks = Some("PENDING".into());
    assert_eq!(Facts::from_observation(&o).ci, Ci::Pending);
    o.checks = Some("NONPASSING".into());
    o.check_contexts = vec![
        json!({"__typename":"CheckRun","name":"t","status":"COMPLETED","conclusion":"FAILURE"}),
    ];
    assert_eq!(Facts::from_observation(&o).ci, Ci::Red);
    o.check_contexts =
        vec![json!({"__typename":"CheckRun","name":"t","status":"IN_PROGRESS","conclusion":null})];
    assert_eq!(Facts::from_observation(&o).ci, Ci::Pending);
    o.checks = None;
    assert_eq!(Facts::from_observation(&o).ci, Ci::Unknown);

    let mut o = observation();
    o.mergeable = "CONFLICTING".into();
    o.merge_state = "DIRTY".into();
    assert!(Facts::from_observation(&o).conflicts);

    // Others' unresolved threads and changes requested: approve stays open, merge closes.
    let mut o = observation();
    o.threads = vec![HumanThread {
        id: "T".into(),
        resolved: false,
        outdated: false,
        resolved_by: None,
        comments: vec![],
    }];
    o.reviews = vec![ProviderReview {
        id: "r".into(),
        actor_id: "99".into(),
        head: o.head.clone(),
        state: "CHANGES_REQUESTED".into(),
        body: String::new(),
        submitted_at: None,
    }];
    o.review_decision = Some("CHANGES_REQUESTED".into());
    let facts = Facts::from_observation(&o);
    assert!(facts.unresolved_threads && facts.changes_requested);
    assert!(facts.approve_blocker.is_none());
    assert!(facts.merge_blocker.is_some());

    let mut o = observation();
    o.review_decision = Some("REVIEW_REQUIRED".into());
    assert!(Facts::from_observation(&o).required_reviews_unmet);

    let mut o = observation();
    o.author_id = o.account_id.clone();
    assert!(Facts::from_observation(&o).author_is_acting);

    let mut o = observation();
    o.reviews = vec![ProviderReview {
        id: "r".into(),
        actor_id: o.account_id.clone(),
        head: o.head.clone(),
        state: "APPROVED".into(),
        body: String::new(),
        submitted_at: None,
    }];
    assert!(Facts::from_observation(&o).already_approved);
    o.reviews[0].head = "c".repeat(40);
    assert!(!Facts::from_observation(&o).already_approved);
}

#[test]
fn a_lone_cancelled_required_check_holds_sign_off_as_pending_never_red() {
    let run = |name: &str, conclusion: &str| json!({"__typename":"CheckRun","name":name,"status":"COMPLETED","conclusion":conclusion});
    let mut o = observation();
    o.checks = Some("NONPASSING".into());
    o.protection = json!({"requiresApprovingReviews": false, "requiresStatusChecks": true,
        "requiredStatusCheckContexts": ["build", "verify"]});
    o.check_contexts = vec![run("build", "SUCCESS"), run("verify", "CANCELLED")];
    let mut input = base();
    input.facts = Facts::from_observation(&o);
    assert_eq!(input.facts.ci, Ci::Pending);
    assert_eq!(pending_checks(&o), ["verify: cancelled, needs a rerun"]);
    let denials = [lgtm_denial(&input).unwrap(), merge_denial(&input).unwrap()];
    assert!(
        denials
            .iter()
            .all(|d| d.contains("pending") && !d.contains("red")),
        "{denials:?}"
    );

    // Not required: still a rerun, as the poll snapshot judges it (no ruleset data there).
    o.check_contexts = vec![run("build", "SUCCESS"), run("lint", "CANCELLED")];
    assert_eq!(Facts::from_observation(&o).ci, Ci::Pending);
    assert_eq!(pending_checks(&o), ["lint: cancelled, needs a rerun"]);

    // A real failure stays red.
    o.checks = Some("NONPASSING".into());
    o.check_contexts = vec![run("build", "SUCCESS"), run("verify", "FAILURE")];
    input.facts = Facts::from_observation(&o);
    assert_eq!(input.facts.ci, Ci::Red);
    assert!(lgtm_denial(&input).unwrap().contains("CI is red"));
}

#[test]
fn approve_ignores_discussion_that_only_blocks_merge() {
    let mut o = observation();
    o.threads = vec![HumanThread {
        id: "T".into(),
        resolved: false,
        outdated: true,
        resolved_by: None,
        comments: vec![],
    }];
    assert!(o.blocker(Action::Approve).is_none());
    assert!(o.blocker(Action::Merge).unwrap().contains("discussions"));
    assert!(o.discussion_blocker().is_some());
    o.reviews = vec![ProviderReview {
        id: "p".into(),
        actor_id: "7".into(),
        head: o.head.clone(),
        state: "PENDING".into(),
        body: String::new(),
        submitted_at: None,
    }];
    assert!(o.blocker(Action::Approve).unwrap().contains("pending"));
}

#[test]
fn no_code_path_updates_a_pull_request_branch() {
    // Split so this file does not match itself.
    let forbidden = [
        concat!("update", "PullRequestBranch"),
        concat!("update", "-branch"),
        concat!("update", "_branch"),
    ];
    let mut dirs = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
    let mut scanned = 0;
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).unwrap().to_lowercase();
                scanned += 1;
                for word in forbidden {
                    assert!(
                        !text.contains(&word.to_lowercase()),
                        "{} calls {word}",
                        path.display()
                    );
                }
            }
        }
    }
    assert!(scanned > 50);
}

#[test]
fn azure_devops_approves_an_own_pr_only_with_include_self_and_github_never_does() {
    for (provider, include_self, approves) in [
        (ProviderId::AzureDevops, false, false),
        (ProviderId::AzureDevops, true, true),
        (ProviderId::Github, false, false),
        (ProviderId::Github, true, false),
    ] {
        let mut input = base();
        input.capabilities = ProviderCapabilities::of(&provider);
        input.grants.merge = false;
        input.grants.include_self = include_self;
        input.facts.author_is_acting = true;
        let case = format!("{provider:?}, include_self {include_self}");
        assert_eq!(
            is_offered(&input, Exit::ApprovePullRequest),
            approves,
            "{case}"
        );
        // A vote it may not cast: the sign-off is a local Ready, never refused for it.
        let action = if approves {
            LgtmAction::Approve
        } else {
            LgtmAction::Ready
        };
        assert_eq!(lgtm_action(&input), action, "{case}");
        assert_eq!(lgtm_denial(&input), None, "{case}");
        let reason = match offer(&input, Exit::ApprovePullRequest) {
            Some(Offer::Denied(reason)) => reason,
            _ => String::new(),
        };
        match (&provider, include_self) {
            (ProviderId::AzureDevops, false) => assert_eq!(reason, SELF_EXCLUDED),
            (ProviderId::Github, _) => {
                assert!(
                    reason.starts_with("Own PR: GitHub takes no approval vote"),
                    "{reason}"
                )
            }
            _ => {}
        }
        // Pending CI alone: an own vote this assignment may cast parks; else no wait.
        input.facts.ci = Ci::Pending;
        assert_eq!(lgtm_parks(&input), approves, "{case}");
    }
    // Never a merge on Azure DevOps, own PR or not.
    let mut input = base();
    input.capabilities = ProviderCapabilities::of(&ProviderId::AzureDevops);
    input.grants.include_self = true;
    input.facts.author_is_acting = true;
    assert_eq!(lgtm_action(&input), LgtmAction::Approve);
    assert_eq!(
        offer(&input, Exit::ApproveAndMerge),
        Some(Offer::Denied(UNSUPPORTED.into()))
    );
}

#[test]
fn include_self_approves_by_provider_and_grants_not_by_the_offered_exit() {
    let mut input = base();
    input.capabilities = ProviderCapabilities::of(&ProviderId::AzureDevops);
    input.grants.include_self = true;
    input.facts.author_is_acting = true;
    // Neither a missing approve_pull_request tool nor conflicts change it.
    input.tools.retain(|t| t != "approve_pull_request");
    input.facts.conflicts = true;
    assert!(self_approves(&input));
    input.grants.include_self = false;
    assert!(!self_approves(&input));
    input.grants.include_self = true;
    input.grants.approve = false;
    input.grants.merge = false;
    assert!(!self_approves(&input), "no approve grant: Ready");
    let mut github = base();
    github.grants.include_self = true;
    github.grants.merge = false;
    assert!(!self_approves(&github));
}
