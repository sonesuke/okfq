{
  description = "okfq CLI package and development environment";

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
          mkOkfq =
            {
              lib,
              rustPlatform,
              pkg-config,
              zstd,
            }:
            rustPlatform.buildRustPackage {
              pname = cargoToml.package.name;
              version = cargoToml.package.version;
              src = ./.;
              cargoLock.lockFile = ./Cargo.lock;
              nativeBuildInputs = [ pkg-config ];
              buildInputs = [ zstd ];
              doCheck = true;
              meta = {
                description = "CLI for querying and validating Open Knowledge Format (OKF) bundles";
                homepage = "https://github.com/sonesuke/okfq";
                license = lib.licenses.mit;
                mainProgram = "okfq";
                platforms = systems;
              };
            };
          okfq = pkgs.callPackage mkOkfq { };
        in
        {
          inherit okfq;
          default = okfq;
        }
        # Self-contained binary for the release archives, which the nixpkgs branch installs unchanged.
        // {
          okfq-release =
            if pkgs.stdenv.hostPlatform.isLinux then
              # Statically linked musl binary, zstd included.
              pkgs.pkgsStatic.callPackage mkOkfq { }
            else
              # Static zstd; libiconv rewritten to the macOS system library, then re-signed ad hoc.
              (pkgs.callPackage mkOkfq { zstd = pkgs.zstd.override { static = true; }; }).overrideAttrs (old: {
                nativeBuildInputs = old.nativeBuildInputs ++ [ pkgs.darwin.autoSignDarwinBinariesHook ];
                preFixup = ''
                  for lib in $(otool -L "$out/bin/okfq" | awk '/libiconv/ { print $1 }'); do
                    install_name_tool -change "$lib" /usr/lib/libiconv.2.dylib "$out/bin/okfq"
                  done
                '';
              });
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
