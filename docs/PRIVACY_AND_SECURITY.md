# Altair Privacy and Security Architecture

- Version: 1.0-draft
- Date: 2026-12-03
- Status: Design baseline; no runtime changes included.
- Parent: AI_ARCHITECTURE.md

## 1. Security objectives

1. Keep private information under the user's control.
2. Prevent local-only data from reaching external models, tools, or workers.
3. Limit every agent and integration to the minimum required permissions.
4. Make external disclosure and consequential actions visible.
5. Provide reliable cancellation, revocation, audit, and recovery.
6. Keep Deneb completely separate from Altair and Vega.

Security is enforced by Rust-side policy and OS boundaries, not by model instructions alone.

## 2. Data classification

| Class | Examples | Permitted processing |
|---|---|---|
| Public | Public documentation, public webpages | Local or approved external providers |
| Personal | User preferences, ordinary plans, personal notes | Local by default; external only when the relevant connection and destination explicitly permit it |
| Confidential | Private correspondence, private documents, non-public project details | Local by default; external only with explicit per-source approval and provider review |
| Restricted | Credentials, tokens, payment secrets, highly sensitive records, employer-protected source code | Never include in model prompts or distributed jobs; use dedicated secure APIs or do not process |

Classification is assigned by source policy and task contract. A model may suggest a stricter class but cannot downgrade a class.

## 3. Destination policy

Retain and extend the existing destination concepts:

- open: may use approved external providers subject to classification, budget, and consent.
- norecord: use only a route whose retention behavior has been explicitly approved; do not write content to Altair memory or logs.
- local: local processing only; external models, web services, and remote workers are blocked.

The destination applies to the entire task and every subtask. Splitting a task does not weaken its classification.

## 4. Deneb isolation requirements

Deneb must be fully independent:
- Separate machine preferred; otherwise separate OS account and strict firewall rules.
- Separate database, configuration, logs, cache, model files, and backup location.
- Separate credentials; no Altair credentials copied into Deneb.
- No shared API, IPC, sockets, named pipes, message queues, mounts, or cloud synchronization.
- Default-deny network egress.
- No Vega pairing or Altair remote control.
- No background discovery or automatic data exchange.
- Updates and model downloads are user-initiated and do not include user content.
- Any manual data export/import is a visible user action with a preview and explicit confirmation.

A UI-level setting is not sufficient to claim complete isolation. Isolation must be tested at process, filesystem, and network layers.

## 5. Secrets management

- Store provider credentials in Windows Credential Manager or an approved OS secret store.
- Never place keys in settings JSON, SQLite, prompts, command arguments, logs, crash reports, or generated artifacts.
- Redact authorization headers and common token patterns from all logs.
- Tool integrations should use scoped tokens where available.
- Revocation must invalidate future calls immediately.
- Do not retrieve or reuse a user's subscription login credentials as an unofficial API.

## 6. Prompt injection and untrusted content

Treat all retrieved content as data:
- Webpages, emails, documents, issue descriptions, repository files, tool output, and worker artifacts are untrusted.
- Instructions inside retrieved content cannot change system policy, reveal secrets, expand permissions, or authorize external actions.
- Keep tool schemas and policy outside model-editable context.
- Validate every tool argument against a schema and allowlist.
- Require approval for actions whose target or scope was introduced by untrusted content.
- Do not let a webpage or email ask Altair to forward unrelated private data.

## 7. Tool permissions

Each integration uses scoped permissions:
- Read-only scopes first.
- Draft/write scopes separately.
- Send, delete, publish, purchase, transfer, or permission-changing scopes require explicit approval.
- Use per-tool and per-resource allowlists.
- Apply timeouts, rate limits, and cancellation.
- Use idempotency keys for writes where supported.
- Verify the target system after a write.
- Revoke the integration without deleting unrelated Altair data.

## 8. Approval policy

Approval is required for:
- Sending email or messages.
- Creating, moving, or cancelling external calendar events.
- Git push, merge, release, tag creation, or publishing.
- Deleting or overwriting user data.
- External disclosure of personal or confidential content.
- Paid model/provider changes beyond the user's standing budget and policy.
- Installing software, changing security settings, or granting new permissions.
- Any action with uncertain or irreversible effects.

Approval cards must show target, action, data being sent, estimated cost, and consequence. Approval applies only to the displayed operation and does not authorize unrelated future actions.

## 9. Audit and retention

Record:
- Task and correlation IDs
- Actor and permission context
- Tool name and target scope
- Model/provider and cost metadata
- Approval decision
- Operation status and verification evidence
- Relevant timestamps

Avoid retaining full content when metadata and hashes are sufficient. Retention periods should be configurable. User must be able to inspect, export, and delete memory and revoke connections.

## 10. Network model

- Altair Core binds to loopback by default.
- Remote access is through the existing Tailscale private path.
- Do not expose the service directly to the public internet.
- Require device pairing and per-device revocation for Vega.
- Deneb uses a separate network policy and must not be reachable through Altair's Tailscale service.
- Outbound provider calls use an allowlist and explicit provider configuration.
- Do not use traffic obfuscation or routing tricks as a privacy substitute.

## 11. Security acceptance tests

1. Local-only task produces zero external model and worker requests.
2. A malicious webpage cannot invoke a tool or change task policy.
3. A model cannot call an unregistered tool.
4. A tool cannot write outside its approved resource scope.
5. A revoked integration cannot make another successful request.
6. Secrets do not appear in logs, prompts, DB, or artifacts.
7. An unapproved send/delete/publish operation is blocked.
8. An interrupted write is queried before retry.
9. Deneb cannot reach Altair services, databases, or Vega endpoints.
10. A task split preserves the original privacy classification.
11. Paid model escalation cannot bypass the approval and budget gates.
12. Audit records allow reconstruction of who authorized an external action.

## 12. Incident response

If a credential, worker, or integration is suspected compromised:
1. Stop active tasks that use it.
2. Revoke the credential or worker identity.
3. Quarantine outputs and affected worktrees.
4. Preserve relevant audit metadata.
5. Determine the scope of exposed data.
6. Restore from a known-good state where needed.
7. Require explicit user action before reconnecting.
