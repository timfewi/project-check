{ pkgs }:
pkgs.runCommand "project-check-quality-rules" { } ''
  mkdir -p "$out"
  cp ${../.semgrep/portable}/*.yml "$out/"
  cd "$out"
  ${pkgs.coreutils}/bin/sha256sum *.yml > SHA256SUMS
''
