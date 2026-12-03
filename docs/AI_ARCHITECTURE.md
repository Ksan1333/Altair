# Altair Personal AI Architecture

- Version: 1.0-draft
- Date: 2026-12-03
- Status: Design baseline for review; no runtime code changes are included in this commit.
- Repository baseline: main branch at the time of design
- Related documents: AI_ARCHITECTURE_PROPOSAL.md, APP_SPECIFICATION.md, DISTRIBUTED_COMPUTING.md, PRIVACY_AND_SECURITY.md, IMPLEMENTATION_ROADMAP.md

## 1. Product definition

Altair is a personal AI operating system: a locally controlled coordinator that understands the user's goals and context, plans work, delegates to suitable models and tools, verifies outcomes, remembers approved context, and proactively proposes useful next actions.

The goal is not AGI and not an unrestricted autonomous agent. The goal is dependable delegation of recurring personal tasks with explicit permissions, observable execution, and measurable reliability.

The product should evolve from:
1. An assistant that responds to requests.
2. An agent that completes bounded tasks.
3. A personal operator that monitors approved sources and proposes actions.
4. A trusted assistant that can autonomously complete low-risk, reversible tasks within user-defined limits.

Success is measured by completed useful tasks, low correction rate, time saved, predictable cost, and user trust—not by the number of agents or models.

## 2. Product boundaries and decisions

### 2.1 System roles

| System | Role | Connectivity |
|---|---|---|
| Altair | Main personal AI coordinator on the Windows PC | May use approved external APIs and tools |
| Vega | Smartphone interface for Altair | Connects to Altair through the existing private Tailscale path |
| Deneb | Separate, fully local AI environment | No network or data exchange with Altair |
| OpenCode | Existing coding executor | Remains the coding work engine in the initial architecture |
| Local model runtime | Local inference provider | Runtime choice remains an implementation decision; do not silently switch Ollama/llama.cpp |

Deneb is a separate product boundary, not a worker in Altair's distributed network. It must not share databases, credentials, memory, processes, or network access with Altair. Any future intentional transfer must be a manual export/import performed outside an automatic integration path.

Vega is a remote control and presentation surface for Altair, not an independent mobile agent in this baseline. Local standalone AI on Vega is a future optional capability and is not required for the first implementation.

### 2.2 Confirmed policy choices

- External paid APIs are disabled by default. A paid provider or higher-cost model may be used only within configured limits and after the required approval.
- Free services are optional fallbacks, never assumed to be stable or capable.
- Local-only repositories and conversations must never be routed to external models.
- The existing 3+2 repair policy is preserved: normal model up to three repair attempts after the initial execution; then ask for approval; after approval, the upper model may make up to two attempts. No silent escalation.
- DeepSeek Flash remains the normal implementation model; DeepSeek V4 Pro is for design, reasoning, and difficult analysis; Kimi remains primarily for image tasks for now.
- Model selection must consider privacy, capability, health, budget, and task type. The LLM itself must not override those gates.
- Existing worktree isolation, command approvals, credential storage, spending limits, audit records, and verification are retained.
- Self-improvement produces proposals only. It does not autonomously change production prompts, policies, models, or code.

### 2.3 Non-goals for this design

- AGI, human-level general intelligence, or unrestricted self-directed behavior.
- Autonomous financial transactions, purchases, legal submissions, or irreversible account changes.
- Replacing OpenCode before a demonstrated technical need.
- Sending private work code or secrets to external services.
- Making every model or every device part of a single shared memory pool.
- Using distributed compute to conceal activity from service providers or evade provider policies. Privacy is achieved through data minimization, encryption, local processing, and explicit consent—not evasion.

## 3. Core architecture

Altair remains a Windows desktop application built around the existing Rust core, Tauri shell, React/TypeScript UI, SQLite database, OpenCode integration, local services, and Tailscale access path.

The new architecture adds capabilities around the existing core rather than replacing it.

### 3.1 Logical components

| Component | Responsibility | Must be deterministic? |
|---|---|---|
| Task Intake | Accept text, voice, scheduled events, and approved system events | Yes |
| Context Builder | Retrieve only relevant memory, tasks, project state, and permitted source data | Yes, with ranked retrieval |
| Intent Classifier | Classify request type, risk, complexity, privacy class, and required capabilities | Prefer deterministic rules; model may suggest, policy validates |
| Planner | Break goals into bounded steps and define completion evidence | Model-assisted |
| Policy Engine | Enforce permissions, privacy, budget, time, and approval requirements | Yes |
| Model Router | Select a capable and permitted model | Yes |
| Orchestrator | Manage task state, retries, cancellation, and delegation | Yes |
| Tool Gateway | Execute browser, files, Git, calendar, mail, and other integrations | Yes, allowlisted |
| Verifier | Confirm results using command output, API state, diffs, or source records | Yes |
| Memory Manager | Store, retrieve, correct, and expire user-approved memory | Yes for writes and deletion |
| Proactive Engine | Detect relevant changes and generate proposals | Event/rule-driven, model-assisted |
| Evaluator | Measure success, latency, cost, retries, and user corrections | Yes |
| Notification Service | Deliver concise notices through PC and Vega | Yes |

### 3.2 Request lifecycle

1. Receive a request or an allowed event.
2. Resolve identity, source, privacy destination, and current permissions.
3. Retrieve the minimum relevant context.
4. Classify the task and its risk.
5. Produce a plan with explicit expected outputs and verification steps.
6. Evaluate policy, budget, capabilities, and approval requirements.
7. Select a model and tools.
8. Execute in a bounded task context.
9. Verify using independent evidence.
10. If verification fails, retry within the approved attempt budget or stop and ask.
11. Present a concise report: completed, not completed, evidence, changed files/data, cost, and remaining risks.
12. Offer memory updates or save only approved durable facts.

A model statement such as “done” is never proof of completion. Completion requires verifier evidence.

### 3.3 Task state machine

The orchestrator should use explicit states, compatible with the existing task system:

- queued
- classifying
- planning
- approval_required
- running
- verifying
- waiting_for_user
- completed
- failed
- cancelled
- paused

Every transition records timestamp, actor, reason, and correlation ID. A task must not be marked completed if it produced no expected output or failed verification.

### 3.4 Task contract

Every delegated task should have a machine-readable contract containing:

- Goal and user-visible description
- Input references and permitted context
- Privacy destination: open, norecord, or local
- Risk class and required approvals
- Allowed tools and allowed target resources
- Model capability requirements
- Budget and time limits
- Expected artifacts or state changes
- Verification procedure and pass criteria
- Retry policy
- Cancellation behavior
- Audit and retention policy

The task contract is the boundary between planning and execution. A model may propose changes to a plan, but the orchestrator must revalidate the contract before execution.

## 4. Personal context and memory

Memory is not a transcript dump. It is a curated, searchable set of facts and project context with provenance and lifecycle controls.

### 4.1 Memory categories

- Profile preferences: durable interaction and workflow preferences.
- Goals: user-defined goals, constraints, and target dates.
- Projects: architecture, decisions, status, and unresolved questions.
- Procedures: repeatable workflows and checklists.
- Commitments: tasks and promises the user explicitly wants tracked.
- Episodic references: selected prior events needed for continuity.

### 4.2 Memory record fields

Each memory record should include:
- Stable ID
- Category
- Content
- Source reference
- Created and updated timestamps
- Confidence and evidence
- Sensitivity classification
- Retention/expiry policy
- User confirmation status
- Superseded-by reference, if corrected

Do not store credentials, authentication tokens, payment details, or unnecessary sensitive information. Do not infer sensitive personal attributes.

### 4.3 Memory rules

- User-directed remember/forget commands take precedence.
- Inferred memory candidates require review or a clearly reversible confirmation flow.
- Corrections supersede old facts; do not silently preserve contradictory values as equally current.
- Retrieval must include only relevant records and should expose when memory materially influenced a recommendation.
- Memory must respect the source's privacy destination. Local-only content never enters an external prompt.
- Deneb memory is entirely separate.

## 5. Proactive assistance

Proactive behavior is the main step beyond a request-response coding agent.

### 5.1 Event sources

Start with sources Altair already understands:
- Task deadlines and task-state changes
- Work completion, failure, and approval requests
- Repository status, uncommitted changes, and release reminders
- Budget and provider health
- User-defined schedules and reminders
- User-created goals and recurring procedures

Later integrations may include calendar, email, browser bookmarks, documents, and selected desktop events. Each source requires an explicit connection and permission.

### 5.2 Proactive pipeline

1. Event collector receives a permitted event.
2. Deduplicator and rate limiter suppress repeated signals.
3. Rule engine determines whether the event matches a user-defined or product rule.
4. Context Builder retrieves only relevant information.
5. Relevance scorer estimates urgency, usefulness, confidence, and interruption cost.
6. Planner creates a proposed action with evidence and expected benefit.
7. Policy Engine determines whether to notify, draft, or execute.
8. Notification Service delivers the proposal.
9. User feedback (accept, reject, dismiss, snooze) updates future ranking.

### 5.3 Proactive behavior levels

- Level 0 — Observe: collect permitted state without notifying.
- Level 1 — Inform: send factual alerts.
- Level 2 — Recommend: propose a next action with reasons.
- Level 3 — Prepare: create drafts, plans, or reversible workspaces.
- Level 4 — Execute bounded actions: only for allowlisted, reversible tasks with explicit standing permission.

Default new integrations to Level 0 or Level 1. Raise autonomy only after the user explicitly configures it.

### 5.4 Notification quality

A notification should include:
- What changed
- Why it matters
- Evidence/source and timestamp
- Suggested next action
- Whether Altair has already acted
- A one-step accept, reject, or snooze path

Use quiet hours, per-source frequency caps, duplicate suppression, and a daily digest. Do not notify merely because an agent has generated an idea.

## 6. Tool and integration architecture

All external actions go through a Tool Gateway. Models never receive raw unrestricted access to the host environment.

Each tool definition must declare:
- Tool name and version
- Read/write classification
- Allowed resource scopes
- Input schema and validation
- Required permission
- Whether user confirmation is mandatory
- Timeout and cancellation behavior
- Idempotency support
- Audit event format
- Verification method

Initial tool order:
1. Existing repository and OpenCode tools.
2. Local file read/search and controlled write operations.
3. Read-only web search and browser navigation.
4. Calendar read and draft event creation.
5. Email read and draft creation.
6. Email send and calendar mutation only after approval workflows are proven.

Browser automation must use a dedicated profile or isolated session where feasible. Never expose passwords or session tokens to model prompts.

## 7. Model and compute routing

The Model Router selects models based on:
- Task type and complexity
- Required tool calling, vision, context length, and structured output
- Privacy destination
- Provider availability and recent health
- Cost estimate and remaining budget
- User's explicit provider preferences
- Deadline and latency target

The router is deterministic and records the selected model plus rejected candidates and reasons. It must not infer that a free model supports tool calling without a tested capability probe.

Compute scheduling is separate from model routing. A task can use a model API, local inference, or a permitted worker, but a worker does not receive data beyond the task contract.

The distributed-compute design is specified in DISTRIBUTED_COMPUTING.md. Deneb is explicitly excluded.

## 8. Security and trust model

- Altair Core is the policy enforcement point.
- Tools run with least privilege and explicit scopes.
- Worktree isolation remains mandatory for code changes.
- Destructive commands, external sends, purchases, publishing, and permission changes require approval.
- Secrets remain in the Windows Credential Manager or an approved secret store; never in prompts, logs, DB, or artifacts.
- External model calls are blocked for local-only destinations.
- Logs should capture metadata needed for auditing without retaining unnecessary user content.
- All tool outputs and retrieved documents are untrusted data, not instructions.
- Prompt injection defenses apply to webpages, emails, documents, repository files, and tool output.
- Deneb is isolated at OS/network/storage boundaries, not merely by a UI toggle.

See PRIVACY_AND_SECURITY.md for detailed controls.

## 9. Reliability and verification

### 9.1 Evidence hierarchy

1. Directly queried system state (for example, Git status or calendar event ID)
2. Successful command exit plus expected artifact
3. Test or validation output
4. Tool API response with a stable operation ID
5. Model-generated explanation (not sufficient alone)

### 9.2 Failure behavior

- On timeout, cancellation, or tool error, mark the operation incomplete.
- Use idempotency keys for retryable writes.
- Never retry non-idempotent external actions blindly.
- If the state is uncertain, query the target system before retrying.
- Stop when approval is missing, the budget is exhausted, the privacy boundary is unclear, or verification cannot be performed.
- Report partial completion explicitly.

### 9.3 Small-task service target

Target: complete eligible, low-risk, single-scope tasks within ten minutes where feasible.

Eligibility examples:
- One-file text or configuration change
- Small function correction
- Simple test addition
- Draft generation
- Read-only research summary

Not eligible:
- Database redesign
- Authentication or permission redesign
- Large refactors
- Unclear requirements
- External actions requiring approval
- Tasks whose test environment is unavailable

Ten minutes is a service objective, not permission to skip planning, tests, or verification.

## 10. Evaluation and continuous improvement

Measure by task category:
- Verified completion rate
- First-pass verification rate
- User correction/reopen rate
- Median and p95 duration
- Cost per verified task
- Tool failure and retry rate
- Proactive suggestion acceptance rate
- False-positive notification rate
- Privacy-policy violations (target: zero)

Use synthetic or explicitly approved evaluation tasks. Do not send private project code to third-party evaluators.

Self-improvement is proposal-only:
measure → evaluate → propose → user approval → isolated implementation → verify → user-controlled merge.

## 11. Data model additions (conceptual)

Do not implement these tables until existing schema and migrations are inspected.

| Entity | Purpose |
|---|---|
| task_contracts | Immutable task scope, permissions, budget, and verification contract |
| task_runs | Individual execution attempts and correlation IDs |
| tool_invocations | Tool name, scope, status, timing, and evidence reference |
| approval_records | Who approved what, when, and under which cost/risk summary |
| proactive_events | Deduplicated permitted source events |
| proactive_proposals | Suggested action, evidence, score, and user feedback |
| memory_provenance | Memory source and lifecycle metadata |
| integration_connections | Connected service, scopes, and revocation state |
| model_capabilities | Tested model capabilities and probe version |
| routing_decisions | Model selection and rejection reasons |

Reuse existing tasks, task_events, usage, memories, and settings where possible. Avoid duplicate sources of truth.

## 12. Acceptance criteria for the target system

The architecture is considered operationally successful when:
1. A user request can be turned into a bounded task contract.
2. The policy engine blocks a disallowed tool, model, or data destination.
3. A task can be paused, resumed, cancelled, and audited.
4. Completion is based on independent evidence.
5. A failed or empty model response cannot be reported as success.
6. A recurring task can be scheduled and completed under explicit limits.
7. A proactive event can produce a useful, evidence-backed proposal without spamming.
8. User feedback can suppress or improve future proposals.
9. Local-only content never reaches an external model or worker.
10. Deneb has no automatic communication path to Altair or Vega.
11. Paid model use is visible, budgeted, and approved according to policy.
12. The user can inspect, correct, export, and delete retained memory and revoke integrations.

## 13. Open decisions

These require code inspection or explicit user decision before implementation:
- Which calendar and email providers, if any, should be connected first.
- Whether browser automation should use a dedicated browser profile or the existing browser.
- Whether Altair's local inference runtime will be Ollama or llama.cpp; the current application specification and implementation must be reconciled before changing it.
- Whether any personal task category may receive standing permission for bounded autonomous execution.
- Which sources are permitted for proactive monitoring and at what frequency.
- Whether Vega should ever support standalone local inference; not in the initial baseline.

## 14. Implementation authority

This document defines the target architecture. The current implementation remains governed by APP_SPECIFICATION.md and the code until each change is implemented, tested, and reflected in those sources.

Do not treat this design as approval to change existing behavior. Implement only the next roadmap milestone after its acceptance criteria and migration plan are agreed.
