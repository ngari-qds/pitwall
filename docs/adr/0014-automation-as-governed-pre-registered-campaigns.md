# ADR-0014: Automation as governed, pre-registered campaigns

**Status:** Accepted · **Date:** 2026-10-14 · **Supersedes:** the "no automated generation" stance in
LIMITATIONS P4, README and RESEARCH-INTEGRITY §9 (the earlier stance is kept in git history).

## Context

The first plan left automated candidate generation out. It cited BRAIN's conduct guidance at the time,
and a stated preference for research quality over volume. The owner has since decided that automation
is a core research area. WorldQuant encourages it today, and AI makes it unavoidable. Automation, done
naively, produces false discoveries at scale: thousands of tries, one lucky backtest.

## Decision

Pitwall automates the whole research loop through **campaigns** ([AUTOMATION.md](../AUTOMATION.md)):

- A campaign is pre-registered: search space, budgets, gates and stop rules. Changing the search space
  or the gates creates a journaled spec version.
- Every automated simulation is a ledger trial with `origin = auto`. Integrity figures deflate by the
  campaign's whole search, using the effective number of trials.
- Candidates come from archetypes with an economic rationale, chosen by a bandit whose reward is
  surviving the cheap and local gates, not IS Sharpe.
- A gate engine runs the checks in cost order and records a funnel trail for every candidate.
- All long work is a durable, resumable task, and every research object supports CRUD. Deleting
  never removes trials.
- Submission stays manual.

## Consequences

- One engine serves the Workbench, syncs and campaigns. The queue's missing orchestrator (roadmap 4.2)
  is built as part of it.
- The ledger needs an `auto` trial origin (migration 0003 rebuilds `trial` to widen the constraint),
  and new tables: tasks, campaigns, candidates, gate records, journal, archetypes and lessons.
- Low-intensity API use (P1) and the ban on noise and IS tricks (P6) still apply. The governor's daily
  reserve keeps quota for manual work.
- External agents (MCP) drive the same governed tools, so their work is counted and journaled too.

## Alternatives considered

- **Keep automation out**: rejected by the owner, and it would leave Pitwall behind current practice.
- **Ungoverned generators**, as in most tools: fast, but they hide the multiple-testing cost and the
  lineage of what they found.
- **Auto-submit**: not now. Submission is irreversible and spends a family. The review queue keeps a
  human decision at the end, as in the pipeline the owner shared.
