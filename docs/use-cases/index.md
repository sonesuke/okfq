# Use Cases

* [Validate an OKF Bundle](validate-bundle.md) - Scenarios in which Developer validates an OKF bundle for OKF v0.3 conformance and optional per-type JSON Schema frontmatter validation via bundle-root .schema/ by running validate.
* [Check an OKF Bundle for Broken Links](check-deadlinks.md) - Scenarios in which Developer checks an OKF bundle for broken in-bundle Markdown links and OKF path fields by running deadlinks.
* [Format an OKF Bundle](format-bundle.md) - Scenarios in which Developer formats an OKF bundle in place or checks bundle formatting read-only by running format.
* [Find Concepts in an OKF Bundle](find-concepts.md) - Scenarios in which Developer lists and filters concepts of an OKF bundle as sorted bundle-relative file paths by running find.
* [Traverse Links in an OKF Bundle](traverse-links.md) - Scenarios in which Developer traverses concept-to-concept Markdown link and OKF path-field edges of an OKF bundle graph from a starting concept by running links.
* [Show a Table of Contents for an OKF Bundle](show-toc.md) - Scenarios in which Developer displays a nested Markdown table of contents of an OKF bundle or subdirectory down to a chosen expansion depth by running toc.
* [Show CLI Help for okfq](show-help.md) - Scenarios in which Developer displays global CLI usage or subcommand-specific help for okfq on standard output without accessing the filesystem by running help.
* [Show Installed Version of okfq](show-version.md) - Scenarios in which Developer displays the installed okfq semantic version or version subcommand help on standard output without accessing the filesystem by running version.
* [Index an OKF Bundle](index-bundle.md) - Scenarios in which Developer builds, updates, lists, or prunes per-bundle Japanese and English BM25 full-text search indexes for OKF bundles under the platform cache directory by running build-index.
* [Search Concepts in an OKF Bundle](search-concepts.md) - Scenarios in which Developer runs ranked Japanese and English BM25 full-text queries against a per-bundle search index of an OKF bundle by running search.
