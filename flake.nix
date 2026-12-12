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
      forAllSystems =
        f:
        nixpkgs.lib.genAttrs systems (
          system:
          f (
            import nixpkgs {
              inherit system;
              config = {
                allowUnfreePredicate = pkg: builtins.elem (nixpkgs.lib.getName pkg) [ "terraform" ];
              };
            }
          )
        );
    in
    {
      devShells = forAllSystems (
        pkgs:
        let
          ciPackages = with pkgs; [
            terraform
            tflint
            nixfmt
            statix
            deadnix
            actionlint
            rustc
            cargo
            clippy
            rustfmt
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
