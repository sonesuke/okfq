{
  description = "okfq development environment";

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
    in
    {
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
