{ pkgs, checkLockfiles }:
let
  program = pkgs.replaceVars ./supply-chain.mjs {
    checker = "${checkLockfiles}/bin/check-lockfiles";
    yq = "${pkgs.yq-go}/bin/yq";
  };
  emptyConfig = pkgs.writeText "scanner.toml" "";
  scan = pkgs.writeShellScriptBin "check-supply-chain" ''
    project=$PWD
    cd / || exit 1
    exec ${(import ../bun.nix pkgs)}/bin/bun --no-install --no-env-file --config=${emptyConfig} ${program} "$project" "$@"
  '';
  gradleInit = pkgs.writeText "project-check.init.gradle" ''
    gradle.beforeSettings { settings ->
        def offline = gradle.startParameter.offline
        def check = settings.providers.exec {
            if (offline) environment "PROJECT_CHECK_OFFLINE", "1"
            workingDir settings.settingsDir
            commandLine "${scan}/bin/check-supply-chain", "--automatic"
            ignoreExitValue = true
        }
        def diagnostic = check.standardError.asText.get().trim()
        if (!diagnostic.isEmpty()) println(diagnostic)
        if (check.result.get().exitValue != 0) {
            throw new GradleException("Project dependency verification failed")
        }
    }
  '';
  rustcWrapper = pkgs.writeShellScript "project-check-rustc" ''
    set -euo pipefail
    if [[ -n ''${CARGO_MANIFEST_DIR:-} ]]; then
      dir=$PWD
      while [[ $dir != / && $dir != "$HOME" ]]; do
        if [[ -f $dir/Cargo.lock ]]; then
          ${scan}/bin/check-supply-chain --compile "$dir/Cargo.lock"
          break
        fi
        if [[ -e $dir/.git ]]; then break; fi
        dir=''${dir%/*}
        dir=''${dir:-/}
      done
    fi
    exec "$@"
  '';
  dispatch = pkgs.writeShellScript "project-check-dispatch" ''
    set -euo pipefail
    tool=''${0##*/}
    # Keep the caller's toolchain and environment. Skip duplicate profile links.
    for option in "$@"; do
      if [[ $option == --offline ]]; then
        export PROJECT_CHECK_OFFLINE=1
      fi
      if [[ $option == -- || $option == --command || $option == -c ]]; then break; fi
    done
    mapfile -t candidates < <(type -aP "$tool")
    if [[ $tool == uv ]]; then candidates+=(${pkgs.uv}/bin/uv); fi
    for executable in "''${candidates[@]}"; do
      if [[ $executable -ef $0 ]]; then continue; fi
      if [[ $executable != /* ]]; then continue; fi
      # Only direct help requests are inert. A child process or a Just
      # recipe may receive its own --help after the build has started.
      if [[ $tool != just && $# == 2 && ( $2 == --help || $2 == -h ) ]] ||
         [[ $# == 3 && ( $3 == --help || $3 == -h ) &&
            ( ( $tool == uv && $1 == pip ) || ( $tool == nix && $1 == flake ) ) ]]; then
        exec "$executable" "$@"
      fi
      case "$tool" in
        nix|devenv)
          if [[ $tool == nix && ''${1:-} == flake && ''${2:-} == check ]]; then
            ${scan}/bin/check-supply-chain --automatic
          fi
          for arg in "$@"; do
            case "$tool:$arg" in
              nix:develop|nix:shell|nix:print-dev-env|nix:build|nix:run|devenv:shell|devenv:test|devenv:up)
                ${scan}/bin/check-supply-chain --automatic
                break ;;
              nix:profile|nix:store|nix:eval|nix:flake|nix:config|nix:search|*:--help|*:--version) break ;;
            esac
          done ;;
        just)
          case "''${1:-}" in
            setup|install|build|check|verify|test|dev|start|fast|full) ${scan}/bin/check-supply-chain --automatic ;;
          esac ;;
        uv)
          if [[ ''${1:-} == pip ]]; then
            case "''${2:-}" in
              list|freeze|show|tree|check) exec "$executable" "$@" ;;
            esac
          fi
          case "''${1:-}" in
            sync|run|add|pip|build) ${scan}/bin/check-supply-chain --automatic-uv ;;
          esac ;;
        npm)
          case "''${1:-}" in
            ci|install|i|add|update) ${scan}/bin/check-supply-chain --automatic-npm ;;
          esac ;;
      esac
      exec "$executable" "$@"
    done
    echo "Missing underlying $tool in PATH" >&2
    exit 127
  '';
in
pkgs.runCommand "project-supply-chain" { } ''
  mkdir -p "$out/bin" "$out/share/project-check"
  ln -s ${gradleInit} "$out/share/project-check/project-check.init.gradle"
  ln -s ${rustcWrapper} "$out/share/project-check/rustc-wrapper"
  ln -s ${scan}/bin/check-supply-chain "$out/bin/"
  ln -s ${checkLockfiles}/bin/check-lockfiles "$out/bin/"
  for tool in nix devenv npm just uv; do
    ln -s ${dispatch} "$out/bin/$tool"
  done
''
