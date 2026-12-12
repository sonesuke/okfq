# Design Rules

* [Rust Formatting and Linting](rust-formatting-and-linting.md) - Source-level rule requiring okfq Rust source files to pass rustfmt and clippy conformance checks without warnings.
* [Pure Core and I/O Separation](pure-core-and-io-separation.md) - Source-level rule separating pure OKF parsing and checking modules from CLI and filesystem I/O adapter modules in okfq.
* [Explicit Error Handling](explicit-error-handling.md) - Source-level rule requiring okfq Rust code to propagate typed errors and findings explicitly without panicking on untrusted bundle inputs or CLI arguments.
* [Bundle-Root Path Isolation](bundle-root-path-isolation.md) - Source-level rule confining okfq filesystem access and path resolution to a canonical bundle root while excluding dot-paths and external-target symbolic links.
