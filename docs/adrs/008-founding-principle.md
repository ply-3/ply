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

Apply the founding principle to every product, design and engineering decision. Consider the person trying Ply alone, the teammate checking a result and the organization responsible for the information. When their needs conflict, explain the tradeoff and how someone can verify the outcome.

## Five principles for decisions

1. **Meet people where they work.** Bring the relevant passage to the editor, agent or pull request where someone is changing code. Let the team keep its existing tools.
2. **Deliver value immediately.** Start with a real question about the checkout. Give a useful answer before asking the user to initialize a project or annotate files.
3. **Eliminate unnecessary effort.** Regenerate facts that follow from code. When a change calls a decision into question, show the affected passage and leave the judgment to its owner.
4. **Give customers complete freedom.** Keep local work offline, formats open and Markdown readable after removal. A team must be able to keep its knowledge without a subscription or a multi-year commitment.
5. **Earn their decision to stay.** Show how a later edit benefits from an earlier review. For instance, a second agent should find the reason for a constraint without asking its author to repeat it.

**If customers could take all their work elsewhere today at no cost, what would make them choose to stay?**

## How we document decisions

**Generate what can be reconstructed. Preserve what would otherwise be lost.**

Documentation as the durable record of organizational intent will become increasingly important.

Record the requirement, who depends on it, why the team chose this approach and when to reconsider it. Link to the original decision and the checks that protect it. Keep the reason separate from the implementation so the team can change one without losing the other.

For example, [ADR-003](003-drift-severity-by-authority.md) explains why a binding rule still warns when its implementation changes. Ply can verify that a cited test exists without running it. A reviewer needs that distinction before deciding whether to relax the warning.

## What to look for in a change

1. **Can someone get a useful result on their own?** Start with the files they already have. Keep setup proportional to the task. For example, `ply` finds a searchable spec and suggests a query without changing the checkout. See [[test:first_run_finds_unlinked_specs_without_writing_or_requiring_init]].
2. **Can they check the result and control their information?** Keep local work offline under [[adr/006-open-core-scope]]. Make evidence and gaps visible. If duplicate IDs prevent a comparison, the reviewer needs to know what Ply could not check. See [[test:a_base_that_ply_cannot_compare_is_never_reported_as_clean]].
3. **What will the next reader know?** Preserve the source and the reason a decision changed. When one rule supersedes another, name both so a reviewer can follow the change. See [[test:a_rule_that_another_doc_retires_is_named_in_every_format]].

## Consequences

Prefer a first step that people can undo. For example, suggest a link for review before treating it as a rule that can fail a build. Keep the team's knowledge readable in Git even if it stops using Ply, as [[inv/zero-ceremony]] requires.

These tests cover specific examples. Each new claim needs its own evidence.
