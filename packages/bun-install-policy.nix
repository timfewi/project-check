{ pkgs, checkLockfiles }:
let
  scanner = pkgs.replaceVars ./bun-scanner.mjs { inherit checkLockfiles; };
in
pkgs.writeText "bun-install-policy.toml" ''
  [install]
  ignoreScripts = true
  minimumReleaseAge = 259200

  [install.security]
  scanner = "${scanner}"
''
