use super::*;
use crate::provider::{ProviderRefusal, Stack};

const UUID: &str = "0b5e7c1a-2f3d-4e6a-9b8c-7d1e2f3a4b5c";
const PATH: &str = "/repos/example/repo/pulls/1/merge-async";

fn bottom() -> Stack {
    Stack::Member {
        position: 1,
        downstack: vec![],
    }
}

fn answer(status: &str) -> Value {
    match status {
        "merged" => {
            json!({"status":"merged","details":{"message":"Pull request was merged.","sha":"c".repeat(40)}})
        }
        "enqueued" => {
            json!({"status":"enqueued","details":{"message":"Added to the merge queue.","uuid":UUID}})
        }
        _ => {
            json!({"status":status,"details":{"message":"Merge request is in progress.","uuid":UUID,
            "merge_method":"squash","merge_action":"default","expected_head_sha":"a".repeat(40),"bypass_rules":false}})
        }
    }
}

/// Approve an approve-and-merge final on a PR read with `stack`, and prepare
/// its merge when the stack lets it.
fn approved<'a>(store: &'a Store, item: &str, stack: Stack) -> (Env<'a>, Option<Effect>) {
    approve_exits::exit_run(store, approve_exits::approve_exit(true), false);
    let mut current = observed();
    current.stack = stack.clone();
    approve_exits::adopted(store, item, current);
    let mut env = env(store);
    env.wire.0.lock().unwrap().observation.stack = stack;
    let approve = host::prepare_next_effect(store, item, NOW + 20)
        .unwrap()
        .unwrap();
    assert_eq!(approve.action, Action::Approve);
    host::execute_action(&mut env, &approve).unwrap();
    sync(store, item, &env, NOW + 22);
    env.now = NOW + 23;
    let merge = host::prepare_next_effect(store, item, NOW + 23).unwrap();
    (env, merge)
}

fn sync(store: &Store, item: &str, env: &Env<'_>, now: i64) {
    let current = env.wire.0.lock().unwrap().observation.clone();
    synchronize(store, item, Ok(current), now).unwrap();
}

/// One coordinator pass: the running merges' results, then the PR.
fn observe(store: &Store, item: &str, env: &Env<'_>, now: i64) {
    let job = store.load_queue().unwrap().remove(0);
    let running = crate::actions::running_merges(store, &job).unwrap();
    let results = host::read_merge_results(&GithubClient::new(env.wire.clone()), &job, running);
    crate::actions::record_merge_results(store, results).unwrap();
    let current = env.wire.0.lock().unwrap().observation.clone();
    host::record_observation(store, item, Ok(current), now).unwrap();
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

fn writes(env: &Env<'_>, path: &str) -> Vec<Value> {
    env.wire
        .0
        .lock()
        .unwrap()
        .writes
        .iter()
        .filter(|(p, _)| p == path)
        .map(|(_, body)| body.clone())
        .collect()
}

fn merged(env: &Env<'_>) {
    let mut server = env.wire.0.lock().unwrap();
    server.observation.state = "MERGED".into();
    server.observation.merged_by = Some("22".into());
    server.observation.merge_commit = Some("c".repeat(40));
}

#[test]
fn a_stacked_merge_is_sent_async_pinned_and_its_running_result_is_followed() {
    let (_root, store, item) = fixture(1, true, true);
    let (mut env, merge) = approved(&store, &item, bottom());
    {
        let mut server = env.wire.0.lock().unwrap();
        server.merge_async.push_back((202, answer("pending")));
        server
            .merge_results
            .extend((0..4).map(|_| answer("pending")));
    }
    host::execute_action(&mut env, &merge.unwrap()).unwrap();
    let sent = writes(&env, PATH);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["sha"], "a".repeat(40));
    assert_eq!(sent[0]["merge_method"], "squash");
    assert_eq!(sent[0]["merge_action"], "default");
    assert_eq!(sent[0]["bypass_rules"], false);
    assert!(writes(&env, "/graphql").is_empty(), "no GraphQL merge");
    let running = merges(&store).remove(0);
    assert_eq!(running.state, EffectState::Uncertain);
    assert!(running.merge_pending());
    assert_eq!(running.merge_request.as_ref().unwrap().uuid, UUID);
    // Running is not an unresolved outcome: nothing asks for a human.
    let row = &queue::snapshot(&store, vec![]).unwrap().items[0];
    assert_ne!(row.state, State::Failed);
    // Its reads are paced and spend no reconcile attempt.
    env.wire
        .0
        .lock()
        .unwrap()
        .merge_results
        .push_back(answer("pending"));
    observe(&store, &item, &env, NOW + 90);
    let still = merges(&store).remove(0);
    assert!(still.merge_pending());
    assert_eq!(still.reconcile_attempts, 0);
    assert!(host::next_target(&store, NOW + 91).unwrap().is_none());
    // An explicit reconcile is one read, never a standing request.
    request_reconciliation(&store, &still.id, NOW + 95).unwrap();
    env.wire
        .0
        .lock()
        .unwrap()
        .merge_results
        .push_back(answer("pending"));
    observe(&store, &item, &env, NOW + 96);
    assert!(!merges(&store)[0].reconcile_requested);
    // GitHub finishes: the result attributes the merge to this request.
    merged(&env);
    env.wire
        .0
        .lock()
        .unwrap()
        .merge_results
        .push_back(answer("merged"));
    observe(&store, &item, &env, NOW + 160);
    let done = merges(&store).remove(0);
    assert_eq!(done.state, EffectState::Confirmed);
    let receipt = done.receipt.unwrap();
    assert_eq!(receipt.merge_commit, Some("c".repeat(40)));
    assert_eq!(receipt.id, UUID);
    assert_eq!(writes(&env, PATH).len(), 1, "never resent");
}

#[test]
fn a_running_request_answers_409_and_is_followed_but_never_attributed() {
    // Finished in-call, or on a later read: the PR read settles it, unattributed.
    for later in [false, true] {
        let (_root, store, item) = fixture(1, true, true);
        let (mut env, merge) = approved(&store, &item, bottom());
        {
            let mut server = env.wire.0.lock().unwrap();
            server.merge_async.push_back((409, answer("pending")));
            if later {
                server
                    .merge_results
                    .extend((0..4).map(|_| answer("pending")));
            }
            server.merge_results.push_back(answer("merged"));
        }
        host::execute_action(&mut env, &merge.unwrap()).unwrap();
        let followed = merges(&store).remove(0);
        assert_eq!(followed.state, EffectState::Uncertain, "later {later}");
        if later {
            let request = followed.merge_request.unwrap();
            assert!(request.adopted && request.pending);
            assert_eq!(request.uuid, UUID);
        }
        observe(&store, &item, &env, NOW + 90);
        let settled = merges(&store).remove(0);
        assert_eq!(settled.state, EffectState::ExternalMerge, "later {later}");
        assert!(settled.receipt.is_none());
        assert_eq!(writes(&env, PATH).len(), 1);
    }
}

#[test]
fn a_rate_limited_merge_request_is_reconciled_and_resent_not_ended() {
    for (status, body) in [
        (429, json!({"message":"Too many requests"})),
        (403, json!({"message":"API rate limit exceeded for user."})),
    ] {
        let (_root, store, item) = fixture(1, true, true);
        let (mut env, merge) = approved(&store, &item, bottom());
        env.wire
            .0
            .lock()
            .unwrap()
            .merge_async
            .push_back((status, body));
        host::execute_action(&mut env, &merge.unwrap()).unwrap();
        assert_eq!(merges(&store)[0].state, EffectState::Uncertain, "{status}");
        observe(&store, &item, &env, NOW + 90);
        assert_eq!(merges(&store)[0].not_merged, Some(NotMerged::Reconciled));
        let retry = host::prepare_next_effect(&store, &item, NOW + 91).unwrap();
        assert_eq!(retry.map(|e| e.action), Some(Action::Merge), "{status}");
    }
}

#[test]
fn a_forbidden_stacked_merge_of_a_workflow_change_waits_for_the_scope() {
    let (_root, store, item) = fixture(1, true, true);
    let (mut env, merge) = approved(&store, &item, bottom());
    {
        let mut server = env.wire.0.lock().unwrap();
        server.merge_scopes = Some("repo");
        server.files = vec![".github/workflows/ci.yml"];
        server.merge_async.push_back((
            403,
            json!({"message":"refusing to allow an OAuth App to create or update workflow"}),
        ));
    }
    host::execute_action(&mut env, &merge.unwrap()).unwrap();
    let refused = merges(&store).remove(0);
    assert_eq!(
        refused.awaiting_scope(),
        Some(crate::provider::OAuthScope::Workflow)
    );
    assert!(accounts_awaiting_scope(&store).unwrap().contains("22"));
}

#[test]
fn an_enqueued_async_merge_is_followed_by_the_merge_queue() {
    let (_root, store, item) = fixture(1, true, true);
    let (mut env, merge) = approved(&store, &item, bottom());
    env.wire
        .0
        .lock()
        .unwrap()
        .merge_async
        .push_back((202, answer("enqueued")));
    host::execute_action(&mut env, &merge.unwrap()).unwrap();
    assert_eq!(merges(&store)[0].state, EffectState::Queued);
}

#[test]
fn a_failed_async_merge_is_a_typed_refusal_with_its_message_and_is_retried() {
    let (_root, store, item) = fixture(1, true, true);
    let (mut env, merge) = approved(&store, &item, bottom());
    {
        let mut server = env.wire.0.lock().unwrap();
        server.merge_async.push_back((202, answer("pending")));
        server.merge_results.push_back(
            json!({"status":"failed","details":{"message":"Required status check \"build\" is expected."}}),
        );
    }
    host::execute_action(&mut env, &merge.unwrap()).unwrap();
    let failed = merges(&store).remove(0);
    assert_eq!(failed.state, EffectState::Rejected);
    assert_eq!(
        failed.not_merged,
        Some(NotMerged::Refused {
            refusal: ProviderRefusal::MergeFailed
        })
    );
    assert_eq!(
        failed.refusal_message.as_deref(),
        Some("Required status check \"build\" is expected.")
    );
    // Counted like any refusal; the next merge goes through every gate.
    sync(&store, &item, &env, NOW + 90);
    let retry = host::prepare_next_effect(&store, &item, NOW + 91)
        .unwrap()
        .unwrap();
    assert_eq!(retry.action, Action::Merge);
}

#[test]
fn a_400_not_ready_answer_is_a_definitive_refusal() {
    let (_root, store, item) = fixture(1, true, true);
    let (mut env, merge) = approved(&store, &item, bottom());
    env.wire.0.lock().unwrap().merge_async.push_back((
        400,
        json!({"status":"failed","details":{"message":"Pull request is in draft."}}),
    ));
    host::execute_action(&mut env, &merge.unwrap()).unwrap();
    let refused = merges(&store).remove(0);
    assert_eq!(refused.state, EffectState::Rejected);
    assert!(!refused.needs_reconciliation());
    assert_eq!(
        refused.not_merged,
        Some(NotMerged::Refused {
            refusal: ProviderRefusal::Unprocessable
        })
    );
    assert_eq!(
        refused.refusal_message.as_deref(),
        Some("Pull request is in draft.")
    );
}

#[test]
fn a_lost_async_request_reconciles_by_a_read_then_adopts_the_running_request() {
    let (_root, store, item) = fixture(1, true, true);
    let (mut env, merge) = approved(&store, &item, bottom());
    env.wire.0.lock().unwrap().lose_merge = true;
    host::execute_action(&mut env, &merge.unwrap()).unwrap();
    assert_eq!(merges(&store)[0].state, EffectState::Uncertain);
    // The read shows the pinned head open and unmerged: sent again, which GitHub
    // answers with the request it is already running.
    observe(&store, &item, &env, NOW + 30);
    assert_eq!(merges(&store)[0].not_merged, Some(NotMerged::Reconciled));
    {
        let mut server = env.wire.0.lock().unwrap();
        server.merge_async.push_back((409, answer("pending")));
        server.merge_results.push_back(answer("merged"));
    }
    let retry = host::prepare_next_effect(&store, &item, NOW + 31)
        .unwrap()
        .unwrap();
    env.now = NOW + 31;
    host::execute_action(&mut env, &retry).unwrap();
    // Possibly ours, possibly not: merged, never sent again, unattributed.
    observe(&store, &item, &env, NOW + 40);
    assert_eq!(merges(&store)[1].state, EffectState::ExternalMerge);
    assert_eq!(writes(&env, PATH).len(), 2);
}

#[test]
fn an_upper_stack_pr_waits_for_its_stack_then_merges_once_it_is_the_bottom() {
    for own in [false, true] {
        let (_root, store, item) = fixture(1, true, true);
        let upper = Stack::Member {
            position: 2,
            downstack: vec![7],
        };
        let env = if own {
            approve_exits::exit_run(&store, approve_exits::approve_exit(true), true);
            let mut current = observed();
            current.author_id = "22".into();
            current.stack = upper.clone();
            approve_exits::adopted(&store, &item, current.clone());
            let env = env(&store);
            env.wire.0.lock().unwrap().observation = current;
            env
        } else {
            let (env, merge) = approved(&store, &item, upper.clone());
            assert!(merge.is_none(), "an open PR below holds the merge");
            env
        };
        for now in [NOW + 30, NOW + 100, NOW + 170] {
            sync(&store, &item, &env, now);
            let current = env.wire.0.lock().unwrap().observation.clone();
            packet::settle(&store, &item, &current, now).unwrap();
            assert!(host::prepare_next_effect(&store, &item, now)
                .unwrap()
                .is_none_or(|e| e.action == Action::Approve));
        }
        assert!(writes(&env, PATH).is_empty(), "own {own}");
        assert!(!action_taken(
            &store.load_actions().unwrap().effects,
            &item,
            Action::Merge
        ));
        let current = env.wire.0.lock().unwrap().observation.clone();
        assert!(current
            .blocker(Action::Merge)
            .unwrap()
            .starts_with("Waiting for stack \u{b7} #7"));
        let row = &queue::snapshot(&store, vec![]).unwrap().items[0];
        assert_eq!(row.state, State::WaitingForAuthor, "own {own}");
        assert_eq!(row.hold, Some(queue::hold::Hold::Stack));
        assert_eq!(row.hold_on, Some(7));
        // The PR below merged: this one is the bottom now.
        env.wire.0.lock().unwrap().observation.stack = Stack::Member {
            position: 2,
            downstack: vec![],
        };
        sync(&store, &item, &env, NOW + 240);
        let merge = host::prepare_next_effect(&store, &item, NOW + 241)
            .unwrap()
            .unwrap();
        assert_eq!(merge.action, Action::Merge, "own {own}");
        env.wire
            .0
            .lock()
            .unwrap()
            .merge_async
            .push_back((200, json!({"status":"merged","details":{"message":"Pull request was merged.","sha":"c".repeat(40),"uuid":UUID}})));
        let mut env = env;
        env.now = NOW + 241;
        host::execute_action(&mut env, &merge).unwrap();
        assert_eq!(merges(&store)[0].state, EffectState::Confirmed, "own {own}");
    }
}

#[test]
fn a_graphql_refusal_of_a_stacked_pr_rearms_after_upgrade_without_spending_attempts() {
    let (_root, store, item) = fixture(1, true, true);
    // An older build: no stack read, every GraphQL merge refused, then parked.
    let (mut env, merge) = approved(&store, &item, Stack::Unknown);
    let mut merge = merge.unwrap();
    env.wire.0.lock().unwrap().refuse_merge = Some("UNPROCESSABLE");
    let mut now = NOW + 23;
    for _ in 0..MAX_MERGE_ATTEMPTS {
        env.now = now;
        host::execute_action(&mut env, &merge).unwrap();
        now += 70;
        sync(&store, &item, &env, now);
        if let Some(next) = host::prepare_next_effect(&store, &item, now).unwrap() {
            merge = next;
        }
    }
    let current = env.wire.0.lock().unwrap().observation.clone();
    packet::settle(&store, &item, &current, now).unwrap();
    assert!(merge_attempts_exhausted(
        &store.load_actions().unwrap().effects,
        &item
    ));
    assert_eq!(
        queue::snapshot(&store, vec![]).unwrap().items[0].state,
        State::Failed
    );
    // Upgrade: the parked PR is read once to learn its stack membership.
    restore(&store).unwrap();
    now += 70;
    assert_eq!(
        host::next_target(&store, now).unwrap().map(|i| i.id),
        Some(item.clone())
    );
    {
        let mut server = env.wire.0.lock().unwrap();
        server.refuse_merge = None;
        server.observation.stack = bottom();
        server.merge_async.push_back((202, answer("pending")));
        server.merge_results.push_back(answer("merged"));
    }
    observe(&store, &item, &env, now);
    let effects = store.load_actions().unwrap().effects;
    assert!(effects
        .iter()
        .filter(|e| e.action == Action::Merge)
        .all(|e| e.not_merged == Some(NotMerged::StackRequiresAsync)));
    assert!(!action_taken(&effects, &item, Action::Merge));
    let next = host::prepare_next_effect(&store, &item, now + 1)
        .unwrap()
        .unwrap();
    assert_eq!(next.action, Action::Merge);
    env.now = now + 1;
    host::execute_action(&mut env, &next).unwrap();
    assert_eq!(merges(&store).last().unwrap().state, EffectState::Confirmed);
    assert_eq!(writes(&env, PATH).len(), 1);
}

#[test]
fn a_graphql_refusal_of_an_unstacked_pr_stays_counted() {
    let (_root, store, item) = fixture(1, true, true);
    let (mut env, merge) = approved(&store, &item, Stack::Unknown);
    env.wire.0.lock().unwrap().refuse_merge = Some("UNPROCESSABLE");
    host::execute_action(&mut env, &merge.unwrap()).unwrap();
    env.wire.0.lock().unwrap().observation.stack = Stack::Unstacked;
    sync(&store, &item, &env, NOW + 90);
    assert_eq!(
        merges(&store)[0].not_merged,
        Some(NotMerged::Refused {
            refusal: ProviderRefusal::Unprocessable
        })
    );
}
