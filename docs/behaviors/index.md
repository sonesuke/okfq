# Behaviors

* [validate](validate.md) - Expected behavior of okfq validate for checking OKF v0.3 bundle conformance and reporting errors and warnings under the bundle root specified with --bundle.
* [deadlinks](deadlinks.md) - Expected behavior of okfq deadlinks for checking in-bundle Markdown links and OKF path fields under the bundle root specified with --bundle and reporting broken targets.
* [format](format.md) - Expected behavior of okfq format for normalizing YAML 1.2 frontmatter and Markdown bodies with UAX #11-aligned GFM tables, or checking formatting read-only with --check, under the bundle root specified with --bundle or the current working directory when --bundle is omitted.
* [find](find.md) - Expected behavior of okfq find for listing concepts of an OKF v0.3 bundle as sorted bundle-relative file paths, filtered by tags, type, frontmatter fields, content text or regular expression, lifecycle status, trust tier, and staleness, under the bundle root specified with --bundle or the current working directory when --bundle is omitted, strictly read-only.
