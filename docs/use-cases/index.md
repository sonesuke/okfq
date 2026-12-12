# Use Cases

* [Validate an OKF Bundle](validate-bundle.md) - Developer validates an OKF bundle by specifying the bundle root with --bundle and running validate.
* [Check an OKF Bundle for Broken Links](check-deadlinks.md) - Developer checks an OKF bundle for broken links by specifying the bundle root with --bundle and running deadlinks.
* [Format an OKF Bundle](format-bundle.md) - Developer formats an OKF bundle in place or checks bundle formatting read-only by running format with --bundle or against the current working directory when --bundle is omitted.
* [Find Concepts in an OKF Bundle](find-concepts.md) - Developer lists the concepts of an OKF bundle as sorted bundle-relative file paths, filtered by tags, type, frontmatter fields, content text or regular expression, lifecycle status, trust tier, and staleness, by running find with --bundle or against the current working directory when --bundle is omitted.
* [Traverse Links in an OKF Bundle](traverse-links.md) - Developer traverses concept-to-concept Markdown link and OKF path-field edges of an OKF bundle graph from a starting concept and lists reached concepts as sorted bundle-relative file paths by running links with --bundle or against the current working directory when --bundle is omitted.
* [Show a Table of Contents for an OKF Bundle](show-toc.md) - Developer displays a nested Markdown table of contents of an OKF bundle or subdirectory down to a chosen subdirectory expansion depth by running toc with --bundle or against the current working directory when --bundle is omitted.
* [Show CLI Help for okfq](show-help.md) - Developer displays global CLI usage or subcommand-specific help for any supported okfq subcommand on standard output without accessing the filesystem by running help, --help, or -h.
* [Show Installed Version of okfq](show-version.md) - Developer displays the installed okfq semantic version on standard output without accessing the filesystem by running version, --version, or -V.
