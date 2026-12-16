Title: Security Architecture RFC: Local-First Zero-Trust Gateway Migration
Course: Platform Security Engineering
Level: professional:staff-engineer
Name: ___________  Date: ___________

Write a 400 to 600 word executive technical white paper / RFC recommending a phased migration from a legacy shared-secret internal proxy to a local-first, mutual-TLS (mTLS) gateway with per-tenant rate caps.

Current System Context:
- 42 internal microservices share one static bearer token rotated manually every 180 days.
- Three services handle regulated customer records and require strict audit trails with zero silent fallback to unauthenticated routes.
- Engineering budget permits a 2-quarter rollout with zero planned downtime for customer-facing APIs.

Requirements:
1. State a decision-first architecture recommendation covering short-lived mTLS workload identities, explicit fail-closed route policy, and per-tenant quota enforcement.
2. Outline a 3-phase zero-downtime migration plan (shadow verification, dual-enforcement canary, static-token retirement) with concrete rollback criteria.
3. Explicitly evaluate operational trade-offs (certificate rotation complexity, latency overhead, and break-glass recovery) rather than overselling the design.

Rubric:
| Criterion | Weight |
| --- | --- |
| Clear decision-first zero-trust recommendation | 30% |
| Practical 3-phase zero-downtime migration and rollback plan | 40% |
| Honest operational trade-offs and fail-closed security invariants | 30% |
