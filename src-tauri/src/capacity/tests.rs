use super::*;
use crate::{
    monitoring::OperationFailure,
    review::{Failure, ReviewResult},
    storage::Settings,
};
use serde_json::json;

pub(crate) fn fixture(count: usize, capacity: u32, automatic: bool) -> (tempfile::TempDir, Store) {
    let root = tempfile::tempdir().unwrap();
    let store = Store::new(root.path().into());
    let mut settings = Settings {
        capacity,
        ..Settings::default()
    };
    settings.defaults.automatic_agent_start = automatic;
    let mut jobs = Vec::new();
    for i in 1..=count {
        let repo = format!("bbbbbbbb-bbbb-4bbb-8bbb-{i:012}");
        let agent = format!("aaaaaaaa-aaaa-4aaa-8aaa-{i:012}");
        let assignment = format!("cccccccc-cccc-4ccc-8ccc-{i:012}");
        let account = (100 + i).to_string();
        settings.agents.push(
            serde_json::from_value(json!({
                "id":agent,"name":format!("Agent {i}"),"model":"fixture-model",
                "ai_account":{"provider":"copilot","account_id":(200+i).to_string()},
                "prompt":"Review correctness.","signature":"fixture"
            }))
            .unwrap(),
        );
        settings.repositories.push(serde_json::from_value(json!({
            "id":repo,"provider":"github","name":format!("fixture/repo-{i}"),"enabled":true,
            "provider_account_id":account,"provider_repository_id":(300+i).to_string(),
            "watched_authors":[{"id":"11","login":"author"}],
            "assignments":[{"id":assignment,"agent_id":agent,"schedule":settings.defaults.schedule,"comment":true}]
        })).unwrap());
        jobs.push(serde_json::from_value(json!({
            "assignment_id":assignment,"provider":"github","account_id":account,"account_login":"actor",
            "configuration_id":repo,"repository_id":(300+i).to_string(),"repository_name":format!("fixture/repo-{i}"),
            "pull_request_id":i.to_string(),"number":i,"title":"Review","head_sha":"a".repeat(40),
            "observed_base_sha":"b".repeat(40),"trigger_policy":"[[\"11\"],true]",
            "author_id":"11","author_login":"author","watched_author":true,"requested_reviewer":false,
            "waiting":"human_start","detected_at":100,
            "work":{"id":format!("normal-{i}"),"item_id":format!("item-{i}"),"iteration_id":format!("iteration-{i}"),
                "iteration":1,"agent_id":agent,"enqueue_order":i,"pass_ordinal":1,"trigger":"admission",
                "admission":{"watched_author":true,"all_authors":false,"requested_reviewer":false}}
        })).unwrap());
    }
    store.save_settings(&settings).unwrap();
    store.save_queue(&jobs).unwrap();
    (root, store)
}

fn output() -> ReviewResult {
    serde_json::from_value(json!({
        "reviewed_base_sha":"b".repeat(40),
        "output":{"synopsis":"Review completed.","files":[],"findings":[],"decision":"machine_sign_off"},
        "session_id":"fixture","model":"fixture-model","runtime_version":"fixture",
        "input_tokens":1,"output_tokens":1,"tool_calls":1
    })).unwrap()
}

#[test]
fn offline_long_outage_preserves_real_failures_and_resumes_once_after_teardown() {
    use crate::connectivity::{record, Observation};
    let (_root, store) = fixture(1, 1, true);
    let coordinator = Coordinator::default();
    let first = dispatch(&coordinator, &store, 100).remove(0);
    assert!(finish(
        &coordinator,
        &store,
        first,
        Some(Failure::provider("real failure")),
        101
    )
    .is_empty());
    let failed = store.load_reviews().unwrap().remove(0);
    let retry = failed.operation.next_attempt_at.unwrap();
    let active = dispatch(&coordinator, &store, retry).remove(0);
    let Dispatch::Review(run, cancelled) = &active;
    let operation_id = run.operation.id.clone();
    record(&store, Scope::github("101"), Observation::Reachable, retry).unwrap();
    record(
        &store,
        Scope::github("101"),
        Observation::Unreachable,
        retry + 1,
    )
    .unwrap();
    assert!(dispatch(&coordinator, &store, retry + 1).is_empty());
    assert!(cancelled.load(Ordering::SeqCst));
    let stopping = coordinator.snapshot(&store, retry + 1).unwrap();
    assert_eq!((stopping.active, stopping.stopping), (1, 1));
    assert!(finish(
        &coordinator,
        &store,
        active,
        Some(Failure::cancelled()),
        retry + 2
    )
    .is_empty());
    let frozen = store.load_reviews().unwrap().remove(0);
    assert_eq!(frozen.operation.attempt_count, 1);
    assert_eq!(frozen.operation.failure, Some(OperationFailure::Provider));
    assert_eq!(
        frozen.operation.retry_deadline,
        failed.operation.retry_deadline
    );
    let wake = retry + 10 * 86_400;
    for now in [
        retry + 5000,
        retry + 10_000,
        retry + 20_000,
        retry + 40_000,
        wake,
    ] {
        record(&store, Scope::github("101"), Observation::Unreachable, now).unwrap();
        assert!(dispatch(&coordinator, &store, now).is_empty());
        let saved = store.load_reviews().unwrap().remove(0);
        assert_eq!(saved.operation, frozen.operation);
    }
    assert!(coordinator.finished());
    let waiting = coordinator.snapshot(&store, wake).unwrap();
    assert!(waiting.work[0].failure.is_none());
    assert_eq!(
        waiting.work[0].offline.as_ref().unwrap().last_success,
        Some(retry)
    );
    record(&store, Scope::github("101"), Observation::Reachable, wake).unwrap();
    let replacement = dispatch(&coordinator, &store, wake);
    assert_eq!(replacement.len(), 1);
    assert!(dispatch(&coordinator, &store, wake).is_empty());
    let resumed = store.load_reviews().unwrap().remove(0);
    assert_eq!(resumed.operation.id, operation_id);
    assert_eq!(resumed.operation.attempt_count, 2);
    assert_eq!(
        resumed.operation.retry_deadline,
        failed.operation.retry_deadline + wake - retry - 1
    );
    assert!(resumed.result.is_none());
    // A late completion from the stopped attempt is not delivered by the owner:
    // replacement cannot reserve until the prior worker is joined and released.
}

#[test]
fn offline_superseded_work_keeps_planned_primary_and_duck_scopes_probeable() {
    use crate::connectivity::{due_scopes, record, Observation};
    for offline_scope in [Scope::copilot("201"), Scope::copilot("299")] {
        let (_root, store) = fixture(1, 1, true);
        let mut settings = store.load_settings().unwrap();
        let mut duck = settings.agents[0].clone();
        duck.id = "dddddddd-dddd-4ddd-8ddd-dddddddddddd".into();
        duck.name = "Duck".into();
        duck.ai_account.as_mut().unwrap().account_id = "299".into();
        settings.repositories[0].assignments[0].rubber_duck = Some(duck.id.clone());
        settings.agents.push(duck);
        store.save_settings(&settings).unwrap();
        let accounts = BTreeMap::from([(
            "101".into(),
            crate::monitoring::AccountAvailability {
                login: "actor".into(),
                connected: true,
            },
        )]);
        let coordinator = Coordinator::default();
        let active = dispatch(&coordinator, &store, 100).remove(0);
        record(&store, offline_scope.clone(), Observation::Unreachable, 101).unwrap();
        assert!(dispatch(&coordinator, &store, 102).is_empty());
        assert!(finish(
            &coordinator,
            &store,
            active,
            Some(Failure::cancelled()),
            103
        )
        .is_empty());
        let old = store.load_reviews().unwrap().remove(0);
        assert_eq!(old.operation.attempt_count, 0);

        let mut jobs = store.load_queue().unwrap();
        let mut replacement = jobs[0].clone();
        jobs[0].waiting = crate::monitoring::WAITING_SUPERSEDED.into();
        replacement.head_sha = "c".repeat(40);
        let work = replacement.work.as_mut().unwrap();
        work.id = "replacement".into();
        work.iteration_id = "replacement-iteration".into();
        work.iteration += 1;
        jobs.push(replacement);
        store.save_queue(&jobs).unwrap();
        assert!(dispatch(&coordinator, &store, 200).is_empty());
        let retired = store.load_reviews().unwrap().remove(0);
        assert!(retired.operation.ended_superseded());
        assert!(retired.operation.resume_at.is_none());
        assert!(due_scopes(&store, &accounts, 200)
            .unwrap()
            .contains(&offline_scope));

        store.save_automation(&Automation { paused: true }).unwrap();
        assert!(due_scopes(&store, &accounts, 200).unwrap().is_empty());
        assert!(dispatch(&coordinator, &store, 200).is_empty());
        store
            .save_automation(&Automation { paused: false })
            .unwrap();
        settings.repositories[0].enabled = false;
        store.save_settings(&settings).unwrap();
        assert!(!due_scopes(&store, &accounts, 200)
            .unwrap()
            .contains(&offline_scope));
        assert!(dispatch(&coordinator, &store, 200).is_empty());
        settings.repositories[0].enabled = true;
        store.save_settings(&settings).unwrap();

        record(&store, offline_scope, Observation::Reachable, 201).unwrap();
        let replacement = dispatch(&coordinator, &store, 201);
        assert_eq!(replacement.len(), 1);
        let Dispatch::Review(run, _) = &replacement[0];
        assert_eq!(run.job.head_sha, "c".repeat(40));
        assert_eq!(run.operation.attempt_count, 1);
        assert!(run.operation.failure.is_none());
        assert!(dispatch(&coordinator, &store, 201).is_empty());
    }
}

#[test]
fn offline_account_isolation_pause_and_cancel_do_not_resurrect_work() {
    use crate::connectivity::{record, Observation};
    let (_root, store) = fixture(2, 2, true);
    let coordinator = Coordinator::default();
    let mut workers = dispatch(&coordinator, &store, 100);
    record(&store, Scope::copilot("201"), Observation::Unreachable, 110).unwrap();
    dispatch(&coordinator, &store, 110);
    let Dispatch::Review(_, cancelled) = &workers[0];
    assert!(cancelled.load(Ordering::SeqCst));
    let Dispatch::Review(_, other) = &workers[1];
    assert!(!other.load(Ordering::SeqCst));
    finish(
        &coordinator,
        &store,
        workers.remove(0),
        Some(Failure::cancelled()),
        111,
    );
    store.save_automation(&Automation { paused: true }).unwrap();
    record(
        &store,
        Scope::copilot("201"),
        Observation::Reachable,
        10_000,
    )
    .unwrap();
    assert!(dispatch(&coordinator, &store, 10_000).is_empty());
    let mut reviews = store.load_reviews().unwrap();
    let cancelled = reviews
        .iter_mut()
        .find(|r| r.job.account_id == "101")
        .unwrap();
    cancelled
        .operation
        .fail(&Failure::permanent("User cancelled").monitoring(), 10_001);
    store.save_reviews(&reviews).unwrap();
    store
        .save_automation(&Automation { paused: false })
        .unwrap();
    assert!(dispatch(&coordinator, &store, 10_002).is_empty());
    let cancelled = store
        .load_reviews()
        .unwrap()
        .into_iter()
        .find(|r| r.job.account_id == "101")
        .unwrap();
    assert_eq!(cancelled.operation.state, OperationState::Failed);
    assert!(cancelled.result.is_none());
}

#[test]
fn offline_does_not_hide_credentials_permissions_or_invalid_results() {
    use crate::connectivity::{record, Observation};
    for kind in [
        OperationFailure::Credentials,
        OperationFailure::Permission,
        OperationFailure::Permanent,
    ] {
        let (_root, store) = fixture(1, 1, true);
        let coordinator = Coordinator::default();
        let active = dispatch(&coordinator, &store, 100).remove(0);
        record(&store, Scope::github("101"), Observation::Unreachable, 110).unwrap();
        dispatch(&coordinator, &store, 110);
        let error = Failure {
            kind: kind.clone(),
            ..Failure::permanent("typed rejection")
        };
        assert!(finish(&coordinator, &store, active, Some(error), 111).is_empty());
        let saved = store.load_reviews().unwrap().remove(0);
        assert_eq!(saved.operation.state, OperationState::Failed);
        assert_eq!(saved.operation.failure, Some(kind));
        assert_eq!(saved.operation.attempt_count, 1);
        let snapshot = coordinator.snapshot(&store, 111).unwrap();
        assert_eq!((snapshot.waiting, snapshot.blocked), (0, 1));
    }
}

#[test]
fn offline_discards_late_success_and_restart_keeps_suspension() {
    use crate::connectivity::{record, Observation};
    let (_root, store) = fixture(1, 1, true);
    let coordinator = Coordinator::default();
    let active = dispatch(&coordinator, &store, 100).remove(0);
    let id = match &active {
        Dispatch::Review(run, _) => run.operation.id.clone(),
    };
    record(&store, Scope::github("101"), Observation::Unreachable, 110).unwrap();
    dispatch(&coordinator, &store, 110);
    assert!(finish(&coordinator, &store, active, None, 112).is_empty());
    let frozen = store.load_reviews().unwrap().remove(0);
    assert_eq!(frozen.operation.attempt_count, 0);
    assert!(frozen.result.is_none());
    assert!(store.load_publications().unwrap().is_empty());
    review::host::complete(&store, &id, Ok(output()), 120).unwrap();
    assert_eq!(store.load_reviews().unwrap()[0].operation, frozen.operation);
    let reopened = Store::new(_root.path().to_path_buf());
    let replacement_owner = Coordinator::default();
    assert!(dispatch(&replacement_owner, &reopened, 86_400).is_empty());
    record(
        &reopened,
        Scope::github("101"),
        Observation::Reachable,
        86_401,
    )
    .unwrap();
    assert_eq!(dispatch(&replacement_owner, &reopened, 86_401).len(), 1);
}

#[test]
fn offline_freezes_remaining_retry_backoff_without_granting_a_fresh_budget() {
    use crate::connectivity::{record, Observation};
    let (_root, store) = fixture(1, 1, true);
    let coordinator = Coordinator::default();
    let first = dispatch(&coordinator, &store, 100).remove(0);
    finish(
        &coordinator,
        &store,
        first,
        Some(Failure::provider("real failure")),
        101,
    );
    let failed = store.load_reviews().unwrap().remove(0).operation;
    record(&store, Scope::github("101"), Observation::Unreachable, 101).unwrap();
    dispatch(&coordinator, &store, 101);
    record(&store, Scope::github("101"), Observation::Reachable, 86_400).unwrap();
    assert!(dispatch(&coordinator, &store, 86_400).is_empty());
    let resumed = store.load_reviews().unwrap().remove(0).operation;
    assert_eq!(resumed.attempt_count, failed.attempt_count);
    assert_eq!(resumed.failure, failed.failure);
    assert_eq!(resumed.resume_cycle, failed.resume_cycle);
    assert_eq!(resumed.initial_attempt_at, failed.initial_attempt_at);
    assert_eq!(resumed.retry_deadline, failed.retry_deadline + 86_400 - 101);
    assert_eq!(
        resumed.next_attempt_at,
        failed.next_attempt_at.map(|at| at + 86_400 - 101)
    );
    assert_eq!(
        dispatch(&coordinator, &store, resumed.next_attempt_at.unwrap()).len(),
        1
    );
}

fn dispatch(coordinator: &Coordinator, store: &Store, now: i64) -> Vec<Dispatch> {
    let batch = coordinator.dispatch(store, now).unwrap();
    assert!(batch.errors.is_empty(), "{:?}", batch.errors);
    batch.dispatched
}

fn finish(
    coordinator: &Coordinator,
    store: &Store,
    work: Dispatch,
    error: Option<Failure>,
    now: i64,
) -> Vec<Dispatch> {
    let key = work.key();
    let Dispatch::Review(run, _) = work;
    review::host::complete(
        store,
        &run.operation.id,
        error.map_or_else(|| Ok(output()), Err),
        now,
    )
    .unwrap();
    let id = run.operation.id;
    coordinator.release(&key, &id).unwrap();
    dispatch(coordinator, store, now)
}

#[test]
fn production_dispatch_enforces_four_of_seven_and_positive_limits_independent_of_resources() {
    assert_eq!(Settings::default().capacity, 4);
    for limit in [1, 4, 20, 31] {
        let (_root, store) = fixture(7, limit, true);
        let coordinator = Coordinator::default();
        let jobs = store.load_queue().unwrap();
        let workers = dispatch(&coordinator, &store, 100);
        let active = 7.min(limit as usize);
        assert_eq!(workers.len(), active);
        let snapshot = coordinator.snapshot(&store, 100).unwrap();
        assert_eq!(
            (snapshot.active, snapshot.waiting, snapshot.blocked),
            (active, 7 - active, 0)
        );
        assert!(dispatch(&coordinator, &store, 101).is_empty());
        assert_eq!(store.load_queue().unwrap(), jobs);
        assert!(store
            .load_reviews()
            .unwrap()
            .iter()
            .all(|r| r.operation.state == OperationState::Running));
    }
}

#[test]
fn false_legacy_defaults_and_overrides_start_automatically_without_granting_provider_actions() {
    let (root, store) = fixture(2, 1, false);
    let mut settings = store.load_settings().unwrap();
    for repository in &mut settings.repositories {
        repository.overrides.automatic_agent_start = Some(false);
        repository.assignments[0].comment = false;
    }
    settings.agents[0].intelligence = serde_json::from_value(json!({
        "reasoning_effort":"high","context_tier":"long_context"
    }))
    .unwrap();
    store.save_settings(&settings).unwrap();
    let reopened = Store::new(root.path().into());
    let coordinator = Coordinator::default();
    let mut workers = dispatch(&coordinator, &reopened, 100);
    assert_eq!(workers.len(), 1);
    assert_eq!(workers[0].key().id, "normal-1");
    let Dispatch::Review(run, _) = &workers[0];
    assert!(!run.manual_start);
    assert_eq!(
        run.selection.agent.intelligence,
        settings.agents[0].intelligence
    );
    let authority = &run.selection.configuration.as_ref().unwrap().authority;
    assert!(!authority.comment && !authority.approve && !authority.merge);
    assert_eq!(coordinator.snapshot(&reopened, 100).unwrap().waiting, 1);
    let next = finish(&coordinator, &reopened, workers.remove(0), None, 101);
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].key().id, "normal-2");
    assert!(reopened.load_publications().unwrap().is_empty());
    assert!(reopened.load_actions().unwrap().effects.is_empty());
    assert!(reopened.load_monitoring_state().unwrap().health.is_empty());
    let saved = reopened.load_settings().unwrap();
    assert!(!saved.defaults.automatic_agent_start);
    assert!(saved
        .repositories
        .iter()
        .all(|r| r.overrides.automatic_agent_start == Some(false)));
}

#[test]
fn automatic_start_preserves_pause_disable_assignment_and_account_gates() {
    for gate in [
        "pause",
        "disabled",
        "unassigned",
        "missing_ai_account",
        "account_access",
    ] {
        let (_root, store) = fixture(1, 1, false);
        let mut settings = store.load_settings().unwrap();
        settings.repositories[0].overrides.automatic_agent_start = Some(false);
        let mut jobs = store.load_queue().unwrap();
        match gate {
            "pause" => store.save_automation(&Automation { paused: true }).unwrap(),
            "disabled" => settings.repositories[0].enabled = false,
            "unassigned" => settings.repositories[0].assignments.clear(),
            "missing_ai_account" => settings.agents[0].ai_account = None,
            "account_access" => {
                jobs[0].waiting = crate::monitoring::WAITING_ACCOUNT_DISCONNECTED.into()
            }
            _ => unreachable!(),
        }
        store.save_settings(&settings).unwrap();
        store.save_queue(&jobs).unwrap();
        let coordinator = Coordinator::default();
        assert!(dispatch(&coordinator, &store, 100).is_empty(), "{gate}");
        let snapshot = coordinator.snapshot(&store, 100).unwrap();
        assert_eq!(snapshot.active, 0, "{gate}");
        if gate == "pause" {
            assert!(snapshot.paused);
            assert_eq!(snapshot.waiting, 1);
        } else if matches!(gate, "unassigned" | "disabled") {
            assert!(snapshot.work.is_empty());
        } else {
            assert_eq!(snapshot.blocked, 1, "{gate}");
            assert!(snapshot.work[0].reason.is_some(), "{gate}");
        }
        assert_eq!(store.load_queue().unwrap(), jobs);
        assert!(store.load_reviews().unwrap().is_empty());
    }
    let (_root, store) = fixture(1, 1, false);
    let saved = store.load_settings().unwrap();
    let mut invalid = saved.clone();
    invalid.agents.clear();
    assert_eq!(
        store.save_settings(&invalid).unwrap_err(),
        "The selected agent no longer exists. Choose a local agent."
    );
    assert_eq!(store.load_settings().unwrap(), saved);
}

#[test]
fn fifo_skips_blocked_work_and_completion_refills_without_a_poll() {
    let (_root, store) = fixture(7, 1, true);
    let mut jobs = store.load_queue().unwrap();
    jobs[0].waiting = crate::monitoring::WAITING_ACCOUNT_DISCONNECTED.into();
    for job in &mut jobs {
        job.work.as_mut().unwrap().enqueue_order += 1;
    }
    store.save_queue(&jobs).unwrap();
    let coordinator = Coordinator::default();
    let mut workers = dispatch(&coordinator, &store, 100);
    assert_eq!(
        workers[0].key(),
        WorkId {
            kind: Kind::Normal,
            id: "normal-2".into()
        }
    );
    let blocked = coordinator
        .snapshot(&store, 100)
        .unwrap()
        .work
        .into_iter()
        .find(|w| w.key.id == "normal-1")
        .unwrap();
    assert_eq!(blocked.enqueue_order, 2);
    assert_eq!(
        blocked.reason.unwrap(),
        "Review eligibility or repository configuration changed."
    );
    let refilled = finish(&coordinator, &store, workers.remove(0), None, 101);
    assert_eq!(refilled.len(), 1);
    assert_eq!(refilled[0].key().id, "normal-3");
    assert!(!store
        .load_monitoring_state()
        .unwrap()
        .health
        .values()
        .any(|h| h.last_attempt.is_some()));
}

#[test]
fn four_shared_slots_run_jobs_and_leave_two_waiters() {
    let (_root, store) = fixture(6, 4, true);
    let coordinator = Coordinator::default();
    let workers = dispatch(&coordinator, &store, 100);
    assert_eq!(workers.len(), 4);
    assert_eq!(workers[0].key().id, "normal-1");
    let snapshot = coordinator.snapshot(&store, 100).unwrap();
    assert_eq!(
        (snapshot.active, snapshot.waiting, snapshot.blocked),
        (4, 2, 0)
    );
}

#[test]
fn legacy_manual_waits_automatically_resume_after_restart_and_long_capacity_wait() {
    let (_root, store) = fixture(7, 1, false);
    let coordinator = Coordinator::default();
    for index in 1..=7 {
        let mut run =
            review::host::request(&store, &format!("normal-{index}"), false, 100).unwrap();
        run.selection.policy.automatic_agent_start = false;
        run.operation.state = OperationState::Interrupted;
        let mut runs = store.load_reviews().unwrap();
        let saved = runs
            .iter_mut()
            .find(|r| r.operation.id == run.operation.id)
            .unwrap();
        *saved = run;
        store.save_reviews(&runs).unwrap();
    }
    let ids: Vec<_> = store
        .load_reviews()
        .unwrap()
        .iter()
        .map(|r| r.operation.id.clone())
        .collect();
    review::restore(&store).unwrap();
    let workers = dispatch(&coordinator, &store, 10_000);
    assert_eq!(workers.len(), 1);
    let runs = store.load_reviews().unwrap();
    assert_eq!(
        runs.iter()
            .map(|r| r.operation.id.clone())
            .collect::<Vec<_>>(),
        ids
    );
    assert!(runs.iter().all(|r| !r.manual_start));
    assert_eq!(runs[0].operation.initial_attempt_at, 10_000);
    assert_eq!(runs[0].operation.retry_deadline, 10_900);
    assert_eq!(runs[1].operation.attempt_count, 0);
}

#[test]
fn rapid_concurrent_requests_share_one_reservation_owner() {
    let (_root, store) = fixture(7, 4, false);
    let store = Arc::new(Mutex::new(store));
    let coordinator = Arc::new(Coordinator::default());
    let workers = Arc::new(Mutex::new(Vec::new()));
    std::thread::scope(|scope| {
        for _ in 1..=7 {
            let store = store.clone();
            let coordinator = coordinator.clone();
            let workers = workers.clone();
            scope.spawn(move || {
                let store = store.lock().unwrap();
                workers
                    .lock()
                    .unwrap()
                    .extend(dispatch(&coordinator, &store, 100));
            });
        }
    });
    let store = store.lock().unwrap();
    assert_eq!(workers.lock().unwrap().len(), 4);
    assert_eq!(coordinator.snapshot(&store, 100).unwrap().active, 4);
    assert_eq!(store.load_reviews().unwrap().len(), 4);
}

#[test]
fn pause_is_durable_and_rapid_resume_cannot_reuse_stopping_slots() {
    let (_root, store) = fixture(7, 4, true);
    let coordinator = Coordinator::default();
    let mut workers = dispatch(&coordinator, &store, 100);
    let jobs = store.load_queue().unwrap();
    store.save_automation(&Automation { paused: true }).unwrap();
    assert!(dispatch(&coordinator, &store, 101).is_empty());
    let snapshot = coordinator.snapshot(&store, 101).unwrap();
    assert_eq!((snapshot.active, snapshot.stopping), (4, 4));
    for work in &workers {
        let Dispatch::Review(_, token) = work;
        assert!(token.load(Ordering::SeqCst));
    }
    store
        .save_automation(&Automation { paused: false })
        .unwrap();
    assert!(dispatch(&coordinator, &store, 102).is_empty());
    let replacement = finish(
        &coordinator,
        &store,
        workers.remove(0),
        Some(Failure::cancelled()),
        103,
    );
    assert_eq!(replacement.len(), 1);
    assert_eq!(replacement[0].key().id, "normal-1");
    let runs = store.load_reviews().unwrap();
    assert_eq!(
        runs[0].operation.attempt_count, 1,
        "Intentional cancellation consumed no retry."
    );
    assert!(runs[0].result.is_none());
    assert_eq!(store.load_queue().unwrap(), jobs);
}

#[test]
fn capacity_reduction_keeps_oldest_active_and_counts_teardown_until_finished() {
    let (_root, store) = fixture(7, 4, true);
    let coordinator = Coordinator::default();
    let mut workers = dispatch(&coordinator, &store, 100);
    let mut settings = store.load_settings().unwrap();
    settings.capacity = 1;
    store.save_settings(&settings).unwrap();
    assert!(dispatch(&coordinator, &store, 101).is_empty());
    assert_eq!(coordinator.snapshot(&store, 101).unwrap().stopping, 3);
    let Dispatch::Review(_, token) = &workers[0];
    assert!(!token.load(Ordering::SeqCst));
    while workers.len() > 1 {
        assert!(finish(
            &coordinator,
            &store,
            workers.pop().unwrap(),
            Some(Failure::cancelled()),
            102
        )
        .is_empty());
    }
    let refilled = finish(&coordinator, &store, workers.remove(0), None, 103);
    assert_eq!(refilled[0].key().id, "normal-2");
    assert_eq!(coordinator.snapshot(&store, 103).unwrap().active, 1);
    assert_eq!(
        store.load_reviews().unwrap()[0].operation.state,
        OperationState::Completed
    );
}

#[test]
fn real_failure_concurrent_with_pause_is_not_refunded_and_deadline_is_not_reset() {
    let (_root, store) = fixture(1, 4, true);
    let coordinator = Coordinator::default();
    let work = dispatch(&coordinator, &store, 100).remove(0);
    store.save_automation(&Automation { paused: true }).unwrap();
    dispatch(&coordinator, &store, 101);
    finish(&coordinator, &store, work, Some(Failure::timeout()), 102);
    let failed = store.load_reviews().unwrap().remove(0);
    assert_eq!(failed.operation.attempt_count, 1);
    assert_eq!(failed.operation.failure, Some(OperationFailure::Timeout));
    assert_eq!(failed.operation.retry_deadline, 1000);
    store
        .save_automation(&Automation { paused: false })
        .unwrap();
    let work = dispatch(
        &coordinator,
        &store,
        failed.operation.next_attempt_at.unwrap(),
    )
    .remove(0);
    store.save_automation(&Automation { paused: true }).unwrap();
    dispatch(&coordinator, &store, 120);
    finish(&coordinator, &store, work, Some(Failure::cancelled()), 121);
    let stopped = store.load_reviews().unwrap().remove(0);
    assert_eq!(stopped.operation.attempt_count, 1);
    assert_eq!(stopped.operation.retry_deadline, 1000);
    assert_eq!(stopped.operation.failure, Some(OperationFailure::Timeout));
    store
        .save_automation(&Automation { paused: false })
        .unwrap();
    let batch = coordinator.dispatch(&store, 1001).unwrap();
    assert!(batch.dispatched.is_empty());
    assert_eq!(
        store.load_reviews().unwrap()[0].operation.state,
        OperationState::ManualRetry
    );
}

#[test]
fn restart_after_pause_refunds_only_signalled_attempts_and_never_restores_in_process_workers() {
    let (_root, store) = fixture(2, 4, true);
    let coordinator = Coordinator::default();
    dispatch(&coordinator, &store, 100);
    let ids: Vec<_> = store
        .load_reviews()
        .unwrap()
        .iter()
        .map(|r| r.operation.id.clone())
        .collect();
    assert!(dispatch(&coordinator, &store, 101).is_empty());
    assert!(store
        .load_reviews()
        .unwrap()
        .iter()
        .all(|r| r.operation.state == OperationState::Running));
    store.save_automation(&Automation { paused: true }).unwrap();
    dispatch(&coordinator, &store, 102);
    review::restore(&store).unwrap();
    let new_process = Coordinator::default();
    assert!(dispatch(&new_process, &store, 5000).is_empty());
    assert!(store
        .load_reviews()
        .unwrap()
        .iter()
        .all(|r| r.operation.attempt_count == 0));
    store
        .save_automation(&Automation { paused: false })
        .unwrap();
    assert_eq!(dispatch(&new_process, &store, 5000).len(), 2);
    assert_eq!(
        store
            .load_reviews()
            .unwrap()
            .iter()
            .map(|r| r.operation.id.clone())
            .collect::<Vec<_>>(),
        ids
    );
}

#[test]
fn failed_dispatch_does_not_lose_previously_reserved_workers() {
    let (_root, store) = fixture(2, 4, true);
    review::host::request(&store, "normal-2", true, 100).unwrap();
    let mut settings = store.load_settings().unwrap();
    settings.agents[1].prompt = "Changed input.".into();
    store.save_settings(&settings).unwrap();
    let coordinator = Coordinator::default();
    let batch = coordinator.dispatch(&store, 101).unwrap();
    assert_eq!(batch.dispatched.len(), 1);
    assert_eq!(batch.errors.len(), 1);
    assert_eq!(coordinator.snapshot(&store, 101).unwrap().active, 1);
    assert_eq!(
        store.load_reviews().unwrap()[0].operation.state,
        OperationState::Failed
    );
}

#[test]
fn disabled_and_superseded_candidates_leave_capacity_but_keep_their_evidence() {
    let (_root, store) = fixture(3, 1, true);
    review::host::request(&store, "normal-2", false, 100).unwrap();
    let mut settings = store.load_settings().unwrap();
    settings.repositories[0].enabled = false;
    store.save_settings(&settings).unwrap();
    let mut jobs = store.load_queue().unwrap();
    jobs[0].waiting = crate::monitoring::WAITING_REPOSITORY_DISABLED.into();
    jobs[1].waiting = crate::monitoring::WAITING_SUPERSEDED.into();
    store.save_queue(&jobs).unwrap();
    let evidence = store.load_reviews().unwrap();
    let coordinator = Coordinator::default();
    let snapshot = coordinator.snapshot(&store, 101).unwrap();
    assert_eq!(snapshot.work.len(), 1);
    assert_eq!(snapshot.work[0].key.id, "normal-3");
    assert_eq!((snapshot.waiting, snapshot.blocked), (1, 0));
    assert_eq!(store.load_queue().unwrap(), jobs);
    assert_eq!(store.load_reviews().unwrap(), evidence);

    settings.repositories[0].enabled = true;
    store.save_settings(&settings).unwrap();
    jobs[0].waiting = crate::monitoring::WAITING_AI_CAPACITY.into();
    store.save_queue(&jobs).unwrap();
    let snapshot = coordinator.snapshot(&store, 102).unwrap();
    assert_eq!(snapshot.work[0].key.id, "normal-1");
}

#[test]
fn disabling_a_repository_keeps_its_live_reservation_visible_until_teardown() {
    let (_root, store) = fixture(1, 1, true);
    let coordinator = Coordinator::default();
    let worker = dispatch(&coordinator, &store, 100).remove(0);
    let mut settings = store.load_settings().unwrap();
    settings.repositories[0].enabled = false;
    store.save_settings(&settings).unwrap();
    let mut jobs = store.load_queue().unwrap();
    jobs[0].waiting = crate::monitoring::WAITING_REPOSITORY_DISABLED.into();
    store.save_queue(&jobs).unwrap();
    store.save_automation(&Automation { paused: true }).unwrap();
    assert!(dispatch(&coordinator, &store, 101).is_empty());
    let snapshot = coordinator.snapshot(&store, 101).unwrap();
    assert_eq!((snapshot.active, snapshot.stopping), (1, 1));
    assert_eq!(snapshot.work.len(), 1);
    assert_eq!(snapshot.work[0].state, "stopping");
    let Dispatch::Review(run, _) = worker;
    coordinator
        .release(&snapshot.work[0].key, &run.operation.id)
        .unwrap();
    assert!(coordinator.snapshot(&store, 102).unwrap().work.is_empty());
}

#[test]
fn disabled_first_request_retains_order_and_new_work_joins_the_tail() {
    let (_root, store) = fixture(3, 1, true);
    let mut settings = store.load_settings().unwrap();
    settings.repositories[0].enabled = false;
    store.save_settings(&settings).unwrap();
    let coordinator = Coordinator::default();
    let first = dispatch(&coordinator, &store, 100).remove(0);
    assert_eq!(first.key().id, "normal-2");
    settings.repositories[0].enabled = true;
    store.save_settings(&settings).unwrap();
    let mut jobs = store.load_queue().unwrap();
    let mut new = jobs[2].clone();
    new.pull_request_id = "4".into();
    new.number = 4;
    new.work.as_mut().unwrap().id = "new-tail".into();
    new.work.as_mut().unwrap().enqueue_order = store.allocate_enqueue_order().unwrap();
    assert_eq!(new.work.as_ref().unwrap().enqueue_order, 4);
    jobs.push(new);
    store.save_queue(&jobs).unwrap();
    let oldest = finish(&coordinator, &store, first, None, 102).remove(0);
    assert_eq!(oldest.key().id, "normal-1");
    let next = finish(&coordinator, &store, oldest, None, 103).remove(0);
    assert_eq!(next.key().id, "normal-3");
    assert_eq!(
        finish(&coordinator, &store, next, None, 104)[0].key().id,
        "new-tail"
    );
}

#[test]
fn legacy_trust_waits_resume_under_saved_assignment_without_a_confirmation() {
    let (root, store) = fixture(2, 4, true);
    let mut jobs = store.load_queue().unwrap();
    for job in &mut jobs {
        job.waiting = crate::monitoring::WAITING_TRUST_CONFIRMATION.into();
        job.watched_author = false;
        job.author_id = Some("unwatched-author".into());
    }
    store.save_queue(&jobs).unwrap();
    let restored = Store::new(root.path().into());
    let coordinator = Coordinator::default();
    let workers = dispatch(&coordinator, &restored, 100);
    assert_eq!(workers.len(), 2);
    assert!(restored
        .load_reviews()
        .unwrap()
        .iter()
        .all(|run| !run.trust_confirmed
            && !run.manual_start
            && run.operation.state == OperationState::Running));
}

#[test]
fn pause_gates_real_poll_admission_and_corrupt_pause_storage_never_enables_work() {
    let (root, store) = fixture(1, 4, true);
    let coordinator = Coordinator::default();
    let mut monitor = crate::monitoring::Monitor::restore(&store).unwrap();
    store.save_automation(&Automation { paused: true }).unwrap();
    assert!(monitor
        .prepare_checks(&store, 100, true)
        .unwrap()
        .is_empty());
    assert!(dispatch(&coordinator, &store, 100).is_empty());
    assert!(publication_gate(&store).is_err());
    std::fs::write(root.path().join("state/automation.json"), b"{broken").unwrap();
    assert!(coordinator.dispatch(&store, 101).is_err());
    assert!(monitor.prepare_checks(&store, 101, true).is_err());
    assert!(publication_gate(&store).is_err());
    assert!(store.load_reviews().unwrap().is_empty());
}

fn rate_limit(origin: crate::backpressure::Origin, retry_after: Option<i64>) -> Failure {
    Failure {
        cancelled: false,
        kind: OperationFailure::RateLimited,
        message: "Rate limited".into(),
        retry_after_seconds: retry_after,
        origin,
        duck_setup: false,
        refusal: None,
        slept_seconds: 0,
        model: None,
        resume: Default::default(),
    }
}

#[test]
fn a_rate_limit_delays_the_account_without_a_failure_and_other_accounts_keep_flowing() {
    use crate::backpressure::{Origin, Scope};
    let (_root, store) = fixture(3, 4, true);
    let coordinator = Coordinator::default();
    let mut workers = dispatch(&coordinator, &store, 100);
    assert_eq!(workers.len(), 3);
    let limited = workers.remove(0);
    for other in workers {
        finish(&coordinator, &store, other, None, 101);
    }
    finish(
        &coordinator,
        &store,
        limited,
        Some(rate_limit(Origin::Github, Some(3_600))),
        102,
    );
    let run = store
        .load_reviews()
        .unwrap()
        .into_iter()
        .find(|r| r.operation.state == OperationState::Queued)
        .unwrap();
    // Never a failure: no attempt spent, nothing parked, no error text.
    assert_eq!(run.operation.attempt_count, 0);
    assert_eq!(run.operation.failure, None);
    assert_eq!(run.operation.next_attempt_at, Some(3_702));
    assert_eq!(run.error, None);
    assert_eq!(run.operation.failure_class(), None);
    let gates = store.load_backpressure().unwrap();
    assert_eq!(gates.gates.len(), 1);
    assert!(matches!(&gates.gates[0].scope, Scope::Github { .. }));
    // Delayed, not blocked: waiting, with no reason, and nothing dispatches.
    let snapshot = coordinator.snapshot(&store, 200).unwrap();
    let work = snapshot.work.iter().find(|w| w.key.id == run.key).unwrap();
    assert_eq!(
        (work.state, work.reason.as_deref(), work.delayed_until),
        ("waiting", None, Some(3_702))
    );
    assert_eq!((snapshot.waiting, snapshot.blocked), (1, 0));
    assert!(dispatch(&coordinator, &store, 3_000).is_empty());
    // A restart honors the persisted gate.
    let restarted = Coordinator::default();
    assert!(dispatch(&restarted, &store, 3_500).is_empty());
    let resumed = dispatch(&restarted, &store, 3_702);
    assert_eq!(resumed.len(), 1);
}

#[test]
fn a_gated_account_holds_back_work_that_has_not_failed_yet_while_others_run() {
    use crate::backpressure::{record, Scope};
    let (_root, store) = fixture(3, 4, true);
    // Account 101 is the first fixture repository's GitHub account.
    record(&store, Scope::github("101"), Some(600), "seed", 100).unwrap();
    let coordinator = Coordinator::default();
    let workers = dispatch(&coordinator, &store, 100);
    assert_eq!(workers.len(), 2);
    let snapshot = coordinator.snapshot(&store, 100).unwrap();
    assert_eq!(
        snapshot
            .work
            .iter()
            .filter(|w| w.delayed_until == Some(700))
            .count(),
        1
    );
    assert!(store
        .load_reviews()
        .unwrap()
        .iter()
        .all(|r| r.operation.attempt_count == 1));
}

#[test]
fn a_copilot_rate_limit_gates_only_agents_on_that_ai_account() {
    use crate::backpressure::{Origin, Scope};
    let (_root, store) = fixture(2, 4, true);
    let coordinator = Coordinator::default();
    let mut workers = dispatch(&coordinator, &store, 100);
    finish(
        &coordinator,
        &store,
        workers.remove(0),
        Some(rate_limit(Origin::Copilot, None)),
        101,
    );
    let gates = store.load_backpressure().unwrap();
    assert_eq!(gates.gates.len(), 1);
    assert_eq!(gates.gates[0].scope, Scope::copilot("201"));
    let run = store
        .load_reviews()
        .unwrap()
        .into_iter()
        .find(|r| r.operation.state == OperationState::Queued)
        .unwrap();
    assert_eq!(run.operation.attempt_count, 0);
    assert_eq!(run.operation.failure, None);
    // Exponential backoff from 30s; a success on that account clears the gate.
    let until = gates.gates[0].until;
    assert!((131..=134).contains(&until), "{until}");
    assert!(dispatch(&coordinator, &store, until - 1).is_empty());
    let retry = dispatch(&coordinator, &store, until);
    assert_eq!(retry.len(), 1);
    finish(
        &coordinator,
        &store,
        retry.into_iter().next().unwrap(),
        None,
        until + 1,
    );
    assert!(store.load_backpressure().unwrap().gates.is_empty());
}

#[test]
fn repeated_rate_limits_never_park_or_reach_needs_attention() {
    use crate::backpressure::Origin;
    let (_root, store) = fixture(1, 4, true);
    let coordinator = Coordinator::default();
    let mut now = 100;
    for _ in 0..8 {
        let work = dispatch(&coordinator, &store, now).remove(0);
        finish(
            &coordinator,
            &store,
            work,
            Some(rate_limit(Origin::Copilot, None)),
            now + 1,
        );
        let run = store.load_reviews().unwrap().remove(0);
        assert_eq!(run.operation.state, OperationState::Queued);
        assert_eq!(run.operation.attempt_count, 0);
        assert!(!run.operation.parked());
        let snapshot = coordinator.snapshot(&store, now + 2).unwrap();
        assert_eq!(snapshot.blocked, 0);
        assert!(snapshot.work.iter().all(|w| w.failure.is_none()));
        now = run.operation.next_attempt_at.unwrap();
    }
    // The wait is capped at 15 minutes however many limits stack up.
    let gates = store.load_backpressure().unwrap();
    assert!(gates.gates[0].until - 100 < 8 * 901);
    assert!(gates.gates[0].step >= 5);
}
