use pr_sniper_lib::provider::prelude::*;
use pr_sniper_lib::{
    github::{
        metadata::{Lifecycle, PullRequest},
        provider::{GithubClient, Response, Transport},
        publication::{MutationTransport, Request, SendFailure},
        review::{ReviewContext, ReviewFile},
        ConnectionError,
    },
    monitoring::{JobOperation, OperationFailure, OperationState, QueueJob},
    publication::{
        self, Batch, Environment, Gate, Mutation, Phase, Publication, Receipt, RemoteState,
        WriteFailure,
    },
    review::{Failure, ReviewRun, Selection},
    storage::{Settings, Store},
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

fn settings() -> Settings {
    serde_json::from_value(json!({
        "launch_at_login":false,
        "repositories":[{"id":"repo","provider":"github","name":"example/repo","enabled":true,
            "provider_account_id":"22","provider_repository_id":"100",
            "watched_authors":[{"id":"11","login":"author"}],
            "assignments":[{"id":"assignment","agent_id":"agent","schedule":{"kind":"interval","minutes":5,"timezone":"UTC"},"comment":true}]}],
        "agents":[{"id":"agent","name":"Reviewer","model":"configured-model",
            "ai_account":{"provider":"copilot","account_id":"33"},"prompt":"Review correctness.","signature":"stored custom signature"}]
    })).unwrap()
}

fn job() -> QueueJob {
    serde_json::from_value(json!({
        "assignment_id":"assignment","provider":"github","account_id":"22","account_login":"owner",
        "configuration_id":"repo","repository_id":"100","repository_name":"example/repo",
        "pull_request_id":"9","number":1,"title":"Review","head_sha":"a".repeat(40),
        "trigger_policy":"[[\"11\"],true]","author_id":"11","author_login":"author",
        "watched_author":true,"all_authors":false,"requested_reviewer":false,
        "waiting":"human_start","detected_at":100
    }))
    .unwrap()
}

fn pull() -> PullRequest {
    PullRequest {
        mentioned: false,
        id: "9".into(),
        number: 1,
        title: "Review".into(),
        author: Some(pr_sniper_lib::github::Identity {
            id: "11".into(),
            login: "author".into(),
        }),
        requested_reviewers: vec![],
        requested_teams: vec![],
        state: Lifecycle::Open,
        draft: false,
        head_sha: "a".repeat(40),
        base_sha: "b".repeat(40),
        head_repository_id: Some("100".into()),
        base_repository_id: "100".into(),
        updated_at: "2026-09-27T00:00:00Z".into(),
        files: vec![],
    }
}

fn review() -> ReviewRun {
    let job = job();
    let mut operation = JobOperation::review(&job, 100);
    operation.state = OperationState::Completed;
    ReviewRun {
        failed_duck: None,
        failed_model: None,
        attempt_ducks: Vec::new(),
        mode: pr_sniper_lib::review::RunMode::Packet,
        packet: None,
        feedback_context: None,
        key: pr_sniper_lib::review::key(&job, "assignment"),
        selection: Selection::resolve(&settings(), &job, "assignment").unwrap().into(),
        job,
        assignment_id: "assignment".into(),
        operation,
        manual_start: true,
        trust_confirmed: true,
        phase: "Complete".into(),
        error: None,
        result: Some(serde_json::from_value(json!({
            "reviewed_base_sha":"b".repeat(40),
            "output":{"exit":{"exit":"comments","new_comments":[{"path":"source.rs","line":1,"body":"A defect. Evidence."}],
                "reply_comments":[],"resolve_own_threads":[]}},
            "session_id":"session","model":"configured-model","runtime_version":"fixture",
            "input_tokens":10,"output_tokens":10,"tool_calls":1
        })).unwrap()),
    }
}

/// The exit's new comments, for tests that reshape the batch.
fn new_comments(run: &mut Publication) -> &mut Vec<pr_sniper_lib::exits::NewComment> {
    match run.review.result.as_mut().unwrap().output.exit.as_mut() {
        Some(pr_sniper_lib::exits::ExitOutcome::Comments { new_comments, .. }) => new_comments,
        _ => panic!("comment exit expected"),
    }
}

fn context(pull: PullRequest) -> ReviewContext {
    ReviewContext {
        pull,
        base_revision: "b".repeat(40),
        files: vec![ReviewFile {
            path: "source.rs".into(),
            previous_path: None,
            status: "modified".into(),
            patch: Some("@@ -1 +1 @@\n-old\n+new".into()),
        }],
        head: BTreeMap::new(),
        base: BTreeMap::new(),
    }
}

#[derive(Default)]
struct Server {
    reviews: Vec<Value>,
    comments: BTreeMap<u64, Vec<Value>>,
    writes: Vec<(String, String, Value)>,
    fault: Option<(Mutation, Fault)>,
    comparison_files: Option<Value>,
    comparisons: usize,
}

#[derive(Clone, Copy)]
enum Fault {
    Before,
    After,
    Reject,
    RateLimit,
    /// GitHub answered 401 and the token renewal then failed offline.
    Refused,
}

#[derive(Clone)]
struct Wire(Arc<Mutex<Server>>);

fn response(value: Value) -> Response {
    Response {
        status: 200,
        headers: BTreeMap::new(),
        body: serde_json::to_vec(&value).unwrap(),
    }
}

impl Transport for Wire {
    fn get(&self, path: &str) -> Result<Response, ConnectionError> {
        let mut server = self.0.lock().unwrap();
        if path.contains("/compare/") {
            server.comparisons += 1;
            assert_eq!(
                path,
                format!(
                    "/repos/example/repo/compare/{}...{}?per_page=1&page=1",
                    "b".repeat(40),
                    "a".repeat(40)
                )
            );
            return Ok(response(
                json!({"files":server.comparison_files.clone().unwrap_or_else(||
                json!([{"filename":"source.rs","patch":"@@ -1 +1 @@\n-old\n+new"}]))}),
            ));
        }
        let (resource, query) = path.split_once('?').unwrap();
        let page = query
            .strip_prefix("per_page=100&page=")
            .unwrap()
            .parse::<usize>()
            .unwrap();
        let values = if resource.ends_with("/reviews") {
            server.reviews.clone()
        } else if resource.ends_with("/comments") {
            let id = resource.split('/').nth(7).unwrap().parse::<u64>().unwrap();
            server.comments.get(&id).cloned().unwrap_or_default()
        } else {
            panic!("Unexpected GET {path}");
        };
        let mut result = response(json!(values
            .iter()
            .skip((page - 1) * 100)
            .take(100)
            .collect::<Vec<_>>()));
        if page * 100 < values.len() {
            result.headers.insert(
                "link".into(),
                format!(
                    "<https://api.github.com{resource}?per_page=100&page={}>; rel=\"next\"",
                    page + 1
                ),
            );
        }
        Ok(result)
    }
}

fn mutation_of(path: &str, request: &Request) -> Mutation {
    match request {
        Request::Post(_) if path.ends_with("/events") => Mutation::Submit,
        Request::Post(_) => Mutation::Create,
        Request::Patch(_) | Request::Put(_) => unreachable!("publication never edits"),
        Request::Delete => Mutation::Discard,
    }
}

impl MutationTransport for Wire {
    fn send_mutation(&self, path: &str, request: Request) -> Result<Response, SendFailure> {
        {
            let mut server = self.0.lock().unwrap();
            let mutation = mutation_of(path, &request);
            if matches!(server.fault, Some((target, Fault::Refused)) if target == mutation) {
                server.fault = None;
                let body = match &request {
                    Request::Post(body) | Request::Patch(body) | Request::Put(body) => body.clone(),
                    Request::Delete => Value::Null,
                };
                server.writes.push(("POST".into(), path.into(), body));
                return Err(SendFailure {
                    error: ConnectionError::Network,
                    uncertain: false,
                });
            }
        }
        self.mutate(path, request).map_err(|error| SendFailure {
            error,
            uncertain: true,
        })
    }

    fn mutate(&self, path: &str, request: Request) -> Result<Response, ConnectionError> {
        let mut server = self.0.lock().unwrap();
        let (method, body, mutation) = match request {
            Request::Post(body) => (
                "POST",
                body,
                if path.ends_with("/events") {
                    Mutation::Submit
                } else {
                    Mutation::Create
                },
            ),
            Request::Patch(_) | Request::Put(_) => unreachable!("publication never edits"),
            Request::Delete => ("DELETE", Value::Null, Mutation::Discard),
        };
        let fault = if server.fault.is_some_and(|(target, _)| target == mutation) {
            server.fault.take().map(|(_, fault)| fault)
        } else {
            None
        };
        server
            .writes
            .push((method.into(), path.into(), body.clone()));
        if matches!(fault, Some(Fault::Before)) {
            return Err(ConnectionError::Timeout);
        }
        if matches!(fault, Some(Fault::Reject)) {
            return Ok(Response {
                status: 422,
                ..response(json!({"message":"private provider detail"}))
            });
        }
        if matches!(fault, Some(Fault::RateLimit)) {
            return Ok(Response {
                status: 429,
                headers: BTreeMap::from([("retry-after".into(), "17".into())]),
                ..response(json!({"message":"rate limited"}))
            });
        }
        let value = match mutation {
            Mutation::Create => {
                assert!(body.get("event").is_none(), "Create must remain pending");
                assert!(
                    body["comments"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .all(|c| c.get("diff_position").is_none()),
                    "Local mapping evidence is not a GitHub request parameter"
                );
                let id = server.reviews.len() as u64 + 1;
                let value = json!({"id":id,"user":{"id":22},"body":body["body"],"commit_id":body["commit_id"],
                    "state":"PENDING","pull_request_url":"https://api.github.com/repos/example/repo/pulls/1"});
                let comments = body["comments"].as_array().unwrap().iter().enumerate().map(|(i,c)| json!({
                    "id":id * 100 + i as u64,"user":{"id":22},"pull_request_review_id":id,
                    "path":c["path"],"body":c["body"],"side":null,"line":null,"original_line":null,
                    "start_line":null,"position":2,
                    "original_commit_id":body["commit_id"]
                })).collect();
                server.comments.insert(id, comments);
                server.reviews.push(value.clone());
                value
            }
            Mutation::Submit => {
                assert_eq!(body["event"], "COMMENT");
                let id = path.split('/').nth(7).unwrap().parse::<u64>().unwrap();
                let review = server.reviews.iter_mut().find(|r| r["id"] == id).unwrap();
                assert_eq!(review["state"], "PENDING");
                review["state"] = json!("COMMENTED");
                review["submitted_at"] = json!("2026-09-27T00:00:00Z");
                let value = review.clone();
                for comment in server.comments.get_mut(&id).unwrap() {
                    comment["side"] = json!("RIGHT");
                    comment["line"] = json!(1);
                    comment["original_line"] = json!(1);
                }
                value
            }
            Mutation::Discard => {
                let id = path.rsplit('/').next().unwrap().parse::<u64>().unwrap();
                let index = server.reviews.iter().position(|r| r["id"] == id).unwrap();
                assert_eq!(server.reviews[index]["state"], "PENDING");
                server.reviews.remove(index)
            }
        };
        if matches!(fault, Some(Fault::After)) {
            return Err(ConnectionError::Timeout);
        }
        Ok(response(value))
    }
}

#[derive(Clone, Copy, Debug)]
enum Change {
    Head,
    Base,
    Draft,
    Closed,
    Author,
    Disabled,
    Comment,
    Gate,
    Cancel,
    Scope,
    Permission,
    HeadIneligible,
    Lens,
}

struct Fixture {
    _root: tempfile::TempDir,
    store: Store,
    wire: Wire,
    settings: Settings,
    pull: PullRequest,
    job: QueueJob,
    now: i64,
    inspections: usize,
    change: Option<(usize, Change)>,
    cancelled: bool,
    active: bool,
    can_comment: bool,
    requeues: usize,
    fail_save_after_writes: Option<usize>,
    move_head_during_prepare: bool,
    fail_inspection: Option<usize>,
    pause_after_mutation: Option<Mutation>,
    prepare_failure: Option<Failure>,
    diagnostics: bool,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        Self {
            store: Store::new(root.path().into()),
            _root: root,
            wire: Wire(Arc::new(Mutex::new(Server::default()))),
            settings: settings(),
            pull: pull(),
            job: job(),
            now: 100,
            inspections: 0,
            change: None,
            cancelled: false,
            active: true,
            can_comment: true,
            requeues: 0,
            fail_save_after_writes: None,
            move_head_during_prepare: false,
            fail_inspection: None,
            pause_after_mutation: None,
            prepare_failure: None,
            diagnostics: false,
        }
    }
    fn run(&mut self, run: &mut Publication) -> Result<(), Failure> {
        if self.diagnostics && self.store.diagnostics().unwrap().is_empty() {
            use pr_sniper_lib::storage::diagnostics::{Attempt, Event, Record};
            self.store
                .record_attempt(Record {
                    attempt: Attempt {
                        id: "fixture-review-attempt".into(),
                        operation_id: run.review.operation.id.clone(),
                        work_id: run.review.key.clone(),
                        number: run.review.job.number,
                        head: run.review.job.head_sha.clone(),
                        model: run.review.selection.agent.model.clone(),
                        started_at_ms: None,
                        session_id: None,
                        runtime_version: None,
                    },
                    sequence: None,
                    elapsed_ms: None,
                    event: Event::Started,
                })
                .unwrap();
        }
        publication::execute(self, run)
    }
    fn client(&self, run: &Publication) -> GithubClient<Wire> {
        if !self.diagnostics {
            return GithubClient::new(self.wire.clone());
        }
        let root = self._root.path().to_path_buf();
        let operation_id = run.review.operation.id.clone();
        GithubClient::new(self.wire.clone()).with_publication_diagnostics(Arc::new(move |event| {
            Store::new(root.clone())
                .record_attempt_decision(&operation_id, event)
                .unwrap();
        }))
    }
    fn diagnostic_events(&self) -> Vec<Value> {
        Store::new(self._root.path().into())
            .diagnostics()
            .unwrap()
            .into_iter()
            .filter_map(|record| record.attempt)
            .map(|record| serde_json::to_value(record.event).unwrap())
            .collect()
    }
    fn visible(&self) -> usize {
        self.wire
            .0
            .lock()
            .unwrap()
            .reviews
            .iter()
            .filter(|r| r["state"] == "COMMENTED")
            .count()
    }
    fn writes(&self) -> usize {
        self.wire.0.lock().unwrap().writes.len()
    }
    fn resume(&mut self) -> Publication {
        publication::restore(&self.store).unwrap();
        let run = self.store.load_publications().unwrap().remove(0);
        self.now = run
            .operation
            .next_attempt_at
            .unwrap_or(self.now)
            .max(self.now);
        run
    }
}

impl Environment for Fixture {
    fn diagnostic(&self, run: &Publication, event: pr_sniper_lib::storage::diagnostics::Event) {
        if self.diagnostics {
            self.store
                .record_attempt_decision(&run.review.operation.id, event)
                .unwrap();
        }
    }
    fn paused(&self) -> Result<bool, Failure> {
        self.store
            .load_automation()
            .map(|s| s.paused)
            .map_err(Failure::permanent)
    }
    fn now(&self) -> Result<i64, Failure> {
        Ok(self.now)
    }
    fn save(&mut self, run: &mut Publication) -> Result<(), Failure> {
        if self
            .fail_save_after_writes
            .is_some_and(|count| self.writes() >= count)
        {
            return Err(Failure::permanent("Injected receipt persistence failure."));
        }
        self.store
            .save_publications(std::slice::from_ref(run))
            .map_err(Failure::permanent)
    }
    fn inspect(&mut self, run: &Publication) -> Result<Gate, Failure> {
        self.inspections += 1;
        if self.fail_inspection == Some(self.inspections) {
            return Err(ConnectionError::Timeout.into());
        }
        if let Some((at, change)) = self.change {
            if self.inspections == at {
                self.change = None;
                match change {
                    Change::Head => self.pull.head_sha = "c".repeat(40),
                    Change::Base => self.pull.base_sha = "c".repeat(40),
                    Change::Draft => self.pull.draft = true,
                    Change::Closed => self.pull.state = Lifecycle::Closed,
                    Change::Author => {
                        self.settings.repositories[0].watched_authors[0].id = "99".into()
                    }
                    Change::Disabled => self.settings.repositories[0].enabled = false,
                    Change::Comment => self.settings.repositories[0].assignments[0].comment = false,
                    Change::Gate => self.settings.defaults.automatic_comment_publication = true,
                    Change::Cancel => self.cancelled = true,
                    Change::Scope => self.active = false,
                    Change::Permission => self.can_comment = false,
                    Change::Lens => self.settings.agents[0].prompt = "Another lens.".into(),
                    Change::HeadIneligible => {
                        self.pull.head_sha = "c".repeat(40);
                        self.pull.draft = true;
                    }
                }
            }
        }
        let mut gate = publication::evaluate_gate(
            &self.settings,
            run,
            Some(&self.job),
            &self.pull,
            self.active,
            self.can_comment,
            self.cancelled,
        );
        if let Err(error) = pr_sniper_lib::capacity::publication_gate(&self.store) {
            gate.stop = Some(error);
        }
        Ok(gate)
    }
    fn prepare(&mut self, run: &Publication) -> Result<Batch, Failure> {
        if self.move_head_during_prepare {
            self.pull.head_sha = "c".repeat(40);
            return Err(ConnectionError::RevisionChanged.into());
        }
        if let Some(failure) = self.prepare_failure.take() {
            return Err(failure);
        }
        Batch::prepare(run, &context(self.pull.clone()))
    }
    fn reconcile(&mut self, run: &Publication) -> Result<Option<Receipt>, Failure> {
        self.client(run).reconcile_publication(run)
    }
    fn divergent(&mut self, run: &Publication) -> Result<Option<Receipt>, Failure> {
        self.client(run).divergent_publication(run)
    }
    fn mutate(&mut self, run: &Publication, mutation: Mutation) -> Result<Receipt, WriteFailure> {
        pr_sniper_lib::capacity::publication_gate(&self.store).map_err(|error| WriteFailure {
            failure: Failure::permanent(error),
            uncertain: false,
        })?;
        let gate = self.inspect(run).unwrap();
        if mutation != Mutation::Discard {
            if let Some(reason) = gate.stop {
                return Err(WriteFailure {
                    failure: Failure::permanent(reason),
                    uncertain: false,
                });
            }
        }
        let result = self.client(run).mutate_publication(run, mutation);
        if self.pause_after_mutation == Some(mutation) {
            self.store
                .save_automation(&pr_sniper_lib::capacity::Automation { paused: true })
                .unwrap();
        }
        result
    }
    fn requeue(&mut self, _run: &Publication) -> Result<(), Failure> {
        self.requeues += 1;
        Ok(())
    }
    fn tossed(&mut self, run: &Publication) -> Result<(), Failure> {
        publication::toss_review(&self.store, run, self.now).map_err(Failure::permanent)
    }
}

#[test]
fn pausing_during_a_lost_submit_keeps_the_receipt_and_never_sends_a_replacement() {
    let mut fixture = Fixture::new();
    fixture.diagnostics = true;
    fixture.pause_after_mutation = Some(Mutation::Submit);
    fixture.wire.0.lock().unwrap().fault = Some((Mutation::Submit, Fault::After));
    let mut run = publication();
    assert!(fixture.run(&mut run).is_err());
    assert!(fixture.store.load_automation().unwrap().paused);
    assert_eq!(fixture.visible(), 1);
    assert_eq!(fixture.writes(), 2);
    assert!(run.uncertain);
    assert!(fixture
        .diagnostic_events()
        .iter()
        .any(|event| event["stage"] == "submit"
            && event["uncertain"] == true
            && event["failure"] == "timeout"
            && event["duration_ms"].is_u64()));
    let id = run.id.clone();
    fixture
        .store
        .save_automation(&pr_sniper_lib::capacity::Automation { paused: false })
        .unwrap();
    let mut restored = fixture.resume();
    restored.retry(false, fixture.now).unwrap();
    fixture.run(&mut restored).unwrap();
    assert_eq!(restored.id, id);
    assert_eq!(
        restored.receipts.last().unwrap().state,
        RemoteState::Commented
    );
    assert_eq!(fixture.writes(), 2);
    assert_eq!(fixture.visible(), 1);
    assert!(fixture
        .diagnostic_events()
        .iter()
        .any(|event| event["stage"] == "verify_submitted" && event["ownership"] == "success"));
}

#[test]
fn pause_after_creating_pending_comments_does_not_undo_or_replace_the_remote_batch() {
    let mut fixture = Fixture::new();
    fixture.pause_after_mutation = Some(Mutation::Create);
    let mut run = publication();
    fixture.run(&mut run).unwrap();
    assert_eq!(run.operation.state, OperationState::Interrupted);
    assert_eq!(fixture.writes(), 1);
    assert_eq!(run.receipts.last().unwrap().state, RemoteState::Pending);
    let receipt = run.receipts[0].review_id.clone();
    fixture
        .store
        .save_automation(&pr_sniper_lib::capacity::Automation { paused: false })
        .unwrap();
    run.retry(false, 101).unwrap();
    fixture.now = 101;
    fixture.run(&mut run).unwrap();
    assert_eq!(
        run.operation.pending_review_id.as_deref(),
        Some(receipt.as_str())
    );
    assert_eq!(
        fixture
            .wire
            .0
            .lock()
            .unwrap()
            .writes
            .iter()
            .filter(|(method, path, _)| method == "POST" && !path.ends_with("/events"))
            .count(),
        1
    );
    assert_eq!(run.receipts.last().unwrap().state, RemoteState::Commented);
    assert_eq!(fixture.writes(), 2);
}

fn publication() -> Publication {
    Publication::new(review(), false, true, 100).unwrap()
}

#[test]
fn stages_one_revision_bound_batch_and_submits_comment_with_confirmed_receipts() {
    let mut fixture = Fixture::new();
    let mut run = publication();
    fixture.run(&mut run).unwrap();
    assert_eq!(fixture.visible(), 1);
    assert_eq!(fixture.writes(), 2);
    assert_eq!(
        run.batch.as_ref().unwrap().comments[0].diff_position,
        Some(2)
    );
    assert_eq!(fixture.wire.0.lock().unwrap().comparisons, 0);
    assert_eq!(run.phase, Phase::Published);
    assert_eq!(run.operation.state, OperationState::Completed);
    assert_eq!(run.receipts.last().unwrap().comment_ids, vec!["100"]);
    assert!(run
        .batch
        .as_ref()
        .unwrap()
        .body
        .ends_with(pr_sniper_lib::exit_writes::SIGNATURE));
    assert!(run.retry(false, 200).is_err());
    assert!(fixture.run(&mut run).is_err());
    assert_eq!(fixture.writes(), 2);
}

#[test]
fn frozen_positions_cover_left_context_and_later_hunks_with_independent_remote_coordinates() {
    let patch = "@@ -1,2 +1,2 @@\n same\n-old\n+new\n@@ -9 +9 @@\n-a\n+b";
    for (side, line, position) in [
        ("base", 1, 1),
        ("head", 1, 1),
        ("base", 2, 2),
        ("head", 2, 3),
        ("base", 9, 5),
        ("head", 9, 6),
    ] {
        let fixture = Fixture::new();
        let mut run = publication();
        let comment = &mut new_comments(&mut run)[0];
        comment.side = Some(side.into());
        comment.line = line;
        let mut context = context(pull());
        context.files[0].patch = Some(patch.into());
        run.batch = Some(Batch::prepare(&run, &context).unwrap());
        assert_eq!(
            run.batch.as_ref().unwrap().comments[0].diff_position,
            Some(position)
        );
        let client = GithubClient::new(fixture.wire.clone());
        client
            .mutate_publication(&run, Mutation::Create)
            .unwrap_or_else(|error| panic!("{:?}", error.failure));
        fixture.wire.0.lock().unwrap().comments.get_mut(&1).unwrap()[0]["position"] =
            json!(position);
        assert_eq!(
            client.reconcile_publication(&run).unwrap().unwrap().state,
            RemoteState::Pending
        );
        assert_eq!(fixture.wire.0.lock().unwrap().comparisons, 0);
    }
}

#[test]
fn legacy_batches_map_frozen_revisions_without_replacing_the_batch_or_resetting_state() {
    let mut fixture = Fixture::new();
    fixture.pause_after_mutation = Some(Mutation::Create);
    let mut run = publication();
    fixture.run(&mut run).unwrap();
    let mut legacy = serde_json::to_value(&run).unwrap();
    legacy["batch"]["comments"][0]
        .as_object_mut()
        .unwrap()
        .remove("diff_position");
    run = serde_json::from_value(legacy).unwrap();
    fixture
        .store
        .save_publications(std::slice::from_ref(&run))
        .unwrap();
    fixture
        .store
        .save_automation(&pr_sniper_lib::capacity::Automation { paused: false })
        .unwrap();
    run = fixture.resume();
    run.retry(false, fixture.now).unwrap();
    fixture.run(&mut run).unwrap();
    assert_eq!(run.phase, Phase::Published);
    assert_eq!(fixture.writes(), 2);
    assert!(fixture.wire.0.lock().unwrap().comparisons > 0);
    assert_eq!(run.batch.as_ref().unwrap().comments[0].diff_position, None);
}

#[test]
fn unavailable_legacy_position_evidence_fails_closed_without_submission() {
    for files in [
        json!([]),
        json!([{"filename":"source.rs"}]),
        json!([{"filename":"source.rs","patch":"@@ -1,2 +1,2 @@\n-old\n+new"}]),
    ] {
        let mut fixture = Fixture::new();
        fixture.pause_after_mutation = Some(Mutation::Create);
        let mut run = publication();
        fixture.run(&mut run).unwrap();
        run.batch.as_mut().unwrap().comments[0].diff_position = None;
        fixture.wire.0.lock().unwrap().comparison_files = Some(files);
        let error = GithubClient::new(fixture.wire.clone())
            .reconcile_publication(&run)
            .unwrap_err();
        assert!(error.message.contains("verify_pending"));
        assert!(error.message.contains("diff"));
        assert_eq!(fixture.writes(), 1);
        assert_eq!(fixture.visible(), 0);
    }
}

#[test]
fn submitted_comments_keep_line_and_side_verification_without_a_position() {
    let mut fixture = Fixture::new();
    let mut run = publication();
    fixture.run(&mut run).unwrap();
    let client = GithubClient::new(fixture.wire.clone());
    {
        let mut server = fixture.wire.0.lock().unwrap();
        server.comments.get_mut(&1).unwrap()[0]["position"] = Value::Null;
    }
    assert_eq!(
        client.reconcile_publication(&run).unwrap().unwrap().state,
        RemoteState::Commented
    );
    for (field, value) in [
        ("side", json!("LEFT")),
        ("original_line", json!(2)),
        ("line", Value::Null),
    ] {
        let saved = fixture.wire.0.lock().unwrap().comments[&1][0].clone();
        {
            let mut server = fixture.wire.0.lock().unwrap();
            let comment = &mut server.comments.get_mut(&1).unwrap()[0];
            comment[field] = value;
            if field == "line" {
                comment["original_line"] = Value::Null;
            }
        }
        let error = client.reconcile_publication(&run).unwrap_err();
        assert!(error.message.contains("verify_submitted"));
        fixture.wire.0.lock().unwrap().comments.get_mut(&1).unwrap()[0] = saved;
    }
    fixture.wire.0.lock().unwrap().comments.get_mut(&1).unwrap()[0]["original_line"] = Value::Null;
    assert!(
        client.reconcile_publication(&run).is_ok(),
        "submitted line fallback"
    );
    assert_eq!(fixture.writes(), 2);
}

#[test]
fn pending_comment_tampering_is_rejected_before_submission() {
    for field in [
        "body",
        "path",
        "original_commit_id",
        "author",
        "review_id",
        "extra_count",
        "missing_count",
        "position",
        "missing_position",
        "side",
        "line",
        "original_line",
        "start_line",
        "duplicate_id",
    ] {
        let mut fixture = Fixture::new();
        fixture.pause_after_mutation = Some(Mutation::Create);
        let mut run = publication();
        if field == "duplicate_id" {
            let mut other = new_comments(&mut run)[0].clone();
            other.body = "Another defect.".into();
            new_comments(&mut run).push(other);
        }
        fixture.run(&mut run).unwrap();
        {
            let mut server = fixture.wire.0.lock().unwrap();
            let comments = server.comments.get_mut(&1).unwrap();
            assert!(comments[0]["line"].is_null());
            assert!(comments[0]["side"].is_null());
            assert_eq!(comments[0]["position"], 2);
            match field {
                "body" | "path" | "original_commit_id" => comments[0][field] = json!("tampered"),
                "author" => comments[0]["user"]["id"] = json!(99),
                "review_id" => comments[0]["pull_request_review_id"] = json!(99),
                "extra_count" => comments.push(comments[0].clone()),
                "missing_count" => comments.clear(),
                "position" => comments[0]["position"] = json!(1),
                "missing_position" => comments[0]["position"] = Value::Null,
                "side" => comments[0]["side"] = json!("LEFT"),
                "line" | "original_line" | "start_line" => comments[0][field] = json!(2),
                "duplicate_id" => comments[1]["id"] = comments[0]["id"].clone(),
                _ => unreachable!(),
            }
        }
        fixture
            .store
            .save_automation(&pr_sniper_lib::capacity::Automation { paused: false })
            .unwrap();
        run = fixture.resume();
        run.retry(false, fixture.now).unwrap();
        // A diverged owned pending batch is removed, never submitted or replaced.
        fixture.run(&mut run).unwrap();
        assert_eq!(run.phase, Phase::Discarded, "{field}");
        assert_eq!(fixture.visible(), 0, "{field}");
        assert!(fixture.wire.0.lock().unwrap().reviews.is_empty(), "{field}");
        assert_eq!(fixture.writes(), 2, "{field}");
        assert_eq!(fixture.store.load_publications().unwrap()[0].error, None);
    }
}

#[test]
fn every_before_after_mutation_seam_revalidates_policy_revision_and_lifecycle() {
    for change in [
        Change::Head,
        Change::Base,
        Change::Draft,
        Change::Closed,
        Change::Author,
        Change::Disabled,
        Change::Comment,
        Change::Cancel,
        Change::Scope,
        Change::Permission,
        Change::HeadIneligible,
    ] {
        for seam in 1..=7 {
            let mut fixture = Fixture::new();
            fixture.change = Some((seam, change));
            let mut run = publication();
            let _ = fixture.run(&mut run);
            assert!(
                fixture.change.is_none(),
                "unexercised seam {seam}: {change:?}"
            );
            assert_eq!(
                fixture.visible(),
                usize::from(seam == 7),
                "seam {seam}: {change:?}"
            );
            if seam == 7 {
                assert_eq!(run.phase, Phase::StaleAfterPublication);
            } else {
                assert!(
                    !fixture
                        .wire
                        .0
                        .lock()
                        .unwrap()
                        .reviews
                        .iter()
                        .any(|r| r["state"] == "PENDING"),
                    "pending output not discarded at seam {seam}: {change:?}"
                );
            }
            if matches!(change, Change::Head) {
                assert!(fixture.requeues > 0);
            } else {
                assert_eq!(
                    fixture.requeues, 0,
                    "ineligible work requeued at seam {seam}: {change:?}"
                );
            }
        }
    }
}

#[test]
fn retired_publication_defaults_never_override_actual_assignment_permission() {
    for seam in 1..=7 {
        let mut fixture = Fixture::new();
        fixture.change = Some((seam, Change::Gate));
        let mut run = publication();
        fixture.run(&mut run).unwrap();
        assert!(fixture.change.is_none());
        assert_eq!(fixture.visible(), 1);
        assert_eq!(run.phase, Phase::Published);
    }
    let mut fixture = Fixture::new();
    fixture.settings.defaults.automatic_comment_publication = true;
    fixture.settings.repositories[0].assignments[0].comment = false;
    let mut run = publication();
    fixture.run(&mut run).unwrap();
    assert_eq!(fixture.writes(), 0);
    assert_eq!(fixture.visible(), 0);
}

#[test]
fn lost_create_and_submit_responses_reconcile_without_duplicate_batches() {
    for mutation in [Mutation::Create, Mutation::Submit] {
        let mut fixture = Fixture::new();
        fixture.wire.0.lock().unwrap().fault = Some((mutation, Fault::After));
        let mut run = publication();
        assert!(fixture.run(&mut run).is_err());
        assert!(run.uncertain);
        let mut restored = fixture.resume();
        fixture.run(&mut restored).unwrap();
        assert_eq!(fixture.visible(), 1);
        assert_eq!(fixture.writes(), 2);
        assert_eq!(restored.operation.attempt_count, 2);
        assert_eq!(restored.operation.retry_deadline, 1000);
    }
}

#[test]
fn a_refused_create_whose_renewal_failed_offline_is_created_on_retry() {
    let mut fixture = Fixture::new();
    fixture.wire.0.lock().unwrap().fault = Some((Mutation::Create, Fault::Refused));
    let mut run = publication();
    assert!(fixture.run(&mut run).is_err());
    assert!(!run.uncertain, "a 401 proves nothing was written");
    assert_eq!(fixture.visible(), 0);
    let mut restored = fixture.resume();
    fixture.now = restored.operation.next_attempt_at.unwrap_or(fixture.now);
    fixture.run(&mut restored).unwrap();
    assert_eq!(restored.phase, Phase::Published);
    assert_eq!(fixture.visible(), 1);
    // Refused Create, then Create and Submit once back online.
    assert_eq!(fixture.writes(), 3);
}

#[test]
fn missing_uncertain_create_never_reposts_even_with_manual_new_budget() {
    let mut fixture = Fixture::new();
    fixture.wire.0.lock().unwrap().fault = Some((Mutation::Create, Fault::Before));
    let mut run = publication();
    assert!(fixture.run(&mut run).is_err());
    for _ in 0..3 {
        run = fixture.resume();
        assert!(fixture.run(&mut run).is_err());
    }
    assert_eq!(run.operation.state, OperationState::ManualRetry);
    assert_eq!(fixture.writes(), 1);
    let id = run.id.clone();
    run.retry(false, 1200).unwrap();
    fixture.now = 1200;
    assert!(fixture.run(&mut run).is_err());
    assert_eq!(run.id, id);
    assert_eq!(run.history.len(), 1);
    assert_eq!(fixture.writes(), 1);
}

#[test]
fn crash_after_server_acceptance_before_receipt_persistence_preserves_intent() {
    for submit in [false, true] {
        let mut fixture = Fixture::new();
        let mut run = publication();
        fixture.fail_save_after_writes = Some(if submit { 2 } else { 1 });
        assert!(fixture.run(&mut run).is_err());
        fixture.fail_save_after_writes = None;
        let mut restored = fixture.resume();
        assert!(restored.uncertain);
        fixture.run(&mut restored).unwrap();
        assert_eq!(fixture.visible(), 1);
        assert_eq!(fixture.writes(), 2);
    }
}

#[test]
fn uncertain_discard_is_reconciled_and_cannot_resurrect_a_batch() {
    let mut fixture = Fixture::new();
    fixture.change = Some((4, Change::Head));
    fixture.wire.0.lock().unwrap().fault = Some((Mutation::Discard, Fault::After));
    let mut run = publication();
    assert!(fixture.run(&mut run).is_err());
    let mut restored = fixture.resume();
    fixture.run(&mut restored).unwrap();
    assert_eq!(restored.phase, Phase::Stale);
    assert_eq!(fixture.visible(), 0);
    assert_eq!(fixture.writes(), 2);
    assert_eq!(
        restored.receipts.last().unwrap().state,
        RemoteState::Deleted
    );
}

#[test]
fn a_rejected_review_payload_tosses_the_review_not_the_publication() {
    let mut fixture = Fixture::new();
    fixture.wire.0.lock().unwrap().fault = Some((Mutation::Create, Fault::Reject));
    let mut run = publication();
    fixture.run(&mut run).unwrap();
    assert!(run.tossed());
    assert_eq!(run.phase, Phase::Discarded);
    assert_eq!(run.operation.state, OperationState::Completed);
    assert_eq!(run.operation.failure, Some(OperationFailure::Tossed));
    assert!(!run.uncertain);
    assert_eq!(run.error, None, "no provider detail kept");
    assert_eq!(fixture.visible(), 0);
    // Never the same batch again; a fresh review of the current state is queued.
    assert!(run.retry(false, 200).is_err());
    assert_eq!(fixture.store.load_reviews().unwrap().len(), 1);
    // A rejected submit of an existing pending review stays a permanent publication failure.
    let mut fixture = Fixture::new();
    fixture.wire.0.lock().unwrap().fault = Some((Mutation::Submit, Fault::Reject));
    let mut run = publication();
    fixture.run(&mut run).unwrap_err();
    assert_eq!(run.operation.failure, Some(OperationFailure::Permanent));
    assert!(!run.tossed());
    assert!(!run.error.unwrap().contains("private provider detail"));
    assert!(fixture.store.load_reviews().unwrap().is_empty());
}

#[test]
fn a_transient_preparation_failure_still_retries_the_same_publication() {
    let mut fixture = Fixture::new();
    fixture.prepare_failure = Some(ConnectionError::Timeout.into());
    let mut run = publication();
    fixture.run(&mut run).unwrap_err();
    assert!(!run.tossed());
    assert_eq!(run.phase, Phase::Preparing);
    assert!(run.operation.failure.as_ref().unwrap().transient());
    assert!(!run.operation.parked());
    assert!(fixture.store.load_reviews().unwrap().is_empty(), "no toss");
    fixture.now = run.operation.next_attempt_at.unwrap();
    fixture.run(&mut run).unwrap();
    assert_eq!(run.phase, Phase::Published);
}

#[test]
fn confirmed_submission_can_retry_only_its_failed_post_publication_verification() {
    let mut fixture = Fixture::new();
    fixture.fail_inspection = Some(7);
    let mut run = publication();
    fixture.run(&mut run).unwrap_err();
    assert_eq!(run.receipts.last().unwrap().state, RemoteState::Commented);
    assert_eq!(run.phase, Phase::Published);
    assert_ne!(run.operation.state, OperationState::Completed);
    run.retry(false, 2000).unwrap();
    fixture.now = 2000;
    fixture.run(&mut run).unwrap();
    assert_eq!(run.operation.state, OperationState::Completed);
    assert_eq!(fixture.visible(), 1);
    assert_eq!(fixture.writes(), 2);
}

#[test]
fn crash_after_durable_intent_before_request_remains_honestly_unresolved() {
    let mut fixture = Fixture::new();
    let mut run = publication();
    run.batch = Some(Batch::prepare(&run, &context(pull())).unwrap());
    run.operation.begin_attempt(100).unwrap();
    run.mutation = Some(Mutation::Create);
    run.operation.attempted_mutation = Some("\"create\"".into());
    run.uncertain = true;
    fixture
        .store
        .save_publications(std::slice::from_ref(&run))
        .unwrap();
    run = fixture.resume();
    fixture.run(&mut run).unwrap_err();
    assert_eq!(run.phase, Phase::Unresolved);
    assert_eq!(fixture.writes(), 0);
    assert_eq!(fixture.visible(), 0);
}

#[test]
fn head_movement_during_context_preparation_queues_only_an_eligible_new_head() {
    let mut fixture = Fixture::new();
    fixture.move_head_during_prepare = true;
    let mut run = publication();
    fixture.run(&mut run).unwrap();
    assert_eq!(run.phase, Phase::Stale);
    assert_eq!(fixture.requeues, 1);
    assert_eq!(fixture.writes(), 0);
}

#[test]
fn legacy_results_need_current_evidence_but_forks_need_no_revision_consent() {
    let mut old = review();
    old.result.as_mut().unwrap().reviewed_base_sha = None;
    assert!(Publication::new(old, false, true, 100).is_err());
    assert!(Publication::new(review(), false, false, 100).is_err());
    let mut fixture = Fixture::new();
    fixture.pull.head_repository_id = Some("99".into());
    let mut run = publication();
    run.review.trust_confirmed = false;
    fixture.run(&mut run).unwrap();
    assert!(fixture.writes() > 0);
    assert_eq!(run.phase, Phase::Published);
}

#[test]
fn remote_batch_tampering_or_foreign_pending_review_never_gets_submitted() {
    for tamper in ["body", "comment", "commit", "account", "foreign"] {
        let mut fixture = Fixture::new();
        fixture.wire.0.lock().unwrap().fault = Some((Mutation::Create, Fault::After));
        let mut run = publication();
        fixture.run(&mut run).unwrap_err();
        {
            let mut server = fixture.wire.0.lock().unwrap();
            match tamper {
                "body" => server.reviews[0]["body"] = json!("Different body"),
                "comment" => {
                    server.comments.get_mut(&1).unwrap()[0]["body"] = json!("Human added content")
                }
                "commit" => server.reviews[0]["commit_id"] = json!("c".repeat(40)),
                "account" => server.reviews[0]["user"]["id"] = json!(99),
                "foreign" => server.reviews[0]["body"] = json!("Human pending review"),
                _ => unreachable!(),
            }
        }
        run = fixture.resume();
        if tamper == "comment" {
            fixture.run(&mut run).unwrap();
            assert_eq!(run.phase, Phase::Discarded);
            assert_eq!(fixture.writes(), 2);
        } else {
            assert!(fixture.run(&mut run).is_err());
            assert_eq!(fixture.writes(), 1);
        }
        assert_eq!(fixture.visible(), 0);
    }
}

#[test]
fn publication_exports_verified_ownership_exact_mismatches_and_typed_recovery() {
    for (tamper, field, ownership) in [
        ("comment", "body", "success"),
        ("position", "position", "success"),
        ("body", "body", "failed"),
        ("account", "author", "failed"),
        ("commit", "commit", "failed"),
    ] {
        let mut fixture = Fixture::new();
        fixture.diagnostics = true;
        fixture.pause_after_mutation = Some(Mutation::Create);
        let mut run = publication();
        fixture.run(&mut run).unwrap();
        {
            let mut server = fixture.wire.0.lock().unwrap();
            match tamper {
                "comment" => {
                    server.comments.get_mut(&1).unwrap()[0]["body"] =
                        json!("PRIVATE_COMMENT ghp_secret")
                }
                "position" => server.comments.get_mut(&1).unwrap()[0]["position"] = json!(999),
                "body" => server.reviews[0]["body"] = json!("PRIVATE_BODY"),
                "account" => server.reviews[0]["user"]["id"] = json!(99),
                "commit" => server.reviews[0]["commit_id"] = json!("c".repeat(40)),
                _ => unreachable!(),
            }
        }
        let _ = fixture.client(&run).reconcile_publication(&run);
        let events = fixture.diagnostic_events();
        assert!(events
            .iter()
            .any(|e| e["stage"] == "create" && e["ownership"] == "success"));
        assert!(
            events
                .iter()
                .any(|e| e["mismatch"] == field && e["ownership"] == ownership),
            "{events:?}"
        );
        let export = serde_json::to_string(&fixture.store.diagnostics().unwrap()).unwrap();
        for private in [
            "PRIVATE_COMMENT",
            "PRIVATE_BODY",
            "ghp_secret",
            "A defect.",
            "Review correctness.",
        ] {
            assert!(!export.contains(private));
        }
        assert_eq!(fixture.writes(), 1);
    }
}

#[test]
fn publication_provider_rate_limit_exports_typed_wait_then_confirmed_submit() {
    let mut fixture = Fixture::new();
    fixture.diagnostics = true;
    fixture.wire.0.lock().unwrap().fault = Some((Mutation::Create, Fault::RateLimit));
    let mut run = publication();
    assert!(fixture.run(&mut run).unwrap_err().rate_limited());
    let events = fixture.diagnostic_events();
    assert!(events.iter().any(|event| event["stage"] == "create"
        && event["uncertain"] == false
        && event["failure"] == "rate_limited"));
    assert!(
        events
            .iter()
            .any(|e| e["kind"] == "publication_provider_error"
                && e["error"]["rate_limited_after"] == 17),
        "{events:?}"
    );
    assert!(events.iter().any(|e| e["kind"] == "publication_retry"
        && e["decision"] == "scheduled"
        && e["failure"].is_null()
        && e["attempt_count"] == 0
        && e["next_attempt_at"] == 117));
    run = fixture.resume();
    fixture.run(&mut run).unwrap();
    let events = fixture.diagnostic_events();
    assert!(events
        .iter()
        .any(|e| e["stage"] == "verify_pending" && e["ownership"] == "success"));
    assert!(events
        .iter()
        .any(|e| e["stage"] == "submit" && e["ownership"] == "success"));
    assert_eq!(run.phase, Phase::Published);
    assert!(!serde_json::to_string(&events)
        .unwrap()
        .contains("private provider detail"));
}

#[test]
fn provider_reviews_and_comment_receipts_exhaust_all_pages() {
    let mut fixture = Fixture::new();
    fixture
        .wire
        .0
        .lock()
        .unwrap()
        .reviews
        .extend((1000..1101).map(
        |id| json!({"id":id,"user":{"id":33},"body":"Someone else's review","state":"COMMENTED"}),
    ));
    let mut run = publication();
    let first = new_comments(&mut run)[0].clone();
    *new_comments(&mut run) = (0..101)
        .map(|index| {
            let mut comment = first.clone();
            comment.body = format!("Comment {index}.");
            comment
        })
        .collect();
    fixture.run(&mut run).unwrap();
    assert_eq!(fixture.visible(), 102);
    assert_eq!(run.receipts.last().unwrap().comment_ids.len(), 101);
    assert_eq!(fixture.writes(), 2);
}

#[test]
fn deadlines_rate_limits_and_retry_identity_survive_restart() {
    let mut fixture = Fixture::new();
    fixture.wire.0.lock().unwrap().fault = Some((Mutation::Create, Fault::RateLimit));
    let mut run = publication();
    fixture.run(&mut run).unwrap_err();
    let id = run.operation.id.clone();
    assert!(!run.uncertain);
    // A rate limit is a wait: no attempt spent, no failure recorded.
    assert_eq!(run.operation.next_attempt_at, Some(117));
    assert_eq!(run.operation.state, OperationState::Queued);
    assert_eq!(run.operation.attempt_count, 0);
    assert_eq!(run.operation.failure, None);
    run = fixture.resume();
    fixture.run(&mut run).unwrap();
    assert_eq!(run.operation.id, id);
    assert_eq!(run.operation.attempt_count, 1);
    assert_eq!(fixture.visible(), 1);

    let mut expired = publication();
    fixture.now = expired.operation.retry_deadline;
    assert!(fixture.run(&mut expired).is_err());
    assert_eq!(expired.operation.state, OperationState::ManualRetry);
    assert_eq!(expired.operation.attempt_count, 0);
    assert_eq!(fixture.writes(), 3);
}

#[test]
fn another_local_review_attempt_cannot_duplicate_or_bypass_uncertain_publication() {
    let original = publication();
    let mut newer_review = original.review.clone();
    newer_review.operation.id = "explicit-rereview".into();
    assert!(original.conflicts_with(&newer_review));
    let mut run = original.clone();
    run.operation.state = OperationState::Failed;
    assert!(!run.conflicts_with(&newer_review));
    run.uncertain = true;
    assert!(run.conflicts_with(&newer_review));
    run.uncertain = false;
    for state in [
        RemoteState::Pending,
        RemoteState::Commented,
        RemoteState::Deleted,
    ] {
        run.receipts = vec![Receipt {
            review_id: "42".into(),
            state: state.clone(),
            comment_ids: vec![],
        }];
        assert_eq!(
            run.conflicts_with(&newer_review),
            state != RemoteState::Deleted
        );
    }
    newer_review.key.push_str("new-head");
    assert!(!original.conflicts_with(&newer_review));
}

#[test]
fn reviewer_only_eligibility_and_binding_loss_stop_publication_without_requeue() {
    for change in ["reviewer", "account", "repository", "prompt", "scope"] {
        let mut fixture = Fixture::new();
        fixture.settings.repositories[0].watched_authors[0].id = "99".into();
        fixture.job.trigger_policy = "[[\"99\"],true]".into();
        fixture.job.watched_author = false;
        fixture.job.requested_reviewer = true;
        fixture.pull.requested_reviewers = vec![pr_sniper_lib::github::Identity {
            id: "22".into(),
            login: "owner".into(),
        }];
        let mut review = review();
        review.job = fixture.job.clone();
        review.key = pr_sniper_lib::review::key(&review.job, "assignment");
        review.selection = Selection::resolve(&fixture.settings, &review.job, "assignment")
            .unwrap()
            .into();
        let mut run = Publication::new(review, false, true, 100).unwrap();
        assert!(fixture.inspect(&run).unwrap().stop.is_none());
        match change {
            "reviewer" => fixture.pull.requested_reviewers.clear(),
            "account" => fixture.settings.repositories[0].provider_account_id = Some("33".into()),
            "repository" => {
                fixture.settings.repositories[0].provider_repository_id = Some("999".into())
            }
            "prompt" => fixture.settings.agents[0].prompt = "Different lens.".into(),
            "scope" => fixture.active = false,
            _ => unreachable!(),
        }
        fixture.run(&mut run).unwrap();
        assert_eq!(fixture.writes(), 0, "{change}");
        assert_eq!(fixture.requeues, 0, "{change}");
        let expected = if change == "prompt" {
            Phase::Discarded
        } else {
            Phase::Stopped
        };
        assert_eq!(run.phase, expected, "{change}");
    }
}

fn unpause(fixture: &Fixture) {
    fixture
        .store
        .save_automation(&pr_sniper_lib::capacity::Automation { paused: false })
        .unwrap();
}

#[test]
fn a_pending_batch_whose_comments_differ_is_deleted_and_never_replaced() {
    let mut fixture = Fixture::new();
    fixture.pause_after_mutation = Some(Mutation::Create);
    let mut run = publication();
    fixture.run(&mut run).unwrap();
    // The remote pending review lost its inline comments.
    fixture.wire.0.lock().unwrap().comments.clear();
    unpause(&fixture);
    run.retry(false, 101).unwrap();
    fixture.now = 101;
    fixture.run(&mut run).unwrap();
    assert_eq!(run.phase, Phase::Discarded);
    assert_eq!(run.operation.state, OperationState::Completed);
    assert_eq!(run.error, None);
    assert_eq!(run.receipts.last().unwrap().state, RemoteState::Deleted);
    assert!(fixture.wire.0.lock().unwrap().reviews.is_empty());
    assert_eq!(
        fixture.writes(),
        2,
        "one create, one delete, no replacement"
    );
    assert!(!run.reserves_revision());
    assert!(run.retry(true, 102).is_err());
}

#[test]
fn a_submitted_review_with_edited_comments_is_kept_as_the_receipt_and_never_touched() {
    let mut fixture = Fixture::new();
    fixture.wire.0.lock().unwrap().fault = Some((Mutation::Submit, Fault::After));
    let mut run = publication();
    assert!(fixture.run(&mut run).is_err());
    assert!(run.uncertain);
    for comments in fixture.wire.0.lock().unwrap().comments.values_mut() {
        comments[0]["body"] = json!("edited by someone");
    }
    let writes = fixture.writes();
    let mut restored = fixture.resume();
    restored.retry(false, fixture.now).unwrap();
    fixture.run(&mut restored).unwrap();
    assert_eq!(restored.phase, Phase::Published);
    assert_eq!(restored.operation.state, OperationState::Completed);
    assert!(!restored.uncertain);
    assert_eq!(fixture.writes(), writes);
    assert_eq!(fixture.visible(), 1);
}

#[test]
fn a_changed_lens_discards_the_unpublished_batch_without_a_new_review() {
    let mut fixture = Fixture::new();
    fixture.change = Some((1, Change::Lens));
    let mut run = publication();
    fixture.run(&mut run).unwrap();
    assert_eq!(run.phase, Phase::Discarded);
    assert_eq!(run.operation.state, OperationState::Completed);
    assert_eq!(run.error, None);
    assert_eq!(fixture.writes(), 0);
    assert!(run.retry(true, 101).is_err());
}

#[test]
fn a_withdrawn_pending_batch_is_discarded_and_leaves_no_failure() {
    let mut fixture = Fixture::new();
    fixture.pause_after_mutation = Some(Mutation::Create);
    let mut run = publication();
    fixture.run(&mut run).unwrap();
    unpause(&fixture);
    fixture.cancelled = true;
    run.retry(false, 101).unwrap();
    fixture.now = 101;
    fixture.run(&mut run).unwrap();
    assert_eq!(run.phase, Phase::Discarded);
    assert_eq!(run.error, None);
    assert!(fixture.wire.0.lock().unwrap().reviews.is_empty());
}

#[test]
fn restart_reobserves_legacy_parked_publications_once_and_leaves_the_rest() {
    let fixture = Fixture::new();
    let parked = |failure, phase, receipt: Option<RemoteState>, resume_at| {
        let mut run = publication();
        run.operation.state = if matches!(failure, OperationFailure::Permanent) {
            OperationState::Failed
        } else {
            OperationState::ManualRetry
        };
        run.operation.failure = Some(failure);
        run.operation.attempt_count = 3;
        run.operation.resume_at = resume_at;
        run.phase = phase;
        run.error = Some("parked".into());
        if let Some(state) = receipt {
            run.receipts.push(Receipt {
                review_id: "1".into(),
                state,
                comment_ids: vec![],
            });
        }
        run
    };
    let permanent = parked(
        OperationFailure::Permanent,
        Phase::Pending,
        Some(RemoteState::Pending),
        None,
    );
    let rejected = parked(OperationFailure::Permanent, Phase::Preparing, None, None);
    let legacy_transient = parked(OperationFailure::Network, Phase::Preparing, None, None);
    let scheduled = parked(
        OperationFailure::Network,
        Phase::Preparing,
        None,
        Some(9_999),
    );
    let credentials = parked(OperationFailure::Credentials, Phase::Preparing, None, None);
    let ids = [
        permanent.id.clone(),
        rejected.id.clone(),
        legacy_transient.id.clone(),
        scheduled.id.clone(),
        credentials.id.clone(),
    ];
    fixture
        .store
        .save_publications(&[
            permanent,
            rejected,
            legacy_transient,
            scheduled,
            credentials,
        ])
        .unwrap();
    publication::restore_at(&fixture.store, 500).unwrap();
    let saved = fixture.store.load_publications().unwrap();
    let get = |id: &String| saved.iter().find(|p| &p.id == id).unwrap();
    for id in [&ids[0], &ids[2]] {
        let run = get(id);
        assert_eq!(run.operation.state, OperationState::Queued, "{id}");
        assert_eq!(run.operation.attempt_count, 0);
        assert_eq!(run.operation.next_attempt_at, Some(500));
        assert_eq!(run.error, None);
    }
    for id in [&ids[1], &ids[3], &ids[4]] {
        assert!(get(id).operation.parked(), "{id}");
        assert!(get(id).error.is_some());
    }
}

fn exit_publication(comments: Vec<pr_sniper_lib::exits::NewComment>) -> Publication {
    exit_publication_with_body(comments, None)
}

fn exit_publication_with_body(
    comments: Vec<pr_sniper_lib::exits::NewComment>,
    body: Option<&str>,
) -> Publication {
    let mut review = review();
    let output = &mut review.result.as_mut().unwrap().output;
    output.exit = Some(pr_sniper_lib::exits::ExitOutcome::Comments {
        new_comments: comments,
        body: body.map(String::from),
        reply_comments: vec![],
        resolve_own_threads: vec![],
    });
    Publication::new(review, false, true, 100).unwrap()
}

fn comment(path: &str, line: u64, side: Option<&str>) -> pr_sniper_lib::exits::NewComment {
    pr_sniper_lib::exits::NewComment {
        path: path.into(),
        line,
        side: side.map(String::from),
        body: format!("Comment on {path}:{line}."),
    }
}

#[test]
fn an_exit_batch_maps_lines_to_diff_positions_and_publishes_through_the_normal_pipeline() {
    let mut fixture = Fixture::new();
    let run = exit_publication(vec![
        comment("source.rs", 1, None),
        comment("source.rs", 1, Some("base")),
    ]);
    let batch = Batch::prepare(&run, &context(pull())).unwrap();
    assert_eq!(batch.comments.len(), 2);
    assert_eq!(batch.comments[0].side, "RIGHT");
    assert_eq!(batch.comments[1].side, "LEFT");
    assert_eq!(batch.comments[0].diff_position, Some(2));
    assert_eq!(batch.comments[1].diff_position, Some(1));
    assert!(batch.unmappable.is_empty());
    assert!(batch.comments[0].body.contains("pr-sniper:comment:"));
    assert_ne!(batch.comments[0].body, batch.comments[1].body);
    let mut run = exit_publication(vec![comment("source.rs", 1, None)]);
    fixture.run(&mut run).unwrap();
    assert_eq!(run.phase, Phase::Published);
    assert_eq!(fixture.visible(), 1);
    assert_eq!(fixture.writes(), 2);
    assert_eq!(run.receipts.last().unwrap().comment_ids.len(), 1);
}

#[test]
fn an_unmappable_exit_line_tosses_the_whole_batch_and_writes_nothing() {
    let mut fixture = Fixture::new();
    let mut run = exit_publication(vec![
        comment("source.rs", 1, None),
        comment("source.rs", 99, None),
    ]);
    let error = Batch::prepare(&run, &context(pull())).unwrap_err();
    assert_eq!(
        error.kind,
        OperationFailure::Tossed,
        "typed content failure"
    );
    fixture.run(&mut run).unwrap();
    assert!(run.tossed());
    assert_eq!(run.batch, None);
    assert_eq!(fixture.writes(), 0);
    assert_eq!(fixture.visible(), 0);
    assert_eq!(
        fixture.store.load_reviews().unwrap().len(),
        1,
        "review re-queued"
    );
    for bad in [
        comment("missing.rs", 1, None),
        comment("source.rs", 2, Some("base")),
    ] {
        let run = exit_publication(vec![bad]);
        assert!(Batch::prepare(&run, &context(pull())).is_err());
    }
}

#[test]
fn exits_without_new_comments_or_with_a_stale_diff_never_build_a_batch() {
    let run = exit_publication(vec![]);
    assert!(Batch::prepare(&run, &context(pull())).is_err());
    let mut run = exit_publication(vec![comment("source.rs", 1, None)]);
    run.review.result.as_mut().unwrap().reviewed_base_sha = Some("c".repeat(40));
    assert!(Batch::prepare(&run, &context(pull())).is_err());
    let mut run = exit_publication(vec![comment("source.rs", 1, None)]);
    run.review.result.as_mut().unwrap().output.exit =
        Some(pr_sniper_lib::exits::ExitOutcome::ReadyForHuman {
            summary: "s".into(),
        });
    assert!(Batch::prepare(&run, &context(pull())).is_err());
}

#[test]
fn only_exits_with_new_comments_publish() {
    let mut legacy = review().result.unwrap();
    legacy.output.exit = None;
    assert!(!publication::writes_comments(&legacy));
    let with = exit_publication(vec![comment("source.rs", 1, None)]);
    assert!(publication::writes_comments(
        with.review.result.as_ref().unwrap()
    ));
    let without = exit_publication(vec![]);
    assert!(!publication::writes_comments(
        without.review.result.as_ref().unwrap()
    ));
    let mut ready = review().result.unwrap();
    ready.output.exit = Some(pr_sniper_lib::exits::ExitOutcome::ReadyForHuman {
        summary: "s".into(),
    });
    assert!(!publication::writes_comments(&ready));
}

fn posted_review(fixture: &Fixture) -> (Value, Vec<Value>) {
    let server = fixture.wire.0.lock().unwrap();
    let review = server.reviews[0].clone();
    let id = review["id"].as_u64().unwrap();
    (review, server.comments[&id].clone())
}

#[test]
fn a_body_only_exit_is_status_chatter_and_never_publishes() {
    let run = exit_publication_with_body(vec![], Some("Neither finding is fixed. CI is green."));
    assert!(!publication::writes_comments(
        run.review.result.as_ref().unwrap()
    ));
    assert!(Batch::prepare(&run, &context(pull())).is_err());
}

#[test]
fn inline_comments_post_with_a_marker_only_body_and_no_status_chatter() {
    let mut fixture = Fixture::new();
    let mut run = exit_publication_with_body(
        vec![comment("source.rs", 1, None)],
        Some("Two issues are still open. validate-native was still running."),
    );
    fixture.run(&mut run).unwrap();
    assert_eq!(run.phase, Phase::Published);
    assert_eq!(fixture.wire.0.lock().unwrap().reviews.len(), 1);
    let (review, comments) = posted_review(&fixture);
    assert_eq!(
        review["body"].as_str().unwrap(),
        format!("{}\n\n\u{1F52B} PR Sniper automated review", run.marker()),
        "reconcile finds the review by its marker; nothing else is said"
    );
    assert_eq!(comments.len(), 1);
    assert_eq!(run.receipts.last().unwrap().comment_ids.len(), 1);
}

#[test]
fn content_tosses_count_on_the_pr_and_park_after_three() {
    let mut fixture = Fixture::new();
    let run = exit_publication(vec![comment("CHANGELOG.md", 151, None)]);
    let binding = pr_sniper_lib::retention::Binding::job(&run.review.job);
    let mut states = pr_sniper_lib::pr_state::PrStates::default();
    states.observe(
        &binding,
        pr_sniper_lib::pr_state::Observation {
            iteration_id: "i",
            new_iteration: true,
            snapshot: None,
            already_reviewed: false,
            now: 1,
        },
    );
    fixture.store.save_pr_states(&states).unwrap();
    for (attempt, requeued) in [(1, true), (2, true), (3, false)] {
        fixture
            .store
            .save_reviews(std::slice::from_ref(&run.review))
            .unwrap();
        let mut run = run.clone();
        fixture.run(&mut run).unwrap();
        assert!(run.tossed());
        let record = fixture.store.load_pr_states().unwrap();
        assert_eq!(record.get(&binding).unwrap().error_count, attempt);
        assert_eq!(
            fixture.store.load_reviews().unwrap().len(),
            1 + usize::from(requeued),
            "attempt {attempt}"
        );
    }
}

#[test]
fn a_content_failure_parked_by_an_older_build_is_tossed_on_restart() {
    let mut fixture = Fixture::new();
    // As live on the owner's store: one comment outside the diff, parked as a
    // provider retry of the same batch in its cooldown cycles.
    let mut stuck = exit_publication(vec![comment("CHANGELOG.md", 151, Some("head"))]);
    stuck.operation.state = OperationState::ManualRetry;
    stuck.operation.failure = Some(OperationFailure::Provider);
    stuck.operation.attempt_count = 3;
    stuck.operation.resume_at = Some(9_999);
    stuck.operation.resume_cycle = 2;
    stuck.error =
        Some("A comment line is not in the diff; the whole batch was tossed. Retry.".into());
    let stored: Publication =
        serde_json::from_value(serde_json::to_value(&stuck).unwrap()).unwrap();
    fixture.store.save_publications(&[stored]).unwrap();
    fixture
        .store
        .save_reviews(std::slice::from_ref(&stuck.review))
        .unwrap();
    publication::restore_at(&fixture.store, 500).unwrap();
    let mut run = fixture.store.load_publications().unwrap().remove(0);
    assert_eq!(run.operation.state, OperationState::Queued);
    assert_eq!(run.operation.next_attempt_at, Some(500));
    fixture.now = 500;
    fixture.run(&mut run).unwrap();
    assert!(run.tossed());
    assert_eq!(fixture.writes(), 0);
    let reviews = fixture.store.load_reviews().unwrap();
    assert_eq!(reviews.len(), 2, "a fresh review of the current state");
    assert!(reviews[1].result.is_none());
    // Tossed is terminal: a later restart leaves it alone.
    publication::restore_at(&fixture.store, 600).unwrap();
    assert_eq!(fixture.store.load_publications().unwrap()[0], run);
}
