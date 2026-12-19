# okfq (nixpkgs branch)

Prebuilt [okfq](https://github.com/sonesuke/okfq) binaries as Nix fixed-output derivations. Nothing is compiled, and no substituter or trust setting is needed.

Supported systems: `x86_64-linux`, `aarch64-linux`, `aarch64-darwin`.

## Use

Add the branch as a flake input and apply the overlay:

```nix
{
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
  inputs.okfq.url = "github:sonesuke/okfq/nixpkgs";

  outputs = { nixpkgs, okfq, ... }: {
    # pkgs.okfq is now available:
    # pkgs = import nixpkgs { system = "aarch64-darwin"; overlays = [ okfq.overlays.default ]; };
  };
}
```

Or run it directly:

```sh
nix run github:sonesuke/okfq/nixpkgs
```

## About this branch

This branch holds only Nix expressions (`flake.nix`, `flake.lock`, `sources.json`, `README.md`). It is updated automatically, and only, by the release workflow of `sonesuke/okfq`, which rewrites `sources.json` after uploading each release's archives. Do not push to it by hand.

`sources.json` schema:

```json
{ "version": "X.Y.Z", "systems": { "<system>": { "url": "<release asset URL>", "hash": "<SRI sha256>" } } }
```

Each `okfq-<system>.tar.gz` must contain the `okfq` executable at the top level of the archive (no wrapping directory). Before the first release, `version` is `null` and no packages are exposed.
