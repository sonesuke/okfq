{
  description = "okfq: prebuilt release binaries as fixed-output derivations";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";

  outputs =
    { nixpkgs, ... }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "aarch64-darwin"
      ];
      forAllSystems = nixpkgs.lib.genAttrs systems;

      # Rewritten only by the release workflow.
      # Schema: { version, systems.<system> = { url, hash } }.
      rawSources =
        if builtins.pathExists ./sources.json then
          builtins.fromJSON (builtins.readFile ./sources.json)
        else
          null;
      sources =
        if builtins.isAttrs rawSources then
          rawSources
        else
          {
            version = null;
            systems = { };
          };

      hasSource = system: sources.version != null && (sources.systems ? ${system});

      # Each okfq-<system>.tar.gz holds the `okfq` executable at its top level.
      mkOkfq =
        pkgs:
        let
          source = sources.systems.${pkgs.stdenv.hostPlatform.system};
        in
        pkgs.stdenvNoCC.mkDerivation {
          pname = "okfq";
          inherit (sources) version;

          src = pkgs.fetchurl { inherit (source) url hash; };
          sourceRoot = ".";

          dontConfigure = true;
          dontBuild = true;
          dontFixup = true;

          installPhase = ''
            runHook preInstall
            install -Dm755 okfq "$out/bin/okfq"
            runHook postInstall
          '';

          meta = {
            description = "CLI for querying and validating Open Knowledge Format (OKF) bundles";
            homepage = "https://github.com/sonesuke/okfq";
            license = pkgs.lib.licenses.mit;
            mainProgram = "okfq";
            platforms = systems;
          };
        };
    in
    {
      packages = forAllSystems (
        system:
        if hasSource system then
          let
            okfq = mkOkfq nixpkgs.legacyPackages.${system};
          in
          {
            inherit okfq;
            default = okfq;
          }
        else
          { }
      );

      overlays.default =
        final: prev: if hasSource prev.stdenv.hostPlatform.system then { okfq = mkOkfq final; } else { };
    };
}
