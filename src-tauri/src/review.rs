pub(crate) mod diagnostics;
pub mod duck;
pub mod findings;
pub(crate) mod host;
pub mod outcome;
pub(crate) mod packet_run;
pub(crate) mod runtime;
pub(crate) mod teammates;
pub(crate) mod tools;

use crate::{
    monitoring::{self, JobOperation, MonitoringError, OperationFailure, OperationState, QueueJob},
    policy::Policy,
    provider::ConnectionError,
    storage::{Agent, AssignmentAuthority, Doctrine, Repository, Settings, Store, Voice},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub agent: Agent,
    pub policy: Policy,
    pub doctrine: Option<String>,
    pub preset: Option<String>,
    /// Missing on legacy executions; never filled from current settings on load.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub configuration: Option<ExecutionConfiguration>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionConfiguration {
    pub repository: Repository,
    pub authority: AssignmentAuthority,
    /// In Agent-selected order, with the exact saved id, title and full body
    /// (no id on jobs that predate Doctrine ids).
    pub doctrines: Vec<Doctrine>,
    /// Absent on older jobs; never inferred from a later library.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doctrine_catalog: Option<crate::storage::DoctrineCatalog>,
    /// The primary Agent's Voice with its exact title, body and guard flag, as
    /// sent in the packet. Absent for teammates, Agents without a Voice and jobs
    /// that predate Voices; never inferred later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<Voice>,
    /// The primary's Rubber Duck at job start. Absent when none is set and on
    /// jobs that predate it; never rebuilt from later settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rubber_duck: Option<duck::DuckSnapshot>,
}

/// Exact title and body: what a library entry puts in the packet. Ids and
/// Agent title/id references are representations, not inputs.
fn entry_lens(title: &str, body: &str) -> (String, String) {
    (title.to_string(), body.to_string())
}

/// An Agent without its library references (compared by content elsewhere).
fn library_free(agent: &Agent) -> Agent {
    let mut agent = agent.clone();
    agent.doctrine = None;
    agent.doctrines = None;
    agent.doctrine_ids = Vec::new();
    agent.voice_id = None;
    agent
}

impl Selection {
    /// The Agent without its library references, which [`Self::doctrine_lens`]
    /// and the captured Voice compare by content. Pre-id evidence (title
    /// references) and current settings (id references) then compare equal
    /// when nothing real changed.
    fn agent_lens(&self) -> Agent {
        library_free(&self.agent)
    }

    /// Ordered resolved Doctrines when captured; else the composed legacy text.
    fn doctrine_lens(&self) -> Result<Vec<(String, String)>, Option<&String>> {
        match &self.configuration {
            Some(configuration) => Ok(configuration
                .doctrines
                .iter()
                .map(|d| entry_lens(&d.title, &d.body))
                .collect()),
            None => Err(self.doctrine.as_ref()),
        }
    }

    fn same_doctrines(&self, other: &Self) -> bool {
        match (self.doctrine_lens(), other.doctrine_lens()) {
            (Ok(left), Ok(right)) => left == right,
            _ => self.doctrine == other.doctrine,
        }
    }

    fn voice_lens(&self) -> Option<(String, String, bool)> {
        self.configuration
            .as_ref()
            .and_then(|c| c.voice.as_ref())
            .map(|v| {
                let (title, body) = entry_lens(&v.title, &v.body);
                (title, body, v.guardrails)
            })
    }

    /// The Rubber Duck as it ran: its Agent without library references and its
    /// Doctrines by content. A duck never runs with a Voice, so none is compared.
    fn duck_lens(&self) -> Option<(Agent, Vec<(String, String)>)> {
        let duck = self.configuration.as_ref()?.rubber_duck.as_ref()?;
        Some((
            library_free(&duck.agent),
            duck.doctrines
                .iter()
                .map(|d| entry_lens(&d.title, &d.body))
                .collect(),
        ))
    }

    /// The reviewed lens: Agent, Doctrines, Voice, preset and prompt, compared
    /// on normalized content so a storage upgrade is never a change.
    pub fn same_lens(&self, other: &Self) -> bool {
        self.agent_lens() == other.agent_lens()
            && self.same_doctrines(other)
            && self.voice_lens() == other.voice_lens()
            && self.preset == other.preset
            && self.policy.prompt == other.policy.prompt
            && self.policy.adapter == other.policy.adapter
    }

    /// Compare execution inputs and effective authority, not sibling assignment archives.
    /// Callers must still revalidate the job, account and permission gates.
    pub fn same_execution(&self, other: &Self) -> bool {
        // Ignore retired start preferences without rewriting captured evidence.
        let mut policy = self.policy.clone();
        policy.automatic_agent_start = other.policy.automatic_agent_start;
        policy.automatic_comment_publication = other.policy.automatic_comment_publication;
        self.agent_lens() == other.agent_lens()
            && policy == other.policy
            && self.same_doctrines(other)
            && self.preset == other.preset
            && match (&self.configuration, &other.configuration) {
                (Some(left), Some(right)) => {
                    let a = &left.repository;
                    let b = &right.repository;
                    let mut overrides = a.overrides.clone();
                    overrides.automatic_agent_start = b.overrides.automatic_agent_start;
                    overrides.automatic_comment_publication =
                        b.overrides.automatic_comment_publication;
                    // Role/capability evidence is archival, not a read-only
                    // execution grant. Provider stages revalidate current authority.
                    self.voice_lens() == other.voice_lens()
                        && self.duck_lens() == other.duck_lens()
                        && a.id == b.id
                        && a.provider == b.provider
                        && a.name == b.name
                        && a.enabled == b.enabled
                        && a.provider_account_id == b.provider_account_id
                        && a.legacy_installation_id == b.legacy_installation_id
                        && a.provider_repository_id == b.provider_repository_id
                        && overrides == b.overrides
                        && a.review_preset == b.review_preset
                        && a.watched_authors == b.watched_authors
                }
                (None, None) => true,
                _ => false,
            }
    }

    /// A secondary's path scope (ADR 0027): its captured globs. The primary
    /// has none and reviews everything the repository gate admits.
    pub(crate) fn scope(&self, assignment_id: &str) -> &[String] {
        self.configuration
            .as_ref()
            .filter(|config| !config.authority.primary)
            .and_then(|config| {
                config
                    .repository
                    .assignments
                    .iter()
                    .find(|a| a.id == assignment_id)
            })
            .map_or(&[], |assignment| assignment.paths.as_slice())
    }

    pub fn resolve(
        settings: &Settings,
        job: &QueueJob,
        assignment_id: &str,
    ) -> Result<Self, String> {
        if job.assignment_id.as_deref() != Some(assignment_id) {
            return Err(
                "Waiting for this assignment's next poll; legacy detections do not start reviews."
                    .into(),
            );
        }
        let policy = monitoring::review_policy(settings, job, None)?;
        let repository = settings
            .repositories
            .iter()
            .find(|r| r.id == job.configuration_id)
            .ok_or("Repository was removed.")?;
        let assignment = repository
            .assignments
            .iter()
            .find(|a| a.id == assignment_id)
            .ok_or("Configure an Agent assignment for this repository.")?;
        let request_override = job
            .work
            .as_ref()
            .and_then(|work| work.request_override.as_ref());
        let agent_id = request_override
            .and_then(|request| request.agent_id.as_ref())
            .unwrap_or(&assignment.agent_id);
        let mut agent = settings
            .agents
            .iter()
            .find(|a| &a.id == agent_id)
            .ok_or("The assigned Agent is unavailable.")?
            .clone();
        if let Some(ids) = request_override.and_then(|request| request.doctrine_ids.as_ref()) {
            agent.doctrine_ids = ids.clone();
        }
        if agent.model.is_empty()
            || agent
                .ai_account
                .as_ref()
                .is_none_or(|a| a.provider != "copilot")
        {
            return Err(
                "Choose a Copilot account and account-returned model for this Agent.".into(),
            );
        }
        let doctrines = doctrine_bodies(settings, &agent)?;
        let rubber_duck = repository
            .assignment_duck(assignment)
            .map(|id| {
                let agent = settings
                    .agents
                    .iter()
                    .find(|a| a.id == id)
                    .ok_or("The Rubber duck Agent is unavailable.")?
                    .clone();
                Ok::<_, String>(duck::DuckSnapshot {
                    doctrines: doctrine_bodies(settings, &agent)?,
                    agent,
                })
            })
            .transpose()?;
        let voice = agent
            .voice_id
            .as_ref()
            .map(|id| {
                settings
                    .voices
                    .iter()
                    .find(|v| &v.id == id)
                    .cloned()
                    .ok_or("The Agent's Voice is unavailable.")
            })
            .transpose()?;
        let authority = repository.assignment_authority(assignment);
        // Only a primary packet carries the Voice; teammates send caveman reports.
        let voice = voice.filter(|_| authority.primary);
        let doctrine = match doctrines.as_slice() {
            [] => None,
            [single] => Some(single.body.clone()),
            many => Some(
                many.iter()
                    .map(|d| format!("## {}\n\n{}", d.title, d.body))
                    .collect::<Vec<_>>()
                    .join("\n\n"),
            ),
        };
        let preset = repository
            .review_preset
            .as_ref()
            .or(settings.default_review_preset.as_ref())
            .map(|id| {
                settings
                    .presets
                    .iter()
                    .find(|p| &p.id == id)
                    .map(|p| p.body.clone())
                    .ok_or("The review preset is unavailable.")
            })
            .transpose()?;
        Ok(Self {
            agent,
            policy,
            doctrine,
            preset,
            configuration: Some(ExecutionConfiguration {
                repository: repository.clone(),
                authority,
                doctrines,
                doctrine_catalog: Some(settings.doctrine_catalog()),
                voice,
                rubber_duck,
            }),
        })
    }
}

/// The Agent's Doctrines in its order, resolved by stable id, with exact saved id,
/// title and body.
fn doctrine_bodies(settings: &Settings, agent: &Agent) -> Result<Vec<Doctrine>, String> {
    agent
        .doctrine_ids
        .iter()
        .map(|id| {
            settings
                .doctrines
                .iter()
                .find(|d| &d.id == id)
                .cloned()
                .ok_or_else(|| "The Agent's doctrine is unavailable.".into())
        })
        .collect()
}

pub fn key(job: &QueueJob, assignment_id: &str) -> String {
    if let Some(work) = &job.work {
        if job.assignment_id.as_deref() == Some(assignment_id) {
            return work.id.clone();
        }
    }
    // Tuple encoding is collision-free even when user configuration IDs contain delimiters.
    serde_json::json!([
        job.provider,
        job.account_id,
        job.configuration_id,
        job.repository_id,
        job.pull_request_id,
        job.head_sha,
        job.trigger_policy,
        assignment_id
    ])
    .to_string()
}

/// A large snapshot that many runs repeat verbatim (the captured selection,
/// prior feedback). Clones share one decoded value; serialized as `T`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Shared<T>(pub std::sync::Arc<T>);

impl<T> std::ops::Deref for Shared<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: Clone> std::ops::DerefMut for Shared<T> {
    fn deref_mut(&mut self) -> &mut T {
        std::sync::Arc::make_mut(&mut self.0)
    }
}

impl<T> From<T> for Shared<T> {
    fn from(value: T) -> Self {
        Self(std::sync::Arc::new(value))
    }
}

impl<T: Serialize> Serialize for Shared<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match intern(&self.0) {
            Some(id) => {
                use serde::ser::SerializeMap;
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry("$shared", &id)?;
                map.end()
            }
            None => self.0.serialize(serializer),
        }
    }
}

#[derive(Default)]
struct Interner {
    by_address: std::collections::HashMap<usize, String>,
    by_content: std::collections::HashMap<Vec<u8>, String>,
    values: serde_json::Map<String, Value>,
}

thread_local! {
    static INTERNER: std::cell::RefCell<Option<Interner>> = const { std::cell::RefCell::new(None) };
}

/// Id of `value` in the active `interned` table, adding it once.
fn intern<T: Serialize>(value: &std::sync::Arc<T>) -> Option<String> {
    let address = std::sync::Arc::as_ptr(value) as usize;
    let known = INTERNER.with_borrow(|interner| {
        interner
            .as_ref()
            .map(|interner| interner.by_address.get(&address).cloned())
    })?;
    if known.is_some() {
        return known;
    }
    // Serialized with the table released: a value may hold shared values.
    let json = serde_json::to_value(value.as_ref()).ok()?;
    let content = serde_json::to_vec(&json).ok()?;
    INTERNER.with_borrow_mut(|interner| {
        let interner = interner.as_mut()?;
        let next = interner.values.len().to_string();
        let id = interner
            .by_content
            .entry(content)
            .or_insert_with(|| next.clone())
            .clone();
        if id == next {
            interner.values.insert(id.clone(), json);
        }
        interner.by_address.insert(address, id.clone());
        Some(id)
    })
}

/// `value` for the panel with each distinct shared snapshot sent once:
/// `{"interned": value, "shared": {id: snapshot}}`, where the value holds
/// `{"$shared": id}` in place of every repeat (`src/interned.ts` restores it).
pub fn interned<T: Serialize>(value: &T) -> Result<Value, String> {
    INTERNER.with_borrow_mut(|interner| *interner = Some(Interner::default()));
    let body = serde_json::to_value(value);
    let table = INTERNER.with_borrow_mut(Option::take).unwrap_or_default();
    let body = body.map_err(|_| "Cannot encode the review queue.".to_string())?;
    Ok(serde_json::json!({"interned": body, "shared": table.values}))
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Shared<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        T::deserialize(deserializer).map(Self::from)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewRun {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feedback_context: Option<Shared<Vec<crate::feedback::Context>>>,
    pub key: String,
    pub assignment_id: String,
    pub job: QueueJob,
    pub selection: Shared<Selection>,
    pub operation: JobOperation,
    pub manual_start: bool,
    /// Legacy evidence only; assignment and scope activation now authorize review.
    #[serde(default)]
    pub trust_confirmed: bool,
    pub phase: String,
    pub error: Option<String>,
    pub result: Option<ReviewResult>,
    #[serde(default)]
    pub mode: RunMode,
    /// Content-free record of the packet this run was given (Packet mode).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packet: Option<crate::packet::PacketRecord>,
    /// The Rubber Duck Agent whose setup failed this run's last attempt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_duck: Option<String>,
    /// The Agent model that refused this run's last attempt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_model: Option<FailedModel>,
    /// Duck calls of the last attempt that ended without a result (bounded by the
    /// call limit); a completed attempt keeps its calls on `result.ducks` instead.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attempt_ducks: Vec<duck::DuckCall>,
}

impl ReviewRun {
    pub fn matches_job(&self, job: &QueueJob) -> bool {
        job.assignment_id.as_deref() == Some(&self.assignment_id)
            && key(job, &self.assignment_id) == self.key
            && job.account_id == self.job.account_id
            && (job.configuration_id == self.job.configuration_id
                || self.job.configuration_id.is_empty())
            && job.repository_id == self.job.repository_id
            && job.pull_request_id == self.job.pull_request_id
            && job.head_sha == self.job.head_sha
    }
}

/// Every saved file `validate_execution_selection` reads (tests check this).
pub(crate) const EXECUTION_INPUTS: &[&str] = &[
    "settings.json",
    "queue.json",
    "feedback.json",
    "publications.json",
    "follow-ups.json",
    "monitoring.json",
    "retention.json",
];

/// One run's last successful validation, keyed by the stamp of its inputs.
/// Guarded provider reads re-check only after one of them changed.
#[derive(Debug, Default)]
pub(crate) struct ValidatedSelection(
    std::sync::Mutex<Option<crate::storage::FileStamp>>,
    std::sync::OnceLock<crate::storage::StampProbe>,
);

impl ValidatedSelection {
    /// Whether the last validation still holds, checked without the Store
    /// lock: attempt gates run every 100 ms per review.
    pub(crate) fn unchanged(&self) -> bool {
        let Some(probe) = self.1.get() else {
            return false;
        };
        let key = probe.stamp_of(EXECUTION_INPUTS);
        key.is_some() && self.0.lock().is_ok_and(|last| *last == key)
    }
}

/// `validate_execution_selection`, skipped while none of its inputs was
/// rewritten since it last passed for this run. Refusals are never cached.
pub(crate) fn validate_execution_selection_cached(
    store: &Store,
    run: &ReviewRun,
    validated: &ValidatedSelection,
) -> Result<(), Failure> {
    if let Some(probe) = store.probe() {
        let _ = validated.1.set(probe);
    }
    let key = store.stamp_of(EXECUTION_INPUTS);
    let mut last = validated
        .0
        .lock()
        .map_err(|_| Failure::permanent("Review attempt gate unavailable."))?;
    if key.is_some() && *last == key {
        return Ok(());
    }
    *last = None;
    validate_execution_selection(store, run)?;
    *last = key;
    Ok(())
}

pub fn validate_execution_selection(store: &Store, run: &ReviewRun) -> Result<(), Failure> {
    let settings = store.load_settings().map_err(Failure::permanent)?;
    let jobs = store.load_queue().map_err(Failure::permanent)?;
    let job = jobs
        .iter()
        .find(|j| run.matches_job(j))
        .ok_or_else(|| Failure::permanent("Review detection is no longer available."))?;
    let current = Selection::resolve(&settings, job, &run.assignment_id).map_err(|error| {
        match monitoring::check_review_policy(&settings, job, None) {
            Err(rejection) if rejection.superseded() => Failure::policy(rejection),
            _ => Failure::permanent(error),
        }
    })?;
    // A secondary's Paths decide what it reviews, so a change makes the run stale.
    if !current.same_execution(&run.selection)
        || current.scope(&run.assignment_id) != run.selection.scope(&run.assignment_id)
    {
        return Err(Failure::permanent(
            "Agent configuration changed; explicitly retry.",
        ));
    }
    if let Some(context) = &run.feedback_context {
        crate::feedback::validate_context(store, job, &run.selection.agent.id, context)?;
    }
    Ok(())
}

pub fn restore(store: &Store) -> Result<(), String> {
    let now = crate::now_seconds()?;
    let jobs = store.load_queue()?;
    let mut reviews = store.load_reviews()?;
    let mut changed = false;
    for review in &mut reviews {
        if retire_legacy(review) {
            changed = true;
            continue;
        }
        if recover_parked_supersession(review, &jobs, now) {
            changed = true;
            continue;
        }
        if recover_parked_feedback(review, &jobs, now) {
            changed = true;
            continue;
        }
        if recover_parked_transient_check(review, &jobs, now) {
            changed = true;
            continue;
        }
        if resume_parked_incomplete_read(review, now) {
            changed = true;
            continue;
        }
        if review.operation.state == OperationState::Running {
            if review.operation.interruption.is_some() {
                review.operation.requeue_intentional(0);
                review.result = None;
                review.phase = "Waiting after intentional interruption".into();
                changed = true;
                continue;
            }
            review.operation.state = OperationState::Interrupted;
            review.operation.next_attempt_at = Some(0);
            review.phase = "Interrupted; revalidating before retry".into();
            changed = true;
        }
    }
    changed |= end_retired_runs(&mut reviews, &jobs);
    if changed {
        store.save_reviews(&reviews)?;
    }
    Ok(())
}

/// Ends waiting runs whose queue entry a scan retired (merged, closed,
/// superseded, out of scope, assignment removed): they can never run, so they
/// leave Running quietly instead of waiting forever.
pub fn end_retired(store: &Store) -> Result<(), String> {
    let jobs = store.load_queue()?;
    let mut reviews = store.load_reviews()?;
    if end_retired_runs(&mut reviews, &jobs) {
        store.save_reviews(&reviews)?;
    }
    Ok(())
}

fn retired_job(run: &ReviewRun, jobs: &[QueueJob]) -> bool {
    jobs.iter()
        .find(|job| run.matches_job(job))
        .is_some_and(monitoring::retired)
}

pub(crate) fn end_retired_runs(reviews: &mut [ReviewRun], jobs: &[QueueJob]) -> bool {
    let mut changed = false;
    for run in reviews {
        if matches!(
            run.operation.state,
            OperationState::Queued | OperationState::Interrupted
        ) && retired_job(run, jobs)
        {
            end_quietly(run);
            changed = true;
        }
    }
    changed
}

fn end_quietly(run: &mut ReviewRun) {
    run.operation.end_superseded();
    run.result = None;
    run.error = None;
    run.phase = "Superseded".into();
}

/// Builds before typed supersession parked a stale Iteration or assignment as a
/// permanent failure. No typed cause was stored, so the exact retired texts
/// identify those records; requeue them with a fresh budget so the queue
/// retargets them like any superseded attempt, or ends them when retired.
fn recover_parked_supersession(run: &mut ReviewRun, jobs: &[QueueJob], now: i64) -> bool {
    const PARKED: [monitoring::PolicyRejection; 2] = [
        monitoring::PolicyRejection::RevisionChanged,
        monitoring::PolicyRejection::AssignmentChanged,
    ];
    if run.operation.state != OperationState::Failed
        || run.operation.failure != Some(OperationFailure::Permanent)
        || !PARKED
            .iter()
            .any(|rejection| run.error.as_deref() == Some(rejection.message()))
    {
        return false;
    }
    // Only live work earns a new attempt; work a scan retired just ends.
    if !jobs
        .iter()
        .find(|job| run.matches_job(job))
        .is_some_and(monitoring::actionable)
    {
        end_quietly(run);
        return true;
    }
    run.operation.requeue_fresh(now);
    run.result = None;
    run.error = None;
    run.phase = "Waiting for current PR state".into();
    true
}

/// Older packet runs stored these local freshness rejections (owned feedback changed,
/// feedback observation failed) as permanent. Only these historical signatures are
/// migrated; new failures carry typed Tossed.
/// Keep spent attempts and deadlines, including the normal cooldown if expired.
fn recover_parked_feedback(run: &mut ReviewRun, jobs: &[QueueJob], now: i64) -> bool {
    if run.mode != RunMode::Packet
        || run.operation.state != OperationState::Failed
        || run.operation.failure != Some(OperationFailure::Permanent)
        || run.operation.operation_type != "copilot_review"
        || !matches!(
            run.error.as_deref(),
            Some(crate::feedback::CONTEXT_CHANGED | crate::feedback::OBSERVATION_FAILED)
        )
        || run.feedback_context.is_none()
        || run.result.is_some()
        || run.operation.attempted_mutation.is_some()
        || run.operation.confirmed_receipt.is_some()
    {
        return false;
    }
    if jobs
        .iter()
        .find(|job| run.matches_job(job))
        .is_none_or(monitoring::retired)
    {
        end_quietly(run);
        return true;
    }
    let message = run.error.clone().unwrap_or_default();
    run.operation
        .fail(&Failure::tossed(&message).monitoring(), now);
    run.attempt_ducks.clear();
    true
}

/// Older builds parked a review whose repository check hit a transient read
/// failure (a truncated `IncompleteRead`) as permanent. Live work gets a fresh
/// window; retired or missing work ends quietly. No
/// provider effect was attempted, so nothing is replayed.
fn recover_parked_transient_check(run: &mut ReviewRun, jobs: &[QueueJob], now: i64) -> bool {
    if run.mode != RunMode::Packet
        || run.operation.state != OperationState::Failed
        || run.operation.failure != Some(OperationFailure::Permanent)
        || run.operation.operation_type != "copilot_review"
        || run.result.is_some()
        || run.operation.attempted_mutation.is_some()
        || run.operation.confirmed_receipt.is_some()
        || run
            .error
            .as_deref()
            .and_then(monitoring::legacy_transient_check)
            .is_none()
    {
        return false;
    }
    if jobs
        .iter()
        .find(|job| run.matches_job(job))
        .is_none_or(monitoring::retired)
    {
        end_quietly(run);
        return true;
    }
    run.operation.requeue_fresh(now);
    run.result = None;
    run.error = None;
    run.phase = "Waiting for shared AI capacity".into();
    true
}

/// Older builds could not follow GitHub's `/repositories/{id}` page links, so
/// any listing past one page parked as `IncompleteRead`. A park still waiting
/// for its cooldown resumes now instead; the resume spends its normal cycle,
/// so a read that keeps failing parks again within the existing budget.
fn resume_parked_incomplete_read(run: &mut ReviewRun, now: i64) -> bool {
    let incomplete = match monitoring::check_error(ConnectionError::IncompleteRead) {
        MonitoringError::Recoverable { message, .. } => message,
        _ => return false,
    };
    if run.mode != RunMode::Packet
        || run.operation.state != OperationState::ManualRetry
        || run.operation.failure != Some(OperationFailure::Provider)
        || run.operation.operation_type != "copilot_review"
        || run.result.is_some()
        || run.operation.attempted_mutation.is_some()
        || run.operation.confirmed_receipt.is_some()
        || run.error.as_deref() != Some(incomplete.as_str())
        || !run.operation.resume_at.is_some_and(|at| at > now)
    {
        return false;
    }
    run.operation.resume_at = Some(now);
    true
}

/// The legacy review path is removed: unfinished legacy work is cancelled, never run.
pub(crate) const LEGACY_RETIRED: &str = "Legacy review retired.";

/// Cancel an unfinished legacy run in place. True when changed.
pub(crate) fn retire_legacy(run: &mut ReviewRun) -> bool {
    if run.mode != RunMode::Legacy
        || !matches!(
            run.operation.state,
            OperationState::Queued | OperationState::Running | OperationState::Interrupted
        )
    {
        return false;
    }
    run.operation.state = OperationState::Failed;
    run.operation.failure = Some(OperationFailure::Permanent);
    run.operation.next_attempt_at = None;
    run.operation.ai_attempt = None;
    run.operation.interruption = None;
    run.operation.resume_at = None;
    run.phase = "Cancelled".into();
    run.error = Some(LEGACY_RETIRED.into());
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileGuide {
    pub path: String,
    pub explanation: String,
    pub order: Option<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    MachineSignOff,
    #[default]
    HumanInputRequired,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Critical,
    High,
    Medium,
    Low,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feedback_id: Option<String>,
    pub path: String,
    pub side: String,
    pub line: u64,
    pub severity: Severity,
    pub title: String,
    pub explanation: String,
    pub confidence: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewOutput {
    #[serde(default)]
    pub feedback_conflict: bool,
    #[serde(default)]
    pub held_findings: Vec<Finding>,
    #[serde(default)]
    pub feedback_assessments: Vec<crate::feedback::Assessment>,
    // Legacy fields: read from old records only; packet runs leave them empty.
    #[serde(default)]
    pub synopsis: String,
    #[serde(default)]
    pub files: Vec<FileGuide>,
    #[serde(default)]
    pub findings: Vec<Finding>,
    #[serde(default)]
    pub decision: Decision,
    /// The one exit a Packet-mode run ended on. Host-owned, never model output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<crate::exits::ExitOutcome>,
    /// A teammate's stored report (`submit_report`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<crate::exits::TeammateReport>,
}

impl ReviewOutput {
    /// Output of a Packet-mode run: legacy fields stay empty, the exit decides.
    pub fn from_exit(
        outcome: crate::exits::ExitOutcome,
        report: Option<crate::exits::TeammateReport>,
    ) -> Self {
        Self {
            feedback_conflict: false,
            held_findings: vec![],
            feedback_assessments: vec![],
            synopsis: String::new(),
            files: vec![],
            findings: vec![],
            // Never MachineSignOff: legacy clearance and action paths must not read an exit run.
            decision: Decision::HumanInputRequired,
            exit: Some(outcome),
            report,
        }
    }
}

/// How a run reviews. Every new run is `Packet`. `Legacy` (the removed JSON
/// decision) is the default only so old records load; it is never executed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunMode {
    #[default]
    Legacy,
    Packet,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewResult<O = ReviewOutput> {
    #[serde(default)]
    pub reviewed_base_sha: Option<String>,
    pub output: O,
    pub session_id: String,
    pub model: String,
    pub runtime_version: String,
    /// Read back from this actual runtime session, never reconstructed on reload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intelligence: Option<crate::storage::AgentIntelligence>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub tool_calls: u64,
    /// Legacy record: true when the host served every byte of every changed file.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub byte_coverage: bool,
    /// Informational count of changed files read in full; never a gate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coverage: Option<ReadCoverage>,
    /// Rubber duck calls of this attempt, in call order. Evidence only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ducks: Vec<duck::DuckCall>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub finding_dispositions: Vec<findings::Assessment>,
    /// Standing resolutions this run relied on without reclassifying (carried forward).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carried_findings: Vec<findings::Assessment>,
    /// Host-validated final observation for Wait and ready_for_human (its CI arms the
    /// CI wake); packet evidence stays immutable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_snapshot: Option<crate::github::state::NormalizedSnapshot>,
    /// Sleep during this attempt, credited to the retry window at settlement.
    /// Runtime only: never persisted.
    #[serde(skip)]
    pub slept_seconds: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadCoverage {
    pub read: u32,
    pub changed: u32,
}

#[derive(Debug, Clone)]
pub struct Failure {
    pub cancelled: bool,
    pub kind: OperationFailure,
    pub message: String,
    pub retry_after_seconds: Option<i64>,
    /// Provider that signalled a rate limit; meaningful only for `RateLimited`.
    pub origin: crate::backpressure::Origin,
    /// The primary's Rubber Duck could not be set up: typed provenance, never text.
    pub duck_setup: bool,
    /// Sleep observed during the attempt; credited to the retry window so a
    /// sleeping computer never spends it.
    pub slept_seconds: u32,
    /// When a `Superseded` attempt may run again; `None` retries shortly (a local
    /// race such as a teammate report landing). Boxed to keep `Failure` small.
    pub resume: Option<Box<Resume>>,
    /// The session's model refused the call: typed from the provider's status
    /// and error code, never from text. Set only with `OperationFailure::Model`.
    pub model: Option<ModelFault>,
    /// The provider refused a sent write whole (nothing applied): typed from its
    /// response, never from text. Set only on a certain write failure.
    pub refusal: Option<Box<crate::provider::WriteRefusal>>,
}

/// How a model refused a call while its account stayed verified.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelRefusal {
    /// 401/403: this account may not call this model.
    Rejected,
    /// 404 or a not-supported code: the model is not offered to this account.
    Unavailable,
    /// 410: the model was retired.
    Retired,
}

/// The provider's typed reason a model refused a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelFault {
    pub refusal: ModelRefusal,
    pub status: Option<u16>,
}

impl ModelFault {
    /// Model-scoped `session.error` payloads. The account was verified before
    /// the session started, so an auth refusal mid-session belongs to the model.
    fn of(data: &Value) -> Option<Self> {
        let status = data["statusCode"]
            .as_u64()
            .and_then(|code| u16::try_from(code).ok());
        let refusal = match (status, data["errorCode"].as_str()) {
            (
                _,
                Some("model_not_supported" | "model_not_available" | "unsupported_api_for_model"),
            ) => ModelRefusal::Unavailable,
            (Some(401 | 403), _) => ModelRefusal::Rejected,
            (Some(404), _) => ModelRefusal::Unavailable,
            (Some(410), _) => ModelRefusal::Retired,
            _ => return None,
        };
        Some(Self { refusal, status })
    }
}

/// The Agent and model a run's last attempt was refused by. Typed provenance
/// for the Queue's Change model action; never provider text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FailedModel {
    pub agent_id: String,
    pub agent_name: String,
    pub model: String,
    pub refusal: ModelRefusal,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
}

impl FailedModel {
    pub fn new(agent: &crate::storage::Agent, fault: ModelFault) -> Self {
        Self {
            agent_id: agent.id.clone(),
            agent_name: agent.name.clone(),
            model: agent.model.clone(),
            refusal: fault.refusal,
            status: fault.status,
        }
    }
}

/// When a superseded attempt may run again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resume {
    /// After a poll observes the PR: only the provider state can change the outcome.
    NextPoll,
    /// After a poll observes a base other than the one an AI attempt reviewed.
    NewBase(String),
}

impl Failure {
    /// A rate limit is backpressure, never a failure.
    pub fn rate_limited(&self) -> bool {
        !self.cancelled && self.kind == OperationFailure::RateLimited
    }

    pub fn cancelled() -> Self {
        Self {
            cancelled: true,
            ..Self::permanent("AI work cancelled intentionally.")
        }
    }
    pub fn permanent(message: impl Into<String>) -> Self {
        Self {
            cancelled: false,
            kind: OperationFailure::Permanent,
            message: message.into(),
            retry_after_seconds: None,
            origin: crate::backpressure::Origin::Github,
            duck_setup: false,
            refusal: None,
            slept_seconds: 0,
            model: None,
            resume: None,
        }
    }
    /// Agent-quality rejections are transient: a fresh attempt may succeed.
    pub fn provider(message: impl Into<String>) -> Self {
        Self {
            kind: OperationFailure::Provider,
            ..Self::permanent(message)
        }
    }
    pub fn timeout() -> Self {
        Self {
            cancelled: false,
            kind: OperationFailure::Timeout,
            message: "Copilot review timed out.".into(),
            retry_after_seconds: None,
            origin: crate::backpressure::Origin::Copilot,
            duck_setup: false,
            refusal: None,
            slept_seconds: 0,
            model: None,
            resume: None,
        }
    }
    /// The session made no progress for the inactivity window only because the
    /// computer slept: its connection is presumed dead. Retryable.
    pub fn slept(slept: std::time::Duration) -> Self {
        Self {
            kind: OperationFailure::Network,
            message: "Copilot review stalled while the computer slept.".into(),
            slept_seconds: u32::try_from(slept.as_secs()).unwrap_or(u32::MAX),
            ..Self::timeout()
        }
    }
    pub fn schema() -> Self {
        Self::permanent("Copilot returned invalid or incomplete review output.")
    }
    /// The agent chose `panic_exit`. Typed, parks at once, resumes on cooldown.
    pub fn panic(reason: &str) -> Self {
        Self {
            kind: OperationFailure::Panic,
            origin: crate::backpressure::Origin::Copilot,
            ..Self::permanent(format!("Agent panic exit: {reason}"))
        }
    }
    /// Host code panicked at a review boundary: a host defect, never the agent's
    /// `panic_exit`. Permanent, with the panic's source location.
    pub fn host_panic(panic: &crate::host_panic::HostPanic) -> Self {
        Self::permanent(format!(
            "Review host panicked at {}:{}.",
            panic.file, panic.line
        ))
    }
    /// Runs host `work` at a review boundary. A panic in it is recorded on `trace`
    /// and fails the attempt with its location instead of a generic join error.
    pub(crate) fn caught<R>(
        trace: Option<&diagnostics::Trace>,
        work: impl FnOnce() -> Result<R, Self>,
    ) -> Result<R, Self> {
        crate::host_panic::catch(work).unwrap_or_else(|panic| {
            if let Some(trace) = trace {
                trace.host_panic(&panic);
            }
            Err(Self::host_panic(&panic))
        })
    }
    /// [`Self::caught`] on a blocking thread. A panic anywhere in `work`, including
    /// a nested runtime it drives, is recorded instead of becoming a bare join error;
    /// any other join failure is `join_failure`.
    pub(crate) async fn blocking<R: Send + 'static>(
        trace: Option<std::sync::Arc<diagnostics::Trace>>,
        join_failure: &'static str,
        work: impl FnOnce() -> Result<R, Self> + Send + 'static,
    ) -> Result<R, Self> {
        tauri::async_runtime::spawn_blocking(move || Self::caught(trace.as_deref(), work))
            .await
            .map_err(|_| Self::permanent(join_failure))?
    }
    /// Repeated malformed or over-limit exit calls. Permanent, human needed.
    pub fn contract(message: impl Into<String>) -> Self {
        Self::permanent(message)
    }
    /// The PR state moved under the run: tossed, not a failure of the agent.
    pub fn superseded(message: &str) -> Self {
        Self {
            kind: OperationFailure::Superseded,
            ..Self::permanent(message)
        }
    }
    /// A stale Iteration or assignment is superseded; other rejections need a human.
    pub fn policy(rejection: monitoring::PolicyRejection) -> Self {
        if rejection.superseded() {
            Self::superseded(rejection.message()).after(Resume::NextPoll)
        } else {
            Self::permanent(rejection.message())
        }
    }
    pub fn after(self, resume: Resume) -> Self {
        Self {
            resume: Some(Box::new(resume)),
            ..self
        }
    }
    /// A result or write discarded because the PR state moved: retried through the budget.
    pub fn tossed(message: &str) -> Self {
        Self {
            kind: OperationFailure::Tossed,
            ..Self::permanent(message)
        }
    }
    /// This failure came from setting up the primary's Rubber Duck.
    pub fn duck_setup(self) -> Self {
        Self {
            duck_setup: true,
            refusal: None,
            ..self
        }
    }
    pub fn operation(message: String) -> Self {
        if message == "Copilot operation cancelled." {
            return Self::cancelled();
        }
        if message == "Copilot operation timed out. Retry." {
            Self::timeout()
        } else {
            let kind = match message.as_str() {
                "Cannot reach GitHub to verify this Copilot identity. Retry." => {
                    OperationFailure::Network
                }
                "GitHub could not verify this Copilot identity. Retry or reconnect." => {
                    OperationFailure::Provider
                }
                message if crate::copilot::credential_error(message) => {
                    OperationFailure::Credentials
                }
                _ => OperationFailure::Permanent,
            };
            Self {
                cancelled: false,
                kind,
                message,
                retry_after_seconds: None,
                origin: crate::backpressure::Origin::Copilot,
                duck_setup: false,
                refusal: None,
                slept_seconds: 0,
                model: None,
                resume: Default::default(),
            }
        }
    }
    pub fn sdk(error: github_copilot_sdk::Error) -> Self {
        use github_copilot_sdk::{ErrorKind, ProtocolErrorKind, SessionErrorKind};
        let kind = match error.kind() {
            ErrorKind::Io => OperationFailure::Network,
            ErrorKind::Protocol(ProtocolErrorKind::CliStartupTimeout)
            | ErrorKind::Session(SessionErrorKind::Timeout(_)) => OperationFailure::Timeout,
            ErrorKind::GitHubTokenProvider => OperationFailure::Credentials,
            ErrorKind::Protocol(_) | ErrorKind::Rpc { .. } | ErrorKind::Session(_) => {
                OperationFailure::Provider
            }
            _ => OperationFailure::Permanent,
        };
        Self { cancelled: false, kind, message: "Copilot runtime request failed; check account, model, and runtime availability before retrying.".into(), retry_after_seconds: None, origin: crate::backpressure::Origin::Copilot, duck_setup: false, slept_seconds: 0, model: None, resume: None, refusal: None }
    }
    fn event(data: &Value) -> Self {
        let model = ModelFault::of(data);
        let kind = match data["statusCode"].as_u64() {
            // Runtime 401/403 land here: verification already proved the
            // account, so they are the model's, never revoked credentials.
            _ if model.is_some() => OperationFailure::Model,
            Some(408) => OperationFailure::Timeout,
            Some(429) => OperationFailure::RateLimited,
            Some(500..=599) => OperationFailure::Provider,
            Some(_) => OperationFailure::Provider,
            None => match data["errorType"].as_str() {
                Some("timeout") => OperationFailure::Timeout,
                Some("network") => OperationFailure::Network,
                _ => OperationFailure::Provider,
            },
        };
        let retry_after_seconds = data["retryAfterSeconds"].as_i64().filter(|n| *n >= 0);
        Self {
            cancelled: false,
            kind,
            message: "Copilot reported an execution failure; no review result was accepted.".into(),
            retry_after_seconds,
            origin: crate::backpressure::Origin::Copilot,
            duck_setup: false,
            refusal: None,
            slept_seconds: 0,
            model,
            resume: None,
        }
    }
    pub fn monitoring(&self) -> MonitoringError {
        if self.rate_limited() {
            return MonitoringError::Backpressure {
                origin: self.origin,
                message: self.message.clone(),
                retry_after_seconds: self.retry_after_seconds,
            };
        }
        MonitoringError::Recoverable {
            code: "review_failed".into(),
            message: self.message.clone(),
            failure: self.kind.clone(),
            retry_after_seconds: self.retry_after_seconds,
        }
    }
}

impl From<ConnectionError> for Failure {
    fn from(error: ConnectionError) -> Self {
        match monitoring::check_error(error) {
            MonitoringError::Recoverable {
                message,
                failure,
                retry_after_seconds,
                ..
            } => Self {
                cancelled: false,
                kind: failure,
                message,
                retry_after_seconds,
                origin: crate::backpressure::Origin::Github,
                duck_setup: false,
                refusal: None,
                slept_seconds: 0,
                model: None,
                resume: None,
            },
            MonitoringError::Backpressure {
                origin,
                message,
                retry_after_seconds,
            } => Self {
                cancelled: false,
                kind: OperationFailure::RateLimited,
                message,
                retry_after_seconds,
                origin,
                duck_setup: false,
                refusal: None,
                slept_seconds: 0,
                model: None,
                resume: None,
            },
            MonitoringError::Storage(message) => Self::permanent(message),
        }
    }
}

/// The SDK frames JSON events over RPC; the same normalized stream can be replayed from JSONL.
#[derive(Default)]
pub struct Events {
    idle: bool,
    usage_seen: bool,
    input_tokens: u64,
    output_tokens: u64,
    tool_calls: u64,
}

impl Events {
    /// Tokens and tool calls seen so far: (input, output, tool calls).
    pub fn usage(&self) -> (u64, u64, u64) {
        (self.input_tokens, self.output_tokens, self.tool_calls)
    }

    pub fn push(&mut self, kind: &str, data: &Value) -> Result<(), Failure> {
        match kind {
            "assistant.usage" => {
                let count = |name: &str| -> Result<u64, Failure> {
                    let n = data[name].as_f64().ok_or_else(|| {
                        Failure::permanent("Copilot omitted required token usage metadata.")
                    })?;
                    if !n.is_finite() || n < 0.0 || n.fract() != 0.0 || n >= u64::MAX as f64 {
                        return Err(Failure::schema());
                    }
                    Ok(n as u64)
                };
                self.input_tokens = self
                    .input_tokens
                    .checked_add(count("inputTokens")?)
                    .ok_or_else(Failure::schema)?;
                self.output_tokens = self
                    .output_tokens
                    .checked_add(count("outputTokens")?)
                    .ok_or_else(Failure::schema)?;
                self.usage_seen = true;
            }
            "tool.execution_start" => self.tool_calls += 1,
            "session.idle" => self.idle = true,
            "session.error" => return Err(Failure::event(data)),
            "session.abort" => return Err(Failure::permanent("Copilot review was cancelled.")),
            _ => {}
        }
        Ok(())
    }

    /// Packet-mode completion: the host-held exit slot decides; any final message is ignored.
    /// Idle without an exit is agent-quality (retryable), never a schema failure.
    pub fn finish_exit<O>(
        self,
        exit: Option<crate::exits::ExitCall>,
        session_id: String,
        model: String,
        runtime_version: String,
        build: impl FnOnce(crate::exits::ExitCall) -> Result<O, Failure>,
    ) -> Result<ReviewResult<O>, Failure> {
        if !self.idle || !self.usage_seen {
            return Err(Failure::permanent(
                "Copilot ended without completion and usage evidence.",
            ));
        }
        let exit = exit.ok_or_else(|| {
            Failure::provider("Agent ended without calling an exit. No review result was accepted.")
        })?;
        Ok(ReviewResult {
            reviewed_base_sha: None,
            output: build(exit)?,
            session_id,
            model,
            runtime_version,
            intelligence: None,
            input_tokens: self.input_tokens,
            output_tokens: self.output_tokens,
            tool_calls: self.tool_calls,
            byte_coverage: false,
            coverage: None,
            ducks: Vec::new(),
            finding_dispositions: Vec::new(),
            carried_findings: Vec::new(),
            wait_snapshot: None,
            slept_seconds: 0,
        })
    }
}

#[cfg(test)]
mod failure_tests {
    use super::*;
    use serde_json::json;

    fn session_error(data: Value) -> Failure {
        Events::default().push("session.error", &data).unwrap_err()
    }

    #[test]
    fn runtime_unauthorized_is_retryable_not_credentials() {
        let failure = session_error(json!({"statusCode": 401, "errorType": "authorization"}));
        assert_eq!(failure.kind, OperationFailure::Model);
        assert!(failure.kind.transient());
        assert_ne!(failure.kind.class(), monitoring::FailureClass::Credentials);
    }

    #[test]
    fn model_refusals_are_typed_from_status_and_code() {
        for (data, refusal, status) in [
            (
                json!({"statusCode": 401, "errorType": "authentication"}),
                ModelRefusal::Rejected,
                Some(401),
            ),
            (
                json!({"statusCode": 403, "errorType": "authorization"}),
                ModelRefusal::Rejected,
                Some(403),
            ),
            (
                json!({"statusCode": 400, "errorType": "query", "errorCode": "model_not_supported"}),
                ModelRefusal::Unavailable,
                Some(400),
            ),
            (
                json!({"errorType": "query", "errorCode": "model_not_available"}),
                ModelRefusal::Unavailable,
                None,
            ),
            (
                json!({"statusCode": 404}),
                ModelRefusal::Unavailable,
                Some(404),
            ),
            (json!({"statusCode": 410}), ModelRefusal::Retired, Some(410)),
        ] {
            let failure = session_error(data);
            assert_eq!(failure.kind, OperationFailure::Model);
            assert_eq!(failure.kind.class(), monitoring::FailureClass::Model);
            let fault = failure.model.unwrap();
            assert_eq!((fault.refusal, fault.status), (refusal, status));
        }
    }

    #[test]
    fn account_network_and_server_failures_are_not_model_refusals() {
        for (data, kind) in [
            (json!({"errorType": "network"}), OperationFailure::Network),
            (json!({"statusCode": 502}), OperationFailure::Provider),
            (json!({"statusCode": 408}), OperationFailure::Timeout),
            (
                json!({"statusCode": 429, "errorCode": "user_model_rate_limited"}),
                OperationFailure::RateLimited,
            ),
        ] {
            let failure = session_error(data);
            assert_eq!(failure.kind, kind);
            assert!(failure.model.is_none());
        }
        let account = Failure::operation("This Copilot account needs to be reconnected.".into());
        assert!(account.model.is_none());
    }

    #[test]
    fn failed_identity_verification_stays_credentials() {
        let failure = Failure::operation("This Copilot account needs to be reconnected.".into());
        assert_eq!(failure.kind, OperationFailure::Credentials);
    }
}
