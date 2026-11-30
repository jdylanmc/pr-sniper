// Packet exits and host progress: icons and short labels, no prose.
export type ExitName =
  | "leave_comments"
  | "ready_for_human"
  | "wait"
  | "approve_pull_request"
  | "approve_and_merge"
  | "panic_exit"
  | "submit_report"
  | "lgtm";

export type Progress =
  | "approving"
  | "merging"
  | "merge_pending_behind_base"
  | "merge_pending_conflicts"
  | "merge_pending_stack"
  | "publishing";

const paths = {
  comment: "M4 5h16v11H9l-5 4V5Z",
  hand: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18Zm-4 9 3 3 5-6",
  approve: "M5 12.5 10 17.5 19 7",
  merge: "M6 3v12m0 0a3 3 0 1 0 .01 0M18 9a3 3 0 1 0 .01 0M18 12c0 3-3 3-12 3",
  panic: "M12 3 2 20h20L12 3Zm0 6v5m0 3v.5",
  report: "M7 3h7l5 5v13H7V3Zm7 0v5h5M10 13h6m-6 4h6",
};

export const exitPresentation: Record<ExitName, [string, string]> = {
  leave_comments: ["Comments", paths.comment],
  ready_for_human: ["Ready", paths.hand],
  wait: ["Wait", "M12 7v5l3 2M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18"],
  approve_pull_request: ["Approve", paths.approve],
  approve_and_merge: ["Approve + merge", paths.merge],
  panic_exit: ["Panic", paths.panic],
  submit_report: ["Report", paths.report],
  lgtm: ["LGTM", paths.approve],
};

export const waitLabels = {
  ci: "Waiting on CI",
  draft: "Waiting on draft",
  required_reviews: "Waiting on reviews",
};
// Why a signed-off PR is out of Ready (`Item.hold`): not mergeable right now.
export type Hold =
  | "draft"
  | "conflicts"
  | "changes_requested"
  | "ci_failed"
  | "behind_base"
  | "stack";
export const holdLabels: Record<Hold, string> = {
  draft: "Waiting for author \u00b7 draft",
  conflicts: "Waiting for author \u00b7 conflicts",
  changes_requested: "Waiting for author \u00b7 changes requested",
  ci_failed: "Waiting for author \u00b7 CI failed",
  behind_base: "Waiting for author \u00b7 behind base",
  // The PRs below it in its GitHub stack merge first (`Item.hold_on`).
  stack: "Waiting for stack",
};
// Running row states: external waits, and held PRs as `held_<hold>`.
export const waitingStates: Record<string, string> = {
  waiting_on_ci: waitLabels.ci,
  waiting_on_draft: waitLabels.draft,
  waiting_on_reviews: waitLabels.required_reviews,
  ...Object.fromEntries(
    Object.entries(holdLabels).map(([hold, label]) => [`held_${hold}`, label]),
  ),
};

export const progressPresentation: Record<Progress, [string, string]> = {
  approving: ["Approving", paths.approve],
  merging: ["Merging", paths.merge],
  merge_pending_behind_base: [
    "Approved \u2014 merge pending (behind base)",
    paths.merge,
  ],
  merge_pending_conflicts: [
    "Approved \u2014 merge pending (conflicts)",
    paths.merge,
  ],
  merge_pending_stack: ["Approved \u2014 merge pending (stack)", paths.merge],
  publishing: ["Publishing", paths.comment],
};

export function svg(path: string) {
  return `<svg class="panel-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="${path}"/></svg>`;
}

// Spinner-free progress chip: icon + label.
export function progressChip(progress: Progress): HTMLElement {
  const [label, path] = progressPresentation[progress];
  const chip = document.createElement("span");
  chip.className = "queue-progress";
  chip.dataset.queueProgress = progress;
  chip.innerHTML = svg(path);
  chip.append(label);
  return chip;
}
