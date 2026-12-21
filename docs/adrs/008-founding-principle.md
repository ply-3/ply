---
id: adr/008-founding-principle
kind: adr
status: accepted
authority: historical
owners: ["@drewjst"]
tags: ["adoption", "trust", "review"]
---

# ADR-008 · The Ply³ founding principle

**Ply³ should be as easy to adopt as an individual tool, as trustworthy as critical infrastructure, and as valuable as the collective knowledge of an organization.**

## Decision

Use this principle to choose, design and review work. Consider the person trying Ply alone, the teammate checking a result and the organization responsible for the information. When their needs conflict, explain the tradeoff and how someone can verify the outcome.

## What to look for in a change

1. **Can someone get a useful result on their own?** Start with the files they already have. Keep setup proportional to the task. For example, `ply` finds a searchable spec and suggests a query without changing the checkout. See [[test:first_run_finds_unlinked_specs_without_writing_or_requiring_init]].
2. **Can they check the result and control their information?** Keep local work offline under [[adr/006-open-core-scope]]. Make evidence and gaps visible. If duplicate IDs prevent a comparison, the reviewer needs to know what Ply could not check. See [[test:a_base_that_ply_cannot_compare_is_never_reported_as_clean]].
3. **What will the next reader know?** Preserve the source and the reason a decision changed. When one rule supersedes another, name both so a reviewer can follow the change. See [[test:a_rule_that_another_doc_retires_is_named_in_every_format]].

## Consequences

Prefer a first step that people can undo. For example, suggest a link for review before treating it as a rule that can fail a build. Keep the team's knowledge readable in Git even if it stops using Ply, as [[inv/zero-ceremony]] requires.

These tests cover specific examples. Each new claim needs its own evidence.
