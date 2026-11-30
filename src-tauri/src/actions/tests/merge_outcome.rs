use super::*;
use crate::provider::{OAuthScope, ProviderRefusal};

const STATUS_CHECKS: &str = "2 of 2 required status checks are expected.";

/// Approve an approve-and-merge final and prepare its first merge.
fn approved<'a>(store: &'a Store, item: &str) -> (Env<'a>, Effect) {
    approve_exits::exit_run(store, approve_exits::approve_exit(true), false);
    approve_exits::adopted(store, item, observed());
    let mut env = env(store);
    let approve = host::prepare_next_effect(store, item, NOW + 20)
        .unwrap()
        .unwrap();
    host::execute_action(&mut env, &approve).unwrap();
    sync(store, item, &env, NOW + 22);
    let merge = host::prepare_next_effect(store, item, NOW + 23)
        .unwrap()
        .unwrap();
    assert_eq!(merge.action, Action::Merge);
    env.now = NOW + 23;
    (env, merge)
}

fn sync(store: &Store, item: &str, env: &Env<'_>, now: i64) {
    let current = env.wire.0.lock().unwrap().observation.clone();
    synchronize(store, item, Ok(current), now).unwrap();
}

fn merges(store: &Store) -> Vec<Effect> {
    store
        .load_actions()
        .unwrap()
        .effects
        .into_iter()
        .filter(|e| e.action == Action::Merge)
        .collect()
}

fn merge_writes(env: &Env<'_>) -> usize {
    env.wire
        .0
        .lock()
        .unwrap()
        .writes
        .iter()
        .filter(|(path, _)| path == "/graphql")
        .count()
}

#[test]
fn a_typed_graphql_merge_refusal_is_certain_and_retried_through_the_gates() {
    let (_root, store, item) = fixture(1, true, true);
    let (mut env, merge) = approved(&store, &item);
    env.wire.0.lock().unwrap().refuse_merge = Some("UNPROCESSABLE");
    host::execute_action(&mut env, &merge).unwrap();
    let refused = merges(&store).remove(0);
    assert_eq!(refused.state, EffectState::Rejected);
    assert_eq!(
        refused.not_merged,
        Some(NotMerged::Refused {
            refusal: ProviderRefusal::Unprocessable
        })
    );
    assert_eq!(refused.refusal_message.as_deref(), Some(STATUS_CHECKS));
    assert!(!refused.needs_reconciliation());
    // Not a lost response: the PR is never parked on reconciliation.
    let item_state = &queue::snapshot(&store, vec![]).unwrap().items[0];
    assert_ne!(item_state.remedy, Some(queue::Remedy::Reconcile));
    // The provider accepts the next request, sent through the same gates.
    env.wire.0.lock().unwrap().refuse_merge = None;
    sync(&store, &item, &env, NOW + 90);
    let retry = host::prepare_next_effect(&store, &item, NOW + 91)
        .unwrap()
        .unwrap();
    assert_eq!(retry.action, Action::Merge);
    env.now = NOW + 91;
    host::execute_action(&mut env, &retry).unwrap();
    assert_eq!(merges(&store)[1].state, EffectState::Confirmed);
    assert_eq!(merge_writes(&env), 2);
}

#[test]
fn an_untyped_graphql_merge_error_stays_uncertain() {
    let (_root, store, item) = fixture(1, true, true);
    let (mut env, merge) = approved(&store, &item);
    env.wire.0.lock().unwrap().refuse_merge = Some("INTERNAL");
    host::execute_action(&mut env, &merge).unwrap();
    assert_eq!(merges(&store)[0].state, EffectState::Uncertain);
}

#[test]
fn a_provider_that_keeps_refusing_parks_after_the_attempt_bound() {
    let (_root, store, item) = fixture(1, true, true);
    let (mut env, mut merge) = approved(&store, &item);
    env.wire.0.lock().unwrap().refuse_merge = Some("UNPROCESSABLE");
    let mut now = NOW + 23;
    for attempt in 1..=MAX_MERGE_ATTEMPTS {
        env.now = now;
        host::execute_action(&mut env, &merge).unwrap();
        now += 70;
        sync(&store, &item, &env, now);
        match host::prepare_next_effect(&store, &item, now).unwrap() {
            Some(next) => {
                assert!(attempt < MAX_MERGE_ATTEMPTS);
                merge = next;
            }
            None => assert_eq!(attempt, MAX_MERGE_ATTEMPTS),
        }
    }
    assert_eq!(merge_writes(&env), MAX_MERGE_ATTEMPTS);
    assert!(merge_attempts_exhausted(
        &store.load_actions().unwrap().effects,
        &item
    ));
    let current = env.wire.0.lock().unwrap().observation.clone();
    packet::settle(&store, &item, &current, now + 2).unwrap();
    let parked = &queue::snapshot(&store, vec![]).unwrap().items[0];
    assert_eq!(parked.state, State::Failed);
    assert_eq!(
        parked.failed_operation,
        Some(queue::FailedOperation::ProviderAction)
    );
    let refusal = parked.refusal.as_ref().unwrap();
    assert_eq!(refusal.refusal, Some(ProviderRefusal::Unprocessable));
    assert_eq!(refusal.message, STATUS_CHECKS);
}

#[test]
fn a_lost_merge_read_back_unmerged_at_the_pinned_head_is_retried_once() {
    let (_root, store, item) = fixture(1, true, true);
    let (mut env, merge) = approved(&store, &item);
    env.wire.0.lock().unwrap().lose_merge = true;
    host::execute_action(&mut env, &merge).unwrap();
    assert_eq!(merges(&store)[0].state, EffectState::Uncertain);
    // The read-back shows the PR open and unmerged at the pinned head.
    host::record_observation(
        &store,
        &item,
        Ok(env.wire.0.lock().unwrap().observation.clone()),
        NOW + 30,
    )
    .unwrap();
    let settled = merges(&store).remove(0);
    assert_eq!(settled.state, EffectState::Rejected);
    assert_eq!(settled.not_merged, Some(NotMerged::Reconciled));
    let retry = host::prepare_next_effect(&store, &item, NOW + 31)
        .unwrap()
        .unwrap();
    env.now = NOW + 31;
    host::execute_action(&mut env, &retry).unwrap();
    assert_eq!(merges(&store)[1].state, EffectState::Confirmed);
    assert_eq!(merge_writes(&env), 2);
    assert!(host::prepare_next_effect(&store, &item, NOW + 40)
        .unwrap()
        .is_none());
}

#[test]
fn a_lost_merge_read_back_merged_is_settled_and_never_resent() {
    let (_root, store, item) = fixture(1, true, true);
    let (mut env, merge) = approved(&store, &item);
    // GitHub applies the merge; only the response is lost.
    env.wire.0.lock().unwrap().lost = true;
    host::execute_action(&mut env, &merge).unwrap();
    sync(&store, &item, &env, NOW + 30);
    assert_eq!(merges(&store)[0].state, EffectState::ExternalMerge);
    assert!(host::prepare_next_effect(&store, &item, NOW + 31)
        .unwrap()
        .is_none());
    assert_eq!(merge_writes(&env), 1);
}

#[test]
fn reconciliation_reads_are_bounded_and_stop_counting() {
    let (_root, store, item) = fixture(1, true, true);
    let run = completed_final(&store, &item);
    let mut env = env(&store);
    let effect = prepare_effect(&store, &run.id, Action::Approve, &observed(), NOW + 20).unwrap();
    // A lost vote GitHub never recorded: the read-back cannot prove it either way.
    env.wire.0.lock().unwrap().reject = false;
    env.wire.0.lock().unwrap().lost = true;
    host::execute_action(&mut env, &effect).unwrap();
    let mut current = env.wire.0.lock().unwrap().observation.clone();
    current.reviews.clear();
    for read in 0..20 {
        host::record_observation(&store, &item, Ok(current.clone()), NOW + 30 + read * 60).unwrap();
    }
    let saved = store.load_actions().unwrap().effects.remove(0);
    assert_eq!(saved.state, EffectState::Uncertain);
    assert_eq!(saved.reconcile_attempts, RECONCILE_READS);
    // Past its budget the effect is not re-read every tick.
    assert!(host::next_target(&store, NOW + 30 + 19 * 60 + 1)
        .unwrap()
        .is_none());
}

#[test]
fn an_upgrade_recovers_a_merge_left_unresolved_and_merges_it_through_the_gates() {
    let (_root, store, item) = fixture(1, true, true);
    let (mut env, merge) = approved(&store, &item);
    env.wire.0.lock().unwrap().lose_merge = true;
    host::execute_action(&mut env, &merge).unwrap();
    // What older builds left behind: unresolved for good, reads spent.
    let mut ledger = store.load_actions().unwrap();
    let stuck = ledger
        .effects
        .iter_mut()
        .find(|e| e.action == Action::Merge)
        .unwrap();
    stuck.reconcile_attempts = u8::MAX;
    stuck.error =
        Some("Merge outcome remains unresolved; no replacement request will be submitted.".into());
    store.save_actions(&ledger).unwrap();
    let later = NOW + 24 * 3600;
    assert!(!merges(&store)[0].automatic(later));
    restore(&store).unwrap();
    assert!(merges(&store)[0].reconcile_requested);
    host::record_observation(
        &store,
        &item,
        Ok(env.wire.0.lock().unwrap().observation.clone()),
        later,
    )
    .unwrap();
    assert_eq!(merges(&store)[0].not_merged, Some(NotMerged::Reconciled));
    let retry = host::prepare_next_effect(&store, &item, later + 1)
        .unwrap()
        .unwrap();
    assert_eq!(retry.action, Action::Merge);
    env.now = later + 1;
    // The retry is a fresh intent with its own deadline; the gates still apply.
    host::execute_action(&mut env, &retry).unwrap();
    assert_eq!(merges(&store)[1].state, EffectState::Confirmed);
}

#[test]
fn an_upgraded_unresolved_merge_waits_on_a_draft_before_any_retry() {
    let (_root, store, item) = fixture(1, true, true);
    let (mut env, merge) = approved(&store, &item);
    env.wire.0.lock().unwrap().lose_merge = true;
    host::execute_action(&mut env, &merge).unwrap();
    env.wire.0.lock().unwrap().observation.draft = true;
    restore(&store).unwrap();
    host::record_observation(
        &store,
        &item,
        Ok(env.wire.0.lock().unwrap().observation.clone()),
        NOW + 30,
    )
    .unwrap();
    assert_eq!(merges(&store)[0].not_merged, Some(NotMerged::Reconciled));
    assert!(host::prepare_next_effect(&store, &item, NOW + 31)
        .unwrap()
        .is_none());
    assert_eq!(merge_writes(&env), 1);
}

#[test]
fn an_earlier_iterations_lost_merge_settles_on_a_read_of_the_same_pr() {
    let (_root, store, item) = fixture(1, true, true);
    let (mut env, merge) = approved(&store, &item);
    env.wire.0.lock().unwrap().lose_merge = true;
    host::execute_action(&mut env, &merge).unwrap();
    let mut ledger = store.load_actions().unwrap();
    for effect in &mut ledger.effects {
        effect.item_id = "iteration-earlier".into();
    }
    store.save_actions(&ledger).unwrap();
    restore(&store).unwrap();
    // The earlier iteration is no longer listed; its PR is still read.
    assert!(host::next_target(&store, NOW + 30).unwrap().is_some());
    host::record_observation(
        &store,
        &item,
        Ok(env.wire.0.lock().unwrap().observation.clone()),
        NOW + 30,
    )
    .unwrap();
    assert_eq!(merges(&store)[0].not_merged, Some(NotMerged::Reconciled));
    assert!(crate::exits::consume::writing(&store).unwrap().is_empty());
}

#[test]
fn no_merge_is_re_sent_once_the_pr_state_moved_after_a_refusal() {
    let (_root, store, item) = fixture(1, true, true);
    let (mut env, merge) = approved(&store, &item);
    env.wire.0.lock().unwrap().refuse_merge = Some("UNPROCESSABLE");
    host::execute_action(&mut env, &merge).unwrap();
    env.wire.0.lock().unwrap().refuse_merge = None;
    // A human comments on the same head and base: the reviewed state moved.
    let binding = crate::retention::Binding::job(&store.load_queue().unwrap()[0]);
    let mut states = store.load_pr_states().unwrap();
    let seq = states.state_seq(&binding);
    states.revoke(&binding, seq, NOW + 80);
    store.save_pr_states(&states).unwrap();
    sync(&store, &item, &env, NOW + 90);
    assert!(host::prepare_next_effect(&store, &item, NOW + 91)
        .unwrap()
        .is_none());
    assert_eq!(merge_writes(&env), 1);
}

#[test]
fn dequeues_and_refusals_share_the_bound_and_then_park_as_refused() {
    let (_root, store, item) = fixture(1, true, true);
    let (env, merge) = approved(&store, &item);
    let mut ledger = store.load_actions().unwrap();
    let mut dequeued = merge.clone();
    dequeued.state = EffectState::Dequeued;
    dequeued.dequeue = Some(Dequeue {
        cause: DequeueCause::Removed,
        at: NOW + 30,
        reconciled: true,
    });
    ledger.effects.retain(|e| e.action != Action::Merge);
    ledger.effects.push(dequeued);
    for n in 0..2 {
        let mut refused = merge.clone();
        refused.id = format!("refused-{n}");
        refused.state = EffectState::Rejected;
        refused.not_merged = Some(NotMerged::Refused {
            refusal: ProviderRefusal::Unprocessable,
        });
        refused.refusal_message = Some(STATUS_CHECKS.into());
        ledger.effects.push(refused);
    }
    store.save_actions(&ledger).unwrap();
    assert!(action_taken(&ledger.effects, &item, Action::Merge));
    assert!(merge_attempts_exhausted(&ledger.effects, &item));
    sync(&store, &item, &env, NOW + 40);
    assert!(host::prepare_next_effect(&store, &item, NOW + 41)
        .unwrap()
        .is_none());
    let current = env.wire.0.lock().unwrap().observation.clone();
    packet::settle(&store, &item, &current, NOW + 42).unwrap();
    let final_review = store.load_actions().unwrap().finals.remove(0);
    let approval = final_review.packet.unwrap();
    assert!(approval.settled);
    assert_eq!(approval.settlement, Some(packet::Settlement::Refused));
}

#[test]
fn a_workflow_scope_refusal_spends_no_attempt_and_waits_for_a_reconnect() {
    let (_root, store, item) = fixture(1, true, true);
    let (mut env, merge) = approved(&store, &item);
    {
        let mut server = env.wire.0.lock().unwrap();
        server.refuse_merge = Some("FORBIDDEN");
        server.merge_scopes = Some("repo");
        server.files = vec!["src/lib.rs", ".github/workflows/ci.yml"];
    }
    host::execute_action(&mut env, &merge).unwrap();
    let refused = merges(&store).remove(0);
    assert_eq!(
        refused.not_merged,
        Some(NotMerged::MissingScope {
            scope: OAuthScope::Workflow,
            reconnected: false
        })
    );
    assert_eq!(refused.refusal_message.as_deref(), Some(STATUS_CHECKS));
    // Parked, not retried, not exhausted, not re-reviewed: no attempt is spent.
    for tick in 0..5 {
        let now = NOW + 90 + tick * 60;
        sync(&store, &item, &env, now);
        assert!(host::prepare_next_effect(&store, &item, now)
            .unwrap()
            .is_none());
        let current = env.wire.0.lock().unwrap().observation.clone();
        packet::settle(&store, &item, &current, now).unwrap();
    }
    assert_eq!(merge_writes(&env), 1);
    let ledger = store.load_actions().unwrap();
    assert!(!merge_attempts_exhausted(&ledger.effects, &item));
    assert!(!ledger.finals[0].packet.as_ref().unwrap().settled);
    let parked = &queue::snapshot(&store, vec![]).unwrap().items[0];
    assert_eq!(parked.state, State::Failed);
    assert_eq!(
        parked.failure_class,
        Some(monitoring::FailureClass::Credentials)
    );
    assert_eq!(parked.failure_cause, Some(queue::CAUSE_MISSING_SCOPE));
    assert_eq!(parked.remedy, Some(queue::Remedy::SignIn));
    assert_eq!(
        parked.refusal.as_ref().unwrap().scope,
        Some(OAuthScope::Workflow)
    );
    let account = refused.observation.account_id.clone();
    assert!(accounts_awaiting_scope(&store).unwrap().contains(&account));
    // Another account's reconnect re-arms nothing.
    assert!(!rearm_after_reconnect(&store, "someone-else").unwrap());
    // The reconnect requested `workflow`: the merge goes out again through the gates.
    assert!(rearm_after_reconnect(&store, &account).unwrap());
    assert!(accounts_awaiting_scope(&store).unwrap().is_empty());
    env.wire.0.lock().unwrap().refuse_merge = None;
    let now = NOW + 500;
    sync(&store, &item, &env, now);
    let retry = host::prepare_next_effect(&store, &item, now)
        .unwrap()
        .unwrap();
    assert_eq!(retry.action, Action::Merge);
    env.now = now;
    host::execute_action(&mut env, &retry).unwrap();
    assert_eq!(merges(&store)[1].state, EffectState::Confirmed);
    assert_eq!(merge_writes(&env), 2);
}

#[test]
fn a_forbidden_merge_without_workflow_evidence_is_a_counted_permission_refusal() {
    // The token has `workflow`; or it lacks it but the PR touches no workflow file.
    for (scopes, files) in [
        ("repo, workflow", vec![".github/workflows/ci.yml"]),
        ("repo", vec!["src/lib.rs", ".github/dependabot.yml"]),
    ] {
        let (_root, store, item) = fixture(1, true, true);
        let (mut env, merge) = approved(&store, &item);
        {
            let mut server = env.wire.0.lock().unwrap();
            server.refuse_merge = Some("FORBIDDEN");
            server.merge_scopes = Some(scopes);
            server.files = files;
        }
        host::execute_action(&mut env, &merge).unwrap();
        let refused = merges(&store).remove(0);
        assert_eq!(
            refused.not_merged,
            Some(NotMerged::Refused {
                refusal: ProviderRefusal::Forbidden
            })
        );
        assert_eq!(
            refused.operation.failure,
            Some(monitoring::OperationFailure::Permission)
        );
        assert_eq!(refused.refusal_message.as_deref(), Some(STATUS_CHECKS));
        assert!(accounts_awaiting_scope(&store).unwrap().is_empty());
    }
}

#[test]
fn startup_reopens_a_merge_parked_on_refusals_whose_reason_was_never_kept() {
    let (_root, store, item) = fixture(1, true, true);
    let (mut env, merge) = approved(&store, &item);
    env.wire.0.lock().unwrap().refuse_merge = Some("UNPROCESSABLE");
    let mut now = NOW + 23;
    let mut next = Some(merge);
    while let Some(merge) = next {
        env.now = now;
        host::execute_action(&mut env, &merge).unwrap();
        now += 70;
        sync(&store, &item, &env, now);
        next = host::prepare_next_effect(&store, &item, now).unwrap();
    }
    let current = env.wire.0.lock().unwrap().observation.clone();
    packet::settle(&store, &item, &current, now).unwrap();
    // What older builds kept: the refusals, without GitHub's reason.
    let mut ledger = store.load_actions().unwrap();
    for effect in &mut ledger.effects {
        effect.refusal_message = None;
    }
    store.save_actions(&ledger).unwrap();
    assert!(ledger.finals[0].packet.as_ref().unwrap().settled);
    restore(&store).unwrap();
    assert!(
        !store.load_actions().unwrap().finals[0]
            .packet
            .as_ref()
            .unwrap()
            .settled
    );
    // The next merge records GitHub's reason; it then counts toward the bound.
    let retry = host::prepare_next_effect(&store, &item, now + 1)
        .unwrap()
        .unwrap();
    env.now = now + 1;
    host::execute_action(&mut env, &retry).unwrap();
    let last = merges(&store).pop().unwrap();
    assert_eq!(last.refusal_message.as_deref(), Some(STATUS_CHECKS));
    // Recorded refusals count: the bound applies again, then it parks for good.
    now += 1;
    loop {
        now += 70;
        sync(&store, &item, &env, now);
        let Some(merge) = host::prepare_next_effect(&store, &item, now).unwrap() else {
            break;
        };
        env.now = now;
        host::execute_action(&mut env, &merge).unwrap();
    }
    assert_eq!(merge_writes(&env), 2 * MAX_MERGE_ATTEMPTS);
    packet::settle(&store, &item, &current, now + 1).unwrap();
    restore(&store).unwrap();
    let approval = store
        .load_actions()
        .unwrap()
        .finals
        .remove(0)
        .packet
        .unwrap();
    assert_eq!(approval.settlement, Some(packet::Settlement::Refused));
}

#[test]
fn a_refusal_message_is_flattened_and_bounded() {
    use crate::provider::{refusal_message, REFUSAL_MESSAGE_CHARS};
    assert_eq!(
        refusal_message(" Base\n\tbranch\u{7}was  modified. "),
        "Base branch was modified."
    );
    let long = refusal_message(&"é".repeat(2 * REFUSAL_MESSAGE_CHARS));
    assert_eq!(long.chars().count(), REFUSAL_MESSAGE_CHARS);
    assert!(long.ends_with('\u{2026}'));
}
