---
okf_version: "0.3"
title: okfq Specification
description: Specification bundle for okfq defining actors, constraints, expected behaviors, use cases, requirements, and Rust design rules for checking OKF v0.3 bundles.
license: MIT
---

# okfq Specification

* [Actors](actors/) - Actors who use okfq to check an OKF bundle.
* [Behaviors](behaviors/) - Expected behaviors of okfq validate and okfq deadlinks under the bundle root specified with --bundle.
* [Constraints](constraints/) - External specification constraints that okfq obeys (OKF v0.3) and repository-local constraints fixed for okfq (Rust toolset).
* [Design Rules](designs/) - Source-level Rust design rules for okfq grounded in constraints and requirements.
* [Use Cases](use-cases/) - Developer use cases and requirements for validating an OKF bundle and checking an OKF bundle for broken links with --bundle.
