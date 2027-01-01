# Fixtures of the format tests

`format/inline/<case>.input.md` is an input, and `format/inline/<case>.expected.md` is the body that the reference formatter of [`docs/behaviors/format.md`](../../docs/behaviors/format.md) prints for it: Prettier `3.10.3` with its default options and `embeddedLanguageFormatting: "off"`. `tests/format_cli.rs` compares the output of `okfq format` with the expected bodies, so CI does not need Node.js.

The expected bodies are never edited by hand. After adding or changing an input, regenerate them from the root of the repository:

```sh
nix shell nixpkgs#nodejs -c sh -c '
  for input in tests/fixtures/format/inline/*.input.md; do
    npx --yes prettier@3.10.3 --parser markdown --embedded-language-formatting=off \
      --no-config --no-editorconfig < "$input" > "${input%.input.md}.expected.md"
  done'
```
