#!/usr/bin/env bash
# Checks the systemd units with the systemd of this computer (RB-21 step 7):
#
#   packaging/linux/check-units.sh [<folder with user/ and system/>]
#
# It needs the programs the units start (stand-ins will do) in /usr/lib/folo and
# the user `folo`: CI makes both. Without an argument it checks the units beside
# itself, and the reserved capture unit under the name a package would give it.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
units=${1:-$here/systemd}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-$work}

install -m644 "$units"/system/folo-controller.service "$units"/user/folo.service "$work"
capture="$units/user/app-io.github.d-pranoy.folo-capture.service"
if [ -e "$capture" ]; then
  # A "-" of the application id is escaped in a unit's name; see the unit
  install -m644 "$capture" "$work/app-io.github.d\\x2dpranoy.folo\\x2dcapture.service"
fi

failed=0
verify() { # <--system|--user> <unit>
  local said status=0
  said=$(systemd-analyze "$1" --man=no verify "$2" 2>&1) || status=$?
  # An unknown or malformed setting is only a warning to systemd-analyze, and it
  # also reports on the distribution's own units: any word about ours is a failure
  if [ "$status" -ne 0 ] || grep -qi folo <<<"$said"; then
    printf '%s: status %s\n%s\n' "$2" "$status" "$said" >&2
    failed=1
  else
    printf '%s: ok\n' "$(basename "$2")"
  fi
}
verify --system "$work/folo-controller.service"
for unit in "$work"/folo.service "$work"/app-*.service; do
  if [ -e "$unit" ]; then verify --user "$unit"; fi
done
exit "$failed"
