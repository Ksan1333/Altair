# Altair Personal AI Implementation Roadmap

- Version: 1.0-draft
- Date: 2026-12-03
- Status: Proposed sequence; no implementation approval implied.
- Parent: AI_ARCHITECTURE.md

## 1. Guiding rule

Build reliable delegation before broad autonomy. Do not add distributed compute or many integrations while task execution, verification, privacy, and cancellation are still unreliable.

The current repository already contains the M0-M4 foundation: the Rust core, Tauri/React interface, OpenCode execution, task planning and verification, spending/time limits, memory, notifications, voice, and Vega access. This roadmap extends that baseline; it does not restart it.

## 2. Milestones

### P0 — Baseline and reliability audit

Goal: establish the actual current state before changing architecture.

Work:
- Record current main commit and application version.
- Run the documented check command on the target development PC.
- Reproduce the reported tool-call parsing/execution failure, if still present.
- Trace request → model response → tool call → tool result → final response.
- Verify that empty output, unchanged worktree, failed command, timeout, and cancelled task cannot be marked completed.
- Audit current task state transitions and retry limits.
- Confirm existing M4 memory and proactive notification behavior against APP_SPECIFICATION.md.

Acceptance:
- Reproducible test for each failure case.
- No false-success completion.
- Existing checks pass.
- Known gaps documented with severity and file references.

### P1 — Task contract and execution observability

Goal: every task has a bounded scope and verifiable outcome.

Work:
- Define a task contract using existing task and settings structures where possible.
- Add correlation IDs across planner, OpenCode, tool calls, verifier, and notification.
- Persist tool invocation status and evidence references.
- Add explicit partial-completion reporting.
- Add cancellation and idempotency rules for tool operations.
- Preserve existing worktree, approval, budget, and credential controls.

Acceptance:
- Task can be reconstructed from audit metadata.
- Failed/empty/no-op model responses cannot report success.
- Retry behavior is bounded and tested.
- No duplicate side effect on safe retry.

### P2 — Personal task skills and tool gateway

Goal: move beyond coding while reusing the same reliable executor.

Initial task families:
- Read-only research and source-backed summaries.
- Document and report drafting.
- Local file search and organization proposals.
- Existing Git and code workflows.
- Checklist generation and repeatable work procedures.

Then, only after approval flows are stable:
- Calendar read and draft creation.
- Email read and draft creation.
- Browser workflows in an isolated profile.

Acceptance:
- Every skill has an input schema, permission declaration, expected output, and verifier.
- Read-only integrations are tested before write access.
- A failed integration does not corrupt task state.

### P3 — Proactive Engine v1

Goal: useful, low-noise, evidence-backed suggestions.

Work:
- Formalize event sources already available in Altair.
- Add event deduplication, rate limits, quiet hours, and daily digest.
- Add proposal records with evidence, confidence, and expected benefit.
- Add accept/reject/snooze feedback.
- Start with observe and inform levels; do not autonomously execute new action types.

Acceptance:
- No duplicate notification for the same event.
- Every proposal cites a source and explains why it matters.
- User can mute a source or proposal category.
- False-positive rate is measured.

### P4 — Controlled personal automation

Goal: allow the user to grant standing permission for specific low-risk tasks.

Work:
- Permission profiles per task family and resource scope.
- Dry-run preview and rollback where possible.
- Idempotency and post-action verification.
- Approval required for sends, deletes, publishing, purchases, external disclosure, and irreversible actions.

Acceptance:
- Automation cannot exceed its declared scope.
- Revocation stops future actions.
- Every automatic action is visible in history.
- Uncertain outcomes stop and ask.

### P5 — Model Router and evaluation

Goal: select models by measured capability and policy, not assumptions.

Work:
- Reconcile the existing proposal's G-1 through G-10 with the actual current implementation.
- Preserve the confirmed 3+2 repair policy and approval before upper-model escalation.
- Add model capability probes for tools, vision, context, structured output, and reliability.
- Add deterministic router in shadow mode first.
- Record chosen and rejected candidates, reasons, cost, and outcome.
- Build synthetic evaluation cases and fake upstream tests.

Acceptance:
- Shadow mode does not change current execution.
- No unknown model capability is treated as supported.
- Router does not bypass privacy, cost, or approval gates.
- Evaluation uses synthetic or approved data only.

### P6 — Personal context and workflow learning

Goal: learn repeatable procedures without turning all history into memory.

Work:
- Improve memory provenance, confidence, expiry, and supersession.
- Identify repeated user-approved workflows.
- Suggest reusable skills/checklists.
- Let the user review and approve a workflow before it becomes automation.

Acceptance:
- User can inspect and correct each saved workflow.
- Sensitive and local-only data is excluded from external processing.
- Workflow execution is limited by the task contract.

### P7 — User-owned distributed compute

Goal: use additional machines only when the single-PC system has a measurable bottleneck.

Work:
- Worker identity, health checks, resource advertisement, job leases, artifact hashes, cancellation, and revocation.
- Start with a second machine owned by the user.
- Use synthetic tasks first.
- Keep Deneb completely outside the network.

Acceptance:
- Worker failure does not corrupt or duplicate task side effects.
- Data class is enforced before dispatch.
- Returned artifacts are independently verified.
- Worker can be revoked and quarantined.

### P8 — Deneb and Vega boundary validation

Goal: validate the separate Deneb product boundary and the Vega control surface.

Work:
- Document Deneb's separate storage, credentials, network, and OS boundary.
- Add isolation tests at process, filesystem, and network layers.
- Keep Vega as remote UI to Altair in the first release.
- Consider Vega standalone inference only as a separately scoped future feature.

Acceptance:
- No automatic Altair/Deneb data or control path exists.
- Vega device revocation works.
- Tailscale remains the only remote access path for Altair.

## 3. Priority order

| Priority | Milestone | Why |
|---|---|---|
| P0 | Reliability audit | Existing failures invalidate all higher-level autonomy |
| P1 | Task contract and observability | Makes actions bounded and auditable |
| P2 | Personal task skills | Delivers immediate value beyond coding |
| P3 | Proactive Engine v1 | Enables useful suggestions |
| P4 | Controlled automation | Converts suggestions into safe delegated work |
| P5 | Model Router and evaluation | Improves cost and capability after evidence exists |
| P6 | Workflow learning | Builds continuity and personalization |
| P7 | Distributed compute | Adds complexity only when needed |
| P8 | Deneb/Vega boundary validation | Confirms the product separation and mobile access model |

## 4. Release gates

Do not advance a milestone because the code compiles alone. Each milestone requires:
- Automated tests
- Manual acceptance on the target Windows PC
- A documented failure and rollback path
- Updated APP_SPECIFICATION.md and CHANGELOG.md
- User-visible status that distinguishes implemented, tested, and pending

## 5. Not in the first implementation wave

- Autonomous email sending.
- Autonomous purchases or financial transactions.
- Public/volunteer compute workers.
- Model self-training on private conversations.
- Automatic model promotion/demotion based on a small sample.
- Deneb integration.
- Vega standalone AI.
- Full desktop surveillance or indiscriminate activity recording.

## 6. Definition of done for the first useful Personal AI release

A first release can be called useful when it can:
1. Reliably complete a bounded code task and verify it.
2. Search and summarize permitted information with sources.
3. Draft a document or message from approved context.
4. Track a user-defined task and remind at the right time.
5. Detect one or more meaningful changes in approved sources.
6. Propose a concrete next action with evidence.
7. Create a draft or isolated workspace for an approved task.
8. Report completion, partial completion, or failure honestly.
9. Preserve privacy destination and approval rules end-to-end.
