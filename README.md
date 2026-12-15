# okfq

okfq — CLI for querying, validating, and formatting Open Knowledge Format (OKF v0.3) bundles

## What is OKF?

OKF (Open Knowledge Format) v0.3 is a specification for a bundle: a directory tree rooted at a single bundle root that contains UTF-8 Markdown files with frontmatter. `okfq` obeys it as stated in the conformance constraint [docs/constraints/specifications/okf-v0-3-conformance.md](docs/constraints/specifications/okf-v0-3-conformance.md), and the specification bundle of this repository is rooted at [docs/index.md](docs/index.md).

## Commands

| Command                                    | What it does                                                                                 |
| ------------------------------------------ | -------------------------------------------------------------------------------------------- |
| [`validate`](docs/behaviors/validate.md)   | Checks OKF v0.3 conformance and optional per-`type` JSON Schema frontmatter validation.      |
| [`deadlinks`](docs/behaviors/deadlinks.md) | Checks in-bundle Markdown links and OKF path fields and reports broken targets.              |
| [`format`](docs/behaviors/format.md)       | Formats all in-bundle `.md` files (`--check` verifies formatting without modifying files).   |
| [`find`](docs/behaviors/find.md)           | Lists the concepts of a bundle that satisfy every given filter.                              |
| [`links`](docs/behaviors/links.md)         | Traverses the concept-to-concept graph from a concept up to a chosen depth.                  |
| [`toc`](docs/behaviors/toc.md)             | Displays a deterministic nested Markdown bullet list table of contents.                      |
| [`index`](docs/behaviors/build-index.md)   | Builds or updates the per-bundle Japanese and English BM25 full-text search index.           |
| [`search`](docs/behaviors/search.md)       | Runs a ranked Japanese and English BM25 full-text query against the per-bundle search index. |
| [`help`](docs/behaviors/help.md)           | Displays global or subcommand-specific CLI usage.                                            |
| [`version`](docs/behaviors/version.md)     | Displays the installed `okfq` semantic version.                                              |

## Install

Run directly with Nix:

```sh
nix run github:sonesuke/okfq
```

Install into your Nix profile:

```sh
nix profile install github:sonesuke/okfq
```

These commands are unpinned; once releases exist, pinning to a release tag such as `github:sonesuke/okfq/v0.1.0` is recommended.

From source, inside a clone of this repository:

```sh
nix develop
cargo build --locked
```

Prebuilt binaries are served from a signed binary cache. `flake.nix` declares the substituter and the public key via `nixConfig`; confirm the prompt once (or pass `--accept-flake-config`) to substitute without compiling. On a multi-user Nix installation (Determinate Nix, nix-darwin, NixOS) the daemon ignores the flake `nixConfig` unless the invoking user is in `trusted-users`; confirming the prompt does not help, and the symptom is `warning: ignoring untrusted substituter` (and `ignoring the client-specified setting 'trusted-public-keys'`) on every `nix` call. In that case, add `extra-trusted-substituters` and `extra-trusted-public-keys` to the daemon configuration and restart the daemon; the exact values and per-platform steps are in the rolling [`cache` Release notes](https://github.com/sonesuke/okfq/releases/tag/cache).

## Development

Enter the development environment with `direnv allow` (`.envrc` contains `use flake`) or `nix develop`.

CI (`.github/workflows/ci.yml`) runs the exact checks below inside `nix develop .#ci`; run them before opening a Pull Request:

```sh
nixfmt --check flake.nix
statix check
deadnix --fail
actionlint
tofu fmt -check -recursive bootstrap
tflint --chdir=bootstrap
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo deny check licenses bans sources
cargo run --locked -- validate --strict --bundle docs
cargo run --locked -- deadlinks --bundle docs
cargo run --locked -- format --check --bundle docs
```

## Documentation

- [docs/index.md](docs/index.md) — the bundle root of the `docs/` specification (behaviors, designs, constraints, actors, use cases).
- [docs/designs/repository-governance.md](docs/designs/repository-governance.md) — the repository governance rule.
- [AGENTS.md](AGENTS.md) — the repository instructions for agents (language and development conventions, trusted authors).

## License

MIT, see [LICENSE](LICENSE).
