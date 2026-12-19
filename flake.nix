{
  description = "okfq CLI package and development environment";

  nixConfig = {
    extra-substituters = [ "https://github.com/sonesuke/okfq/releases/download/cache/" ];
    extra-trusted-public-keys = [ "okfq-1:CIOttg5xfrFK9KdYg2nTh6Ag/wpZuNwZkq2kVxBNvmg=" ];
  };

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
  };

  outputs =
    { nixpkgs, ... }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "aarch64-darwin"
      ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
      cargoToml = builtins.fromTOML (builtins.readFile ./Cargo.toml);
    in
    {
      packages = forAllSystems (
        pkgs:
        let
          okfq = pkgs.rustPlatform.buildRustPackage {
            pname = cargoToml.package.name;
            version = cargoToml.package.version;
            src = ./.;
            cargoLock.lockFile = ./Cargo.lock;
            nativeBuildInputs = [ pkgs.pkg-config ];
            buildInputs = [ pkgs.zstd ];
            doCheck = true;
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
          inherit okfq;
          default = okfq;
        }
      );

      devShells = forAllSystems (
        pkgs:
        let
          ciPackages = with pkgs; [
            opentofu
            tflint
            nixfmt
            statix
            deadnix
            actionlint
            rustc
            cargo
            cargo-deny
            cargo-nextest
            clippy
            rustfmt
            (pkgs.python3.withPackages (ps: [ ps.pyyaml ]))
          ];
        in
        {
          ci = pkgs.mkShell {
            packages = ciPackages;
          };

          default = pkgs.mkShell {
            packages = ciPackages ++ [ pkgs.rust-analyzer ];
          };
        }
      );

      formatter = forAllSystems (pkgs: pkgs.nixfmt-tree);
    };
}
