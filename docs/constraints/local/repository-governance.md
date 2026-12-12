---
type: Constraint
title: Repository Governance
description: Fixed repository-local governance and single-repository OpenTofu self-management constraints for sonesuke/okfq.
tags:
  - constraint
  - local
  - governance
  - github
  - opentofu
---

# Repository Governance

## Constraint

`sonesuke/okfq` operates under fixed repository-local governance and single-repository OpenTofu self-management constraints across its solo-maintainer model, `main` branch protection, repository settings and hygiene, security and supply-chain controls, and single-repository OpenTofu self-management.

### Solo-maintainer model

- **Single maintainer:** `sonesuke/okfq` is maintained by a single developer.
- **Automated CI verification:** Change verification relies on automated CI checks rather than peer approving reviews.
- **Zero approving reviews required:** Pull Request approving review count is `0` (`required_approving_review_count = 0`), because a solo repository owner cannot self-approve Pull Requests on GitHub.

### main branch protection

The `main` branch is protected by an active GitHub repository ruleset named `main-protection`:

- **Pull Request gate:** All changes to `main` enter through Pull Requests; direct pushes to `main` are forbidden.
- **Branch and history integrity:** Branch deletion, non-fast-forward (force) pushes, and non-linear history are forbidden on `main`.
- **Verified commit signatures:** Verified commit signatures are required on `main` (`required_signatures = true`).
- **Review thread resolution:** Unresolved review threads must be resolved before merging into `main` (`required_review_thread_resolution = true`).
- **Strict required status checks:** Strict required status checks require `Build & Verify` to pass against up-to-date `main` before merging.
- **No ruleset bypasses:** No actors bypass `main-protection` (`bypass_actors = []`).

### Repository settings and hygiene

- **Visibility:** Repository visibility is `public`.
- **Repository features:** Issues are enabled; repository-level Projects, Wiki, and Discussions are disabled.
- **Merge methods:** Merge commits are disabled (`allow_merge_commit = false`); squash merges and rebase merges are enabled.
- **Automatic branch cleanup:** Merged head branches are deleted automatically (`delete_branch_on_merge = true`).
- **GitHub Pages:** GitHub Pages is disabled.

### Security and supply-chain controls

- **GitHub security features:** Vulnerability alerts, Dependabot security updates, secret scanning, and secret scanning push protection are enabled.
- **Git-maintained security automation:** CodeQL and Dependabot version updates are maintained directly in Git under `.github/`.

### Single-repository OpenTofu self-management

- **Single-repository scope:** `sonesuke/okfq` declaratively manages only its own GitHub repository configuration as ongoing IaC under `bootstrap/` using OpenTofu (`opentofu` / `tofu`) and the `integrations/github` provider; multi-repository OpenTofu workspaces are forbidden.
- **Git-tracked local state and lockfile:** OpenTofu local state (`bootstrap/terraform.tfstate`) and the provider lockfile (`bootstrap/.terraform.lock.hcl`) are tracked in Git.
- **Zero secrets in state:** No secrets are stored in `bootstrap/terraform.tfstate` or OpenTofu configuration files; credentials are supplied via environment variables or `gh` authentication.
- **Git-maintained workflow files:** `.github/` workflow files are maintained directly in Git rather than via OpenTofu `github_repository_file`.
- **CI formatting and linting gates:** Nix (`nixfmt`, `statix`, `deadnix`), GitHub Actions (`actionlint`), and OpenTofu (`tofu fmt -check`, `tflint`) formatting and linting checks are enforced in CI.
