{ pkgs }:
let
  policy = pkgs.writeText "osv-scanner.toml" "";
in
pkgs.writeShellApplication {
  name = "check-lockfiles";
  text = ''
    usage() {
      echo "Usage: check-lockfiles [--refresh] LOCKFILE..."
      echo "       check-lockfiles [--refresh] --json LOCKFILE"
    }

    options=(scan source --offline --no-resolve --no-call-analysis=go --no-call-analysis=rust --config ${policy})
    case "''${1:-}" in
      --help|-h) usage; exit 0 ;;
      --refresh) options+=(--download-offline-databases); shift ;;
    esac
    if [[ ''${1:-} == --json ]]; then
      shift
      if (( $# != 1 )); then
        usage >&2
        exit 2
      fi
      options+=(--format=json --all-packages)
    fi
    if (( $# == 0 )); then
      usage >&2
      exit 2
    fi

    for file in "$@"; do
      if [[ ! -f $file || ! -s $file ]]; then
        printf 'Expected a nonempty lockfile at %s\n' "$file" >&2
        exit 2
      fi
      # OSV can treat npm dependencies without a resolved source as local.
      if [[ ''${file##*/} == package-lock.json ]]; then
        if ! ${pkgs.jq}/bin/jq -e '
          all((.packages // {}) | to_entries[]
              | select(.key | test("(^|/)node_modules/"))
              | select(.value.link != true);
            .value.resolved | type == "string" and length > 0
          )
        ' < "$file" >/dev/null; then
          echo "Cannot check $file. Check for invalid JSON or missing resolved sources." >&2
          exit 2
        fi
      fi
      ${pkgs.osv-scanner}/bin/osv-scanner "''${options[@]}" --lockfile="$file"
    done
  '';
}
