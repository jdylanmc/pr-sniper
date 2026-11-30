use super::{
    provider::{parse_response, GithubClient, RemoteRepository, Transport},
    publication::{MutationTransport, Request},
    threads::QueryTransport,
    ConnectionError,
};
use crate::provider::{refusal_message, OAuthScope, WriteRefusal};
pub use crate::provider::{
    Action, HumanThread, MergeMethod, Observation, OutcomeReceipt as Receipt, ProviderRefusal,
    ProviderReview, BEHIND_BASE,
};
use crate::provider::{CommentReader, ReadinessReader, ReviewerOutcome};
use crate::{publication::WriteFailure, review::Failure};
use serde_json::{json, Value};

fn text(value: &Value) -> Result<String, ConnectionError> {
    value
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or(ConnectionError::InvalidResponse)
}
fn id(value: &Value) -> Result<String, ConnectionError> {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|s| s.parse().ok()))
        .filter(|n| *n > 0)
        .map(|n| n.to_string())
        .ok_or(ConnectionError::InvalidResponse)
}
fn boolean(value: &Value) -> Result<bool, ConnectionError> {
    value.as_bool().ok_or(ConnectionError::InvalidResponse)
}
fn timestamp(value: &Value) -> Result<Option<String>, ConnectionError> {
    match value {
        Value::Null => Ok(None),
        Value::String(value) if chrono::DateTime::parse_from_rfc3339(value).is_ok() => {
            Ok(Some(value.clone()))
        }
        _ => Err(ConnectionError::InvalidResponse),
    }
}
fn complete(value: &Value) -> Result<&Vec<Value>, ConnectionError> {
    let nodes = value["nodes"]
        .as_array()
        .ok_or(ConnectionError::IncompleteRead)?;
    // A single `first: 100` page is the cap; more is a limit, not a bad read.
    if value["pageInfo"]["hasNextPage"] == true {
        return Err(ConnectionError::LimitExceeded);
    }
    if value["totalCount"].as_u64() != Some(nodes.len() as u64)
        || value["pageInfo"]["hasNextPage"] != false
    {
        return Err(ConnectionError::IncompleteRead);
    }
    Ok(nodes)
}

/// A GraphQL mutation's `errors`, if any. Mutations are atomic: a null payload
/// whose every error carries a refusal `type` was refused whole, so nothing was
/// applied and the failure is certain, typed by that `type`. Anything else (an
/// untyped or server error, a partial payload) may have applied: uncertain.
/// GitHub's message is kept for humans only, never read.
fn mutation_errors(value: &Value, field: &str) -> Option<WriteFailure> {
    let errors = value.get("errors").filter(|e| !e.is_null())?;
    let list = errors.as_array();
    if list.is_some_and(Vec::is_empty) {
        return None;
    }
    let refusals: Option<Vec<ProviderRefusal>> = list.and_then(|list| {
        list.iter()
            .map(|e| e["type"].as_str().and_then(ProviderRefusal::graphql))
            .collect()
    });
    let payload_absent = value["data"].is_null() || value["data"][field].is_null();
    match refusals.filter(|_| payload_absent) {
        Some(refusals) => {
            let refusal = refusals[0];
            let mut failure = Failure::permanent(match refusal {
                ProviderRefusal::Forbidden | ProviderRefusal::InsufficientScopes => {
                    "GitHub refused the write for this account; nothing was applied."
                }
                ProviderRefusal::NotFound => {
                    "GitHub could not find the pull request; nothing was applied."
                }
                ProviderRefusal::Unprocessable => {
                    "GitHub refused the exact-head write; nothing was applied."
                }
            });
            if matches!(
                refusal,
                ProviderRefusal::Forbidden | ProviderRefusal::InsufficientScopes
            ) {
                failure.kind = crate::monitoring::OperationFailure::Permission;
            }
            let message = list
                .into_iter()
                .flatten()
                .filter_map(|e| e["message"].as_str())
                .collect::<Vec<_>>()
                .join(" ");
            failure.refusal = Some(Box::new(WriteRefusal {
                kind: refusal,
                missing_scope: None,
                message: refusal_message(&message),
            }));
            Some(WriteFailure {
                failure,
                uncertain: false,
            })
        }
        None => Some(WriteFailure {
            failure: Failure::permanent(
                "GitHub could not confirm the exact-head write; reconciliation is required.",
            ),
            uncertain: true,
        }),
    }
}

/// Pages of a PR's changed files read to look for workflow files; past it the
/// list is incomplete and proves nothing.
const WORKFLOW_FILE_PAGES: usize = 30;

impl<T: QueryTransport> GithubClient<T> {
    /// Types a merge GitHub refused `FORBIDDEN` as [`OAuthScope::Workflow`] only
    /// on typed evidence: the response's `X-OAuth-Scopes` lacks `workflow` and
    /// the PR's complete changed-file list touches `.github/workflows/`, the
    /// only writes GitHub refuses for that scope. Anything less (a failed or
    /// incomplete read, no workflow file) leaves the counted permission refusal.
    fn type_missing_workflow_scope(
        &self,
        failure: &mut WriteFailure,
        scopes: Option<&str>,
        node_id: &str,
    ) {
        let Some(refusal) = failure.failure.refusal.as_mut() else {
            return;
        };
        let lacks_workflow =
            scopes.is_some_and(|scopes| !scopes.split(',').map(str::trim).any(|s| s == "workflow"));
        if refusal.kind != ProviderRefusal::Forbidden
            || !lacks_workflow
            || self.changes_workflow_files(node_id) != Some(true)
        {
            return;
        }
        refusal.missing_scope = Some(OAuthScope::Workflow);
        failure.failure.kind = crate::monitoring::OperationFailure::Credentials;
        failure.failure.message =
            "GitHub refused the write without the workflow scope; nothing was applied.".into();
    }

    /// Whether the PR changes a workflow file; `None` when that is unproven.
    fn changes_workflow_files(&self, node_id: &str) -> Option<bool> {
        let query = "query($id:ID!,$cursor:String){node(id:$id){... on PullRequest{files(first:100,after:$cursor){pageInfo{hasNextPage endCursor} nodes{path}}}}}";
        let mut cursor = Value::Null;
        for _ in 0..WORKFLOW_FILE_PAGES {
            let response = self
                .transport
                .query(query, json!({"id": node_id, "cursor": cursor}))
                .ok()?;
            let (value, _) = parse_response(response).ok()?;
            let files = &value["data"]["node"]["files"];
            let nodes = files["nodes"].as_array()?;
            for node in nodes {
                if node["path"].as_str()?.starts_with(".github/workflows/") {
                    return Some(true);
                }
            }
            match files["pageInfo"]["hasNextPage"].as_bool()? {
                false => return Some(false),
                true => cursor = files["pageInfo"]["endCursor"].clone(),
            }
        }
        None
    }
}

impl<T: QueryTransport> ReadinessReader for GithubClient<T> {
    fn action_observation(
        &self,
        repo: &RemoteRepository,
        number: u64,
    ) -> Result<Observation, ConnectionError> {
        let name = crate::storage::canonical_repository(&repo.name)
            .map_err(|_| ConnectionError::InvalidRepository)?;
        let (owner, name_part) = name
            .split_once('/')
            .ok_or(ConnectionError::InvalidRepository)?;
        let query = r#"query($owner:String!,$name:String!,$number:Int!){
          viewer { databaseId }
          repository(owner:$owner,name:$name) {
            databaseId viewerPermission viewerDefaultMergeMethod mergeCommitAllowed rebaseMergeAllowed squashMergeAllowed
            pullRequest(number:$number) {
              id fullDatabaseId baseRefOid baseRefName headRefOid isDraft state mergeStateStatus mergeable reviewDecision isInMergeQueue isMergeQueueEnabled
              author { ... on User { databaseId } ... on Bot { databaseId } }
              headRepository { databaseId }
              mergedBy { ... on User { databaseId } ... on Bot { databaseId } } mergedAt mergeCommit { oid }
              baseRef { branchProtectionRule {
                requiresApprovingReviews requiredApprovingReviewCount requiresCodeOwnerReviews
                requiresConversationResolution requiresStatusChecks requiresStrictStatusChecks requiredStatusCheckContexts
              }}
              commits(last:1) { nodes { commit { oid statusCheckRollup { state contexts(first:100) {
                totalCount pageInfo { hasNextPage } nodes { __typename
                  ... on CheckRun { name status conclusion databaseId checkSuite { app { slug } } }
                  ... on StatusContext { context state }
                }
              }}}}}
              reviewThreads(first:100) { totalCount pageInfo { hasNextPage } nodes {
                id isResolved isOutdated resolvedBy { login }
                comments(first:100) { totalCount pageInfo { hasNextPage } nodes { fullDatabaseId body updatedAt path line originalLine author { login ... on User { databaseId } ... on Bot { databaseId } } originalCommit { oid } } }
              }}
            }
          }
        }"#;
        let value = self.graph(
            query,
            json!({"owner":owner,"name":name_part,"number":number}),
        )?;
        let repository = &value["repository"];
        if id(&repository["databaseId"])? != repo.id {
            return Err(ConnectionError::RepositoryChanged);
        }
        let pull = &repository["pullRequest"];
        let head = super::metadata::sha(&pull["headRefOid"])?;
        let commits = pull["commits"]["nodes"]
            .as_array()
            .ok_or(ConnectionError::IncompleteRead)?;
        if commits.len() != 1 || commits[0]["commit"]["oid"].as_str() != Some(&head) {
            return Err(ConnectionError::RevisionChanged);
        }
        let rollup = &commits[0]["commit"]["statusCheckRollup"];
        let protection = pull
            .get("baseRef")
            .and_then(|r| r.get("branchProtectionRule"))
            .ok_or(ConnectionError::IncompleteRead)?;
        let check_contexts = if rollup.is_null() {
            Vec::new()
        } else {
            complete(&rollup["contexts"])?.clone()
        };
        let mut missing_required = false;
        if !protection.is_null() {
            for field in [
                "requiresApprovingReviews",
                "requiresCodeOwnerReviews",
                "requiresConversationResolution",
                "requiresStatusChecks",
                "requiresStrictStatusChecks",
            ] {
                boolean(&protection[field])?;
            }
            if protection["requiresStatusChecks"] == true
                && protection["requiredStatusCheckContexts"]
                    .as_array()
                    .is_some_and(|required| {
                        required.iter().any(|name| {
                            !check_contexts
                                .iter()
                                .any(|c| c["name"] == *name || c["context"] == *name)
                        })
                    })
            {
                missing_required = true;
            }
            let review_count_complete = match protection.get("requiredApprovingReviewCount") {
                Some(Value::Null) => protection["requiresApprovingReviews"] == false,
                Some(count) => count.as_u64().is_some(),
                None => false,
            };
            if !review_count_complete
                || protection["requiredStatusCheckContexts"]
                    .as_array()
                    .is_none_or(|values| values.iter().any(|v| v.as_str().is_none()))
            {
                return Err(ConnectionError::IncompleteRead);
            }
        }
        if !matches!(pull.get("reviewDecision"), Some(Value::Null))
            && !matches!(
                pull["reviewDecision"].as_str(),
                Some("APPROVED" | "CHANGES_REQUESTED" | "REVIEW_REQUIRED")
            )
        {
            return Err(ConnectionError::IncompleteRead);
        }
        let mut threads = Vec::new();
        for thread in complete(&pull["reviewThreads"])? {
            threads.push(HumanThread {
                id: text(&thread["id"])?,
                resolved: boolean(&thread["isResolved"])?,
                outdated: boolean(&thread["isOutdated"])?,
                resolved_by: thread["resolvedBy"]["login"].as_str().map(str::to_string),
                comments: complete(&thread["comments"])?.clone(),
            });
        }
        let method = match repository["viewerDefaultMergeMethod"].as_str() {
            Some("MERGE") if repository["mergeCommitAllowed"] == true => Some(MergeMethod::Merge),
            Some("REBASE") if repository["rebaseMergeAllowed"] == true => Some(MergeMethod::Rebase),
            Some("SQUASH") if repository["squashMergeAllowed"] == true => Some(MergeMethod::Squash),
            _ => None,
        };
        let reviews = self.action_reviews(repo, number)?;
        let comments = self.top_comments(repo, number)?;
        let base_name = text(&pull["baseRefName"])?;
        let mut rules_url = url::Url::parse(&format!(
            "https://api.github.com/repos/{name}/rules/branches/"
        ))
        .map_err(|_| ConnectionError::InvalidRepository)?;
        rules_url
            .path_segments_mut()
            .map_err(|_| ConnectionError::InvalidRepository)?
            .pop_if_empty()
            .push(&base_name);
        let (merge_rules,merge_rules_error)=match self.read(rules_url.path()){
            Ok((rules,response)) if !response.headers.contains_key("link") && rules.as_array()
                .is_some_and(|r|r.len()<=1000&&r.iter().all(|rule|rule["type"].as_str().is_some()))=>(rules.as_array().cloned(),None),
            Ok(_)=>(None,Some("Active repository merge rules were incomplete or unsupported; direct merge is unavailable.".into())),
            Err(error @ (ConnectionError::RateLimited|ConnectionError::RateLimitedAfter(_)|ConnectionError::RateLimitedWithContext { .. }|ConnectionError::Network
                |ConnectionError::Timeout|ConnectionError::ProviderFailure|ConnectionError::ProviderFailureAfter(_)))=>return Err(error),
            Err(error)=>(None,Some(format!("Active repository merge rules are unavailable ({error:?}); approval eligibility remains separate."))),
        };
        // The shared CI rule judges the contexts alone, never the rollup state: a
        // superseded cancelled run is excused, and an empty legacy combined status
        // (`pending`, no statuses) holds nothing (#389).
        let checks = if missing_required {
            Some("MISSING_REQUIRED".into())
        } else if check_contexts.is_empty() {
            None
        } else {
            let signals: Vec<_> = check_contexts
                .iter()
                .map(crate::provider::ci::context_signal)
                .collect();
            Some(
                if check_contexts
                    .iter()
                    .all(|c| matches!(c["__typename"].as_str(), Some("CheckRun" | "StatusContext")))
                    && crate::provider::ci::verdict(&signals)
                        == crate::provider::ci::CiVerdict::Green
                {
                    "SUCCESS".into()
                } else {
                    "NONPASSING".into()
                },
            )
        };
        // Either source alone means a direct merge would be refused.
        let merge_queue = boolean(&pull["isMergeQueueEnabled"])?
            || merge_rules
                .as_ref()
                .is_some_and(|rules| rules.iter().any(|r| r["type"] == "merge_queue"));
        let observation = Observation {
            write_capability: false,
            node_id: text(&pull["id"])?,
            repository_id: repo.id.clone(),
            pull_request_id: id(&pull["fullDatabaseId"])?,
            account_id: id(&value["viewer"]["databaseId"])?,
            author_id: id(&pull["author"]["databaseId"])?,
            head_repository_id: match pull.get("headRepository") {
                Some(Value::Null) => None,
                Some(repo) => Some(id(&repo["databaseId"])?),
                None => return Err(ConnectionError::IncompleteRead),
            },
            head,
            base: super::metadata::sha(&pull["baseRefOid"])?,
            base_name,
            merge_rules,
            merge_rules_error,
            state: text(&pull["state"])?,
            draft: boolean(&pull["isDraft"])?,
            permission: text(&repository["viewerPermission"])?,
            mergeable: text(&pull["mergeable"])?,
            merge_state: text(&pull["mergeStateStatus"])?,
            review_decision: pull["reviewDecision"].as_str().map(str::to_string),
            in_merge_queue: boolean(&pull["isInMergeQueue"])?,
            merge_queue,
            method,
            checks,
            check_contexts,
            protection: protection.clone(),
            threads,
            reviews,
            comments,
            merged_by: pull["mergedBy"]["databaseId"]
                .as_u64()
                .map(|n| n.to_string()),
            merged_at: timestamp(&pull["mergedAt"])?,
            merge_commit: if pull["mergeCommit"].is_null() {
                None
            } else {
                Some(super::metadata::sha(&pull["mergeCommit"]["oid"])?)
            },
            // GitHub refuses self-approval.
            author_may_approve: false,
        };
        if serde_json::to_vec(&observation)
            .map_err(|_| ConnectionError::InvalidResponse)?
            .len()
            > 1024 * 1024
        {
            return Err(ConnectionError::LimitExceeded);
        }
        Ok(observation)
    }

    fn action_reviews(
        &self,
        repo: &RemoteRepository,
        number: u64,
    ) -> Result<Vec<ProviderReview>, ConnectionError> {
        self.reviews(repo, number)
    }
}

impl<T: Transport> GithubClient<T> {
    fn reviews(
        &self,
        repo: &RemoteRepository,
        number: u64,
    ) -> Result<Vec<ProviderReview>, ConnectionError> {
        let name = crate::storage::canonical_repository(&repo.name)
            .map_err(|_| ConnectionError::InvalidRepository)?;
        self.pages_limited(
            &format!("/repos/{name}/pulls/{number}/reviews?per_page=100&page=1"),
            1000,
        )?
        .iter()
        .map(|v| {
            Ok(ProviderReview {
                id: id(&v["id"])?,
                actor_id: id(&v["user"]["id"])?,
                head: super::metadata::sha(&v["commit_id"])?,
                state: text(&v["state"])?,
                body: v["body"]
                    .as_str()
                    .ok_or(ConnectionError::InvalidResponse)?
                    .into(),
                submitted_at: timestamp(&v["submitted_at"])?,
            })
        })
        .collect()
    }
}

impl<T: MutationTransport + QueryTransport> ReviewerOutcome for GithubClient<T> {
    fn approve_exact(
        &self,
        repo: &RemoteRepository,
        number: u64,
        account: &str,
        head: &str,
        body: &str,
    ) -> Result<Receipt, WriteFailure> {
        let name = crate::storage::canonical_repository(&repo.name).map_err(|e| WriteFailure {
            failure: Failure::permanent(e),
            uncertain: false,
        })?;
        // Idempotent against the provider: an approval this account already
        // gave on this head (a lost response, a reopened PR whose local
        // evidence is gone) is the receipt; nothing is posted twice.
        let existing = self.reviews(repo, number).map_err(|e| WriteFailure {
            failure: e.into(),
            uncertain: false,
        })?;
        if let Some(review) = existing
            .iter()
            .find(|r| r.actor_id == account && r.head == head && r.state == "APPROVED")
        {
            return Ok(Receipt {
                id: review.id.clone(),
                actor_id: account.into(),
                head: head.into(),
                action: Action::Approve,
                merge_commit: None,
            });
        }
        let response = self
            .transport
            .send_mutation(
                &format!("/repos/{name}/pulls/{number}/reviews"),
                Request::Post(json!({"event":"APPROVE","commit_id":head,"body":body})),
            )
            .map_err(WriteFailure::from)?;
        if response.status != 200 && response.status != 201 {
            let uncertain = !(400..500).contains(&response.status) || response.status == 408;
            return Err(WriteFailure {
                failure: parse_response(response)
                    .err()
                    .map(Failure::from)
                    .unwrap_or_else(|| Failure::permanent("GitHub did not confirm approval.")),
                uncertain,
            });
        }
        let parsed = (|| {
            let v: Value = serde_json::from_slice(&response.body)
                .map_err(|_| ConnectionError::InvalidResponse)?;
            if v["state"] != "APPROVED"
                || v["body"].as_str() != Some(body)
                || v["commit_id"].as_str() != Some(head)
                || id(&v["user"]["id"])? != account
                || timestamp(&v["submitted_at"])?.is_none()
            {
                return Err(ConnectionError::InvalidResponse);
            }
            Ok(Receipt {
                id: id(&v["id"])?,
                actor_id: account.into(),
                head: head.into(),
                action: Action::Approve,
                merge_commit: None,
            })
        })();
        parsed.map_err(|e: ConnectionError| WriteFailure {
            failure: e.into(),
            uncertain: true,
        })
    }

    fn merge_exact(
        &self,
        observation: &Observation,
        request_id: &str,
    ) -> Result<Receipt, WriteFailure> {
        if observation.merge_queue {
            return self.enqueue_exact(observation, request_id);
        }
        let method = observation.method.as_ref().ok_or_else(|| WriteFailure {
            failure: Failure::permanent("Provider merge method unavailable."),
            uncertain: false,
        })?;
        let query="mutation($input:MergePullRequestInput!){mergePullRequest(input:$input){clientMutationId pullRequest{id headRefOid merged mergedAt mergedBy{... on User{databaseId} ... on Bot{databaseId}} mergeCommit{oid}}}}";
        let response=self.transport.send_mutation("/graphql",Request::Post(json!({"query":query,"variables":{"input":{
            "pullRequestId":observation.node_id,"expectedHeadOid":observation.head,"mergeMethod":method,"clientMutationId":request_id
        }}}))).map_err(WriteFailure::from)?;
        let (value, response) = parse_response(response).map_err(|e| WriteFailure {
            failure: e.into(),
            uncertain: true,
        })?;
        if let Some(mut failure) = mutation_errors(&value, "mergePullRequest") {
            let scopes = response.headers.get("x-oauth-scopes").map(String::as_str);
            self.type_missing_workflow_scope(&mut failure, scopes, &observation.node_id);
            return Err(failure);
        }
        let parsed = (|| {
            let data = &value["data"]["mergePullRequest"];
            let p = &data["pullRequest"];
            if data["clientMutationId"].as_str() != Some(request_id)
                || p["id"].as_str() != Some(&observation.node_id)
                || p["merged"] != true
                || p["headRefOid"].as_str() != Some(&observation.head)
                || id(&p["mergedBy"]["databaseId"])? != observation.account_id
                || timestamp(&p["mergedAt"])?.is_none()
            {
                return Err(ConnectionError::InvalidResponse);
            }
            Ok(Receipt {
                id: observation.node_id.clone(),
                actor_id: observation.account_id.clone(),
                head: observation.head.clone(),
                action: Action::Merge,
                merge_commit: Some(super::metadata::sha(&p["mergeCommit"]["oid"])?),
            })
        })();
        parsed.map_err(|e: ConnectionError| WriteFailure {
            failure: e.into(),
            uncertain: true,
        })
    }
}

impl<T: MutationTransport + QueryTransport> GithubClient<T> {
    /// Merge on a merge-queue base: enqueue the pinned head. The receipt is the
    /// queue entry; the merge itself is observed later (`EffectState::Queued`).
    fn enqueue_exact(
        &self,
        observation: &Observation,
        request_id: &str,
    ) -> Result<Receipt, WriteFailure> {
        let query = "mutation($input:EnqueuePullRequestInput!){enqueuePullRequest(input:$input){clientMutationId mergeQueueEntry{id state pullRequest{id headRefOid isInMergeQueue}}}}";
        let response = self
            .transport
            .send_mutation(
                "/graphql",
                Request::Post(json!({"query":query,"variables":{"input":{
                    "pullRequestId":observation.node_id,"expectedHeadOid":observation.head,"clientMutationId":request_id
                }}})),
            ).map_err(WriteFailure::from)?;
        let (value, response) = parse_response(response).map_err(|e| WriteFailure {
            failure: e.into(),
            uncertain: true,
        })?;
        if let Some(mut failure) = mutation_errors(&value, "enqueuePullRequest") {
            let scopes = response.headers.get("x-oauth-scopes").map(String::as_str);
            self.type_missing_workflow_scope(&mut failure, scopes, &observation.node_id);
            return Err(failure);
        }
        let parsed = (|| {
            let data = &value["data"]["enqueuePullRequest"];
            let entry = &data["mergeQueueEntry"];
            let p = &entry["pullRequest"];
            if data["clientMutationId"].as_str() != Some(request_id)
                || p["id"].as_str() != Some(&observation.node_id)
                || p["headRefOid"].as_str() != Some(&observation.head)
                || !matches!(
                    entry["state"].as_str(),
                    Some("QUEUED" | "AWAITING_CHECKS" | "MERGEABLE" | "LOCKED")
                )
            {
                return Err(ConnectionError::InvalidResponse);
            }
            Ok(Receipt {
                id: text(&entry["id"])?,
                actor_id: observation.account_id.clone(),
                head: observation.head.clone(),
                action: Action::Merge,
                merge_commit: None,
            })
        })();
        parsed.map_err(|e: ConnectionError| WriteFailure {
            failure: e.into(),
            uncertain: true,
        })
    }
}

#[cfg(test)]
mod complete_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_further_page_is_a_limit_but_a_count_mismatch_is_incomplete() {
        let more = json!({"totalCount": 101, "pageInfo": {"hasNextPage": true}, "nodes": [{}]});
        assert_eq!(complete(&more), Err(ConnectionError::LimitExceeded));
        let short = json!({"totalCount": 2, "pageInfo": {"hasNextPage": false}, "nodes": [{}]});
        assert_eq!(complete(&short), Err(ConnectionError::IncompleteRead));
        let whole = json!({"totalCount": 1, "pageInfo": {"hasNextPage": false}, "nodes": [{}]});
        assert_eq!(complete(&whole).map(Vec::len), Ok(1));
    }
}
