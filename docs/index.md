---
okf_version: "0.3"
title: okfq Specification
description: Specification bundle for okfq defining actors, behaviors with their requirements, external constraints, use cases, and design and operations rules for checking OKF v0.3 bundles.
license: MIT
---

# okfq Specification

* [Actors](actors/) - Actors who use okfq to check an OKF bundle.
* [Behaviors](behaviors/) - Expected behaviors of the okfq subcommands under the bundle root specified with --bundle, with their REQ-* requirements.
* [Constraints](constraints/) - External specification constraints that okfq obeys (OKF v0.3) with their REQ-OKF-* requirements.
* [Quality Assurance](quality-assurance/) - Quality assurance documents paired one-to-one with the Behavior, Use Case, and Constraint documents, naming the target spec rows and the core unit test, CLI integration test, or manual observation that checks each.
* [Rules](designs/) - Design rules for the okfq Rust source code and operations rules for the sonesuke/okfq repository, grounded in requirements where a requirement exists.
* [Use Cases](use-cases/) - Developer scenarios for the okfq subcommands under the bundle root specified with --bundle.
