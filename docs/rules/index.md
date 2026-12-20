# Rules

* [Rust Formatting and Linting](rust-formatting-and-linting.md) - Design rule requiring okfq Rust source files to pass rustfmt and clippy conformance checks without warnings.
* [Pure Core and I/O Separation](pure-core-and-io-separation.md) - Design rule separating pure OKF parsing, checking, formatting, and index document extraction modules from CLI, filesystem, and index I/O adapter modules in okfq.
* [Explicit Error Handling](explicit-error-handling.md) - Design rule requiring okfq Rust code to propagate typed errors and findings explicitly without panicking on untrusted bundle inputs or CLI arguments.
* [Bundle-Root Path Isolation](bundle-root-path-isolation.md) - Design rule confining okfq bundle reads, scoped validate .schema/ reads, scoped format writes, and path resolution to a canonical bundle root while isolating okfq index writes to the per-bundle platform cache directory and excluding dot-paths and external-target symbolic links.
* [Rust Toolset](rust-toolset.md) - Design rule requiring okfq source code and automated test suites to be written in Rust and built, resolved, and tested with cargo.
* [Repository Governance](repository-governance.md) - Operations rule covering the solo-maintainer model, trusted-author intake policy, main and nixpkgs branch protection, repository settings, security controls, single-repository OpenTofu self-management, and distribution of prebuilt release binaries through the nixpkgs branch for sonesuke/okfq.
* [MIT License and Dependencies](mit-license-and-dependencies.md) - Operations rule requiring okfq to remain MIT-licensed and enforcing MIT-compatible Cargo dependency licenses, bans, and crates.io sources offline via cargo-deny.
