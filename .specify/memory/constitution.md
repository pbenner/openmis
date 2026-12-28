<!--
Sync Impact Report — remove this report before committing the constitution.
Version change: 1.0.0 → 1.1.0 (maintainability and portable configuration requirements).
Modified principles:
- I. Readable, Cohesive Code: explicit dependency boundaries and isolated legacy assumptions.
- Engineering Standards: architecture and relocation validation.
Added sections: VI. Portable Configuration and Paths.
Removed sections: none.
Approval: explicit maintainer request to require structured code without hard-coded paths.
Impact: unfinished implementation tasks must apply the new rules to existing scaffolding;
completed setup checks do not certify these new requirements. No application changes here.
Follow-up TODOs: none; all template placeholders are resolved.
-->

# openMIS Constitution

## Core Principles

### I. Readable, Cohesive Code

Code MUST use names that express domain intent and functions or modules with a clear
responsibility. Business rules MUST be separated from external I/O when both occur in a
component, so rules can be tested independently. Changes MUST follow the project's configured
formatting and lint rules and remove obsolete code introduced or superseded by the change.
Comments MUST explain constraints or non-obvious decisions; they MUST remain consistent with
the implementation. Reviewers MUST be able to trace changed behavior to a stated requirement.
These rules make code understandable without relying on its original author.

Plans MUST define module ownership and dependency direction. Core domain rules MUST NOT
depend on database, filesystem, HTTP, UI, or process-environment implementations. Entry
points MUST assemble dependencies explicitly and inject them through narrow interfaces;
hidden global configuration and service locators are prohibited. Legacy assumptions MUST
be contained in versioned adapters with evidence and tests. Upstream code is a behavioral
reference, not an architectural template to copy.

### II. Meaningful Automated Tests

New or changed executable behavior MUST have automated tests covering its acceptance criteria,
relevant boundary cases, and failure paths. A bug fix MUST include a regression test that fails
against the faulty behavior and passes with the fix. Tests MUST assert observable outcomes or
contracts and MUST NOT merely duplicate implementation logic. Unit tests MUST isolate business
rules; integration tests MUST cover changed contracts with storage, services, or other external
systems. Tests MUST control randomness, time, and external dependencies where these affect
results, and MUST be runnable independently without relying on execution order.

Documentation-only and cosmetic changes MUST receive appropriate validation, such as a rendered
review or formatting check; they MUST NOT require artificial behavioral tests. Coverage numbers
MUST NOT replace evidence that important behavior works.

### III. Explicit Interfaces and Failures

Public interfaces MUST define accepted inputs, outputs, and failure behavior. Inputs MUST be
validated at trust boundaries, and errors MUST preserve enough context to identify the failed
operation. Exceptions MUST NOT be silently swallowed or converted into apparent success.
Changes to published interfaces, configuration, or persisted data formats MUST identify affected
callers and include compatibility tests and migration instructions when compatibility changes.
This makes failures diagnosable and allows components to evolve without hidden breakage.

### IV. Controlled Complexity and Dependencies

Implementations MUST address a current requirement. New abstractions, frameworks, services, and
dependencies MUST have a documented purpose and an explanation of why the existing design or
standard library is insufficient. Shared logic MUST have a single maintained implementation
when its behavior and ownership are the same; reuse MUST NOT couple unrelated domains solely
because their code looks similar. Refactoring MUST preserve observable behavior unless the
change explicitly updates that behavior and its tests. Changes MUST stay focused; unrelated
cleanup MUST be tracked separately. These constraints keep maintenance costs reviewable.

### V. Reproducible Development and Current Documentation

The repository MUST document the supported runtime, environment setup, and commands for running
the application and its checks as those capabilities are introduced. Python tooling MUST use uv
and a project-local `.venv`; dependency declarations and lockfiles MUST be maintained together
once a managed Python project is introduced. Required build and test dependencies MUST be
declared, and a clean checkout MUST be able to reproduce the documented setup without relying
on undeclared global packages or machine-specific paths. Changes to setup, public behavior, or
operational procedures MUST update the corresponding documentation in the same change.
Architectural decisions with lasting consequences MUST record their rationale and tradeoffs.

### VI. Portable Configuration and Paths

Deployment-specific paths, service addresses, credentials and operational settings MUST
come from documented configuration or explicit caller input, never machine-specific
constants scattered through application code. Each executable MUST resolve configuration
at its composition boundary, validate it before serving work, and pass typed settings to
components. Precedence, defaults, required values and relative-path bases MUST be explicit.
Libraries MUST NOT silently read process-global configuration to determine their behavior.

Applications MUST work outside the source checkout and independently of the launch working
directory. Owned data, state, cache, temporary and resource locations MUST be configurable
or resolved through documented platform facilities. Path handling MUST use path APIs and
validated roots, with no embedded developer home directories or assumed installation trees.
Required native storage roots and credentials MUST NOT have guessed fallbacks. Configuration
errors MUST identify the setting without exposing secrets or mutating research data.

Named protocol constants, verified native relative layouts and documented portable defaults
are permitted when they have a clear owner and rationale. Native layout rules MUST remain
inside compatibility adapters; portability MUST NOT rewrite existing stored paths or weaken
compatibility. These distinctions prevent arbitrary machine assumptions while preserving
the formats OpenMIS must support.

## Engineering Standards

- Application languages, frameworks, and infrastructure MUST be selected in feature plans with
  their justification; this constitution does not prescribe an application stack.
- When application code is introduced, the project MUST define repeatable formatting, linting,
  and test commands. Languages with adopted static type checking MUST include it in those checks.
- Validation commands MUST return a nonzero exit status on failure. CI, when introduced, MUST
  run the same required checks documented for local development.
- Unit and integration suites MUST be distinguishable. Tests requiring external services MUST
  document their setup and MUST report unavailable dependencies explicitly rather than pass
  without exercising the behavior.
- Performance requirements MUST state a measurable workload and target. Changes affecting an
  established target MUST include measurements under documented conditions.
- Architecture checks MUST enforce declared dependency boundaries. Configuration tests MUST
  cover precedence, invalid settings and independent component configuration. Deployment tests
  MUST cover alternate roots, a different working directory, and paths containing spaces and
  non-ASCII characters. Source review/checks MUST identify undeclared machine-specific paths;
  a literal-string scan alone is not sufficient evidence of portability.

## Development Workflow and Quality Gates

1. Before implementation, define the intended behavior, acceptance criteria, and scope. Feature
   specifications, plans, and tasks MUST remain consistent as requirements change.
2. Plans MUST identify affected interfaces, testing needs, dependency additions, and applicable
   constitutional constraints. Any proposed exception MUST be recorded before dependent work.
3. Implement changes in reviewable increments. Every changed acceptance criterion MUST link to
   automated evidence or, for non-executable changes, a documented validation method.
4. Before merge, run the affected tests and all required project checks. Failures introduced by
   the change MUST be resolved. Existing failures or unavailable checks MUST be reported with
   their impact and MUST NOT be described as passing.
5. Review MUST assess correctness, maintainability, compatibility, test quality, documentation,
   and compliance with this constitution. The change description MUST state what changed and
   what validation actually ran. Unresolved gate failures require an explicit, recorded exception
   under Governance before merge.

## Governance

This constitution governs project engineering decisions. Specifications, plans, tasks, and
reviews MUST comply with it. When project documents conflict, they MUST be reconciled with
this constitution or accompanied by an explicit amendment.

Amendments MUST document the proposed rule changes, rationale, effects on existing work, and any
required migration. The project maintainer MUST approve amendments before adoption; an explicit
maintainer request to apply an amendment constitutes approval. Each adopted amendment MUST
update the version and last-amended date while preserving the original ratification date.

Versions follow semantic versioning: MAJOR for incompatible principle removals or redefinitions;
MINOR for new principles, new sections, or materially expanded guidance; PATCH for clarifications
and corrections that leave obligations unchanged. Version 1.0.0 is the first adopted constitution.

Every feature plan and change review MUST check compliance. A temporary exception MUST record
the specific rule, rationale, impact, compensating validation, responsible owner, and an expiry
date or removal milestone. The maintainer MUST approve the exception before dependent work is
merged. Exceptions MUST NOT silently become permanent policy; recurring exceptions require an
amendment or remediation.

**Version**: 1.1.0 | **Ratified**: 2026-12-27 | **Last Amended**: 2026-12-28
