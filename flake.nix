{
  description = "Portable, argv-only project verification runner (project-check)";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";

  outputs =
    { nixpkgs, ... }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "aarch64-darwin"
      ];
      # The pinned nixpkgs has dropped Intel macOS entirely. That platform uses
      # the native Rust binaries and portable installer instead of this flake.
      forAllSystems = nixpkgs.lib.genAttrs systems;
    in
    {
      packages = forAllSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          projectCheck = pkgs.callPackage ./packages/project-check.nix { };
          checkLockfiles = pkgs.callPackage ./packages/check-lockfiles.nix { };
          qualityRules = pkgs.callPackage ./packages/quality-rules.nix { };
        in
        {
          default = projectCheck;
          project-check = projectCheck;
          bun-install-policy = pkgs.callPackage ./packages/bun-install-policy.nix { inherit checkLockfiles; };
          check-lockfiles = checkLockfiles;
          supply-chain = pkgs.callPackage ./packages/supply-chain.nix { inherit checkLockfiles; };
          project-check-core = pkgs.callPackage ./packages/project-check-core.nix { };
          project-docs = pkgs.callPackage ./packages/project-docs.nix { };
          quality-rules = qualityRules;
        }
      );

      checks = forAllSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          checkLockfiles = pkgs.callPackage ./packages/check-lockfiles.nix { };
          qualityRules = pkgs.callPackage ./packages/quality-rules.nix { };
        in
        {
          # Native contracts and linting do not depend on the Semgrep package.
          rust-tests = pkgs.callPackage ./packages/project-check-core.nix { };
          supply-chain = pkgs.callPackage ./packages/supply-chain-check.nix {
            supplyChain = pkgs.callPackage ./packages/supply-chain.nix { inherit checkLockfiles; };
          };
          check-lockfiles = pkgs.callPackage ./packages/check-lockfiles-check.nix {
            inherit checkLockfiles;
            bunPolicy = pkgs.callPackage ./packages/bun-install-policy.nix { inherit checkLockfiles; };
          };
          semgrep-compatibility = import ./tests/semgrep-compatibility.nix { inherit pkgs; };
          # Round-trips the immutable portable rules against their positive and
          # negative fixtures through the real Semgrep scanner. Opt-in: it builds
          # Semgrep.
          quality-rules = pkgs.callPackage ./packages/quality-rules-check.nix {
            inherit qualityRules;
          };
        }
      );

      devShells = forAllSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
        in
        {
          default = pkgs.mkShell {
            packages = import ./packages/development-tools.nix { inherit pkgs; };
          };
        }
      );

      formatter = forAllSystems (system: nixpkgs.legacyPackages.${system}.nixfmt);
    };
}
