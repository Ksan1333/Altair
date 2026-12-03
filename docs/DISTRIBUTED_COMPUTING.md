# Altair Distributed Computing and Model Network

- Version: 1.0-draft
- Date: 2026-12-03
- Status: Design baseline; no runtime changes included.
- Parent: AI_ARCHITECTURE.md

## 1. Purpose

Separate two ideas that are often conflated:

1. Model network: choosing among cloud APIs and local inference providers.
2. Compute network: assigning permitted work to available machines or workers.

A collection of models does not automatically become a stronger intelligence. Coordination, task decomposition, shared evidence, conflict resolution, and verification determine whether multiple agents improve outcomes.

## 2. Initial topology

### Phase 1: Single-machine orchestration

- Altair Core is the sole coordinator.
- OpenCode remains the coding executor.
- External models are called through the existing relay and policy gates.
- Local inference runs only on the Altair PC and only where privacy policy permits.
- No third-party compute workers are enabled.

This phase should deliver most of the product value without distributed-system complexity.

### Phase 2: User-owned workers

Possible workers:
- A second PC or home server owned by the user.
- A user-controlled GPU machine.
- A user-controlled virtual machine.

Workers register with a stable identity, supported capabilities, resource limits, software version, and trust level. The coordinator sends a bounded task envelope and receives artifacts plus signed execution metadata.

### Phase 3: Explicitly invited external workers

This is optional and not required for the product goal. A worker must be explicitly enrolled, authenticated, revocable, and limited to tasks whose data classification permits it. Do not send confidential work or secrets to a volunteer worker.

## 3. Worker contract

Each worker advertises:
- Worker ID and owner
- OS and runtime version
- CPU, RAM, GPU, VRAM, and storage capacity
- Available model/runtime IDs
- Supported tools and task types
- Maximum concurrency
- Network reachability
- Trust classification
- Last health check
- User-defined availability window

Each job includes:
- Job ID and expiry
- Task contract ID
- Data classification
- Required capabilities and resources
- Allowed input artifact references
- Allowed output paths
- Execution time and resource limits
- Cancellation token
- Verification requirements

A worker must reject jobs that exceed its declared scope or resource limits.

## 4. Scheduling

The Compute Scheduler should:
1. Filter workers by privacy and trust policy.
2. Filter by required capabilities and resources.
3. Estimate queue time and execution time.
4. Prefer local or user-owned resources when appropriate.
5. Avoid moving data when the task can run near its source.
6. Assign a job lease with expiry.
7. Monitor heartbeat and completion.
8. Retry only idempotent jobs or jobs with a verified checkpoint.
9. Verify returned artifacts on the coordinator.

Scheduling inputs include:
- Privacy class
- Required model/runtime
- CPU/GPU/VRAM/RAM needs
- Estimated duration
- Queue length
- Availability
- Transfer size
- Cost and power preference
- User priority

The scheduler must not treat a worker's self-reported success as proof. Returned artifacts are validated by Altair.

## 5. Multi-agent collaboration

Use role separation only when it adds measurable value:

- Planner: decomposes the task and defines outputs.
- Implementer: performs the work.
- Reviewer: checks the result against requirements.
- Verifier: executes tests or queries the target system.
- Integrator: resolves compatible outputs and presents the final result.

For small tasks, use one agent. Parallel agents are appropriate for independent research or independent files, not for simultaneous edits to the same file.

Conflict resolution:
- Never merge conflicting patches automatically.
- Preserve provenance for each suggestion.
- Run tests after integration.
- Ask the user when requirements conflict or evidence is inconclusive.

## 6. Privacy and data transfer

- Data classification and destination policy are checked before dispatch.
- Local-only tasks never leave the local machine.
- Secrets, credentials, personal tokens, and unrelated memory are never included in a job envelope.
- Transfer only the minimum files and context needed.
- Encrypt transport and authenticate both ends.
- Record worker identity, task ID, data class, transfer size, and result hash.
- User-owned workers are the default expansion path.
- Public or volunteer compute is not trusted with private data, even if transport is encrypted.

Distributed routing must not be used to hide activity from providers, evade rate limits, or bypass terms. The privacy objective is to minimize disclosure and retain user control.

## 7. Deneb exclusion boundary

Deneb is not a worker and is not part of the Altair compute network.

Required separation:
- Separate OS user or separate machine; separate machine is preferred.
- Separate data directory and database.
- Separate credentials and model cache.
- No shared process, IPC endpoint, API endpoint, message queue, or filesystem mount.
- Network egress blocked by default; if external access is later desired, it becomes a separately reviewed Deneb design decision.
- No automatic sync, backup replication, or telemetry to Altair.
- No discovery or pairing from Vega.
- Manual export/import, if ever supported, must be explicit and visible.

A shared physical GPU does not justify sharing data or control planes. If the same PC is used, resource sharing must be configured at the OS/runtime level without creating an application communication channel. The safer initial choice is a separate machine.

## 8. Failure and security cases

- Worker offline: lease expires; retry only if safe.
- Worker compromised: revoke identity and credentials; quarantine returned artifacts.
- Partial output: mark incomplete and request verification.
- Resource overrun: terminate within configured limits.
- Network partition: do not assume job failed; query worker state before retrying.
- Duplicate delivery: idempotency key prevents duplicate side effects.
- Malicious task content: treat input documents and repository files as untrusted data, not policy instructions.

## 9. Rollout gates

Do not enable distributed workers until:
1. Single-machine task contracts and verification are stable.
2. Policy gates have automated tests.
3. Cancellation and idempotency are implemented.
4. Artifact integrity and provenance are recorded.
5. A worker can be revoked and quarantined.
6. Synthetic tasks pass under worker failure and network partition tests.

## 10. Explicit non-goals

- Anonymous compute pools.
- Hidden routing intended to conceal workload from service providers.
- Sharing private data with strangers.
- Unbounded agent swarms.
- Parallel edits to the same working tree.
- Deneb integration.
