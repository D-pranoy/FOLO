#!/usr/bin/env bash
# Checks the PKGBUILD in an Arch container (RB-21 steps 5 and 7), from the
# repository's folder:
#
#   docker run --rm -v "$PWD:/repo:ro" archlinux:base-devel bash /repo/packaging/arch/check.sh
#
# The archive it packs holds stand-ins for the programs, so this checks the
# package and its layout, not FOLO. It installs into the container it runs in:
# never run it on a computer you use.
set -euo pipefail

repo=/repo
if [ ! -d "$repo/packaging/arch" ] || [ "$(id -u)" -ne 0 ]; then
  echo 'run this as root in a container with the repository at /repo' >&2
  exit 2
fi
step() { printf '\n== %s\n' "$*"; }
fail() { printf 'failed: %s\n' "$*" >&2; exit 1; }
# namcap's exit status doesn't tell: an error is a line with " E: "
lint() {
  local said
  said=$(namcap "$@" 2>&1)
  printf '%s\n' "$said"
  if grep -Eq ' E: |Traceback' <<<"$said"; then fail "namcap: $*"; fi
}

pacman -Syu --noconfirm --needed namcap python >/dev/null
useradd --create-home builder
work=/home/builder/folo-bin
install -d -o builder "$work"
cp "$repo/packaging/arch/PKGBUILD" "$work/"
as_builder() { (cd "$work" && runuser -u builder -- "$@"); }

step 'PKGBUILD'
as_builder makepkg --printsrcinfo | tee "$work/.SRCINFO"
depends() { grep -qx "[[:space:]]depends = $1" "$work/.SRCINFO"; }
for name in libpulse xdg-desktop-portal webkit2gtk-4.1 libayatana-appindicator; do
  depends "$name" || fail "$name is not a dependency"
done
lint "$work/PKGBUILD"

# The package below holds stand-ins and is installed without its dependencies, so
# it can't show a missing library. Instead: archives.py refuses a real program
# that needs a library outside libraries.txt, and here every library in it must
# come with a package that the PKGBUILD depends on.
step 'Every library comes with a dependency'
pacman -Fy >/dev/null
while read -r library package _; do
  case "$library" in '' | '#'* | ld-linux-aarch64.so.1) continue ;; esac
  depends "$package" || fail "$library: $package is not a dependency"
  owners=$(pacman -Fq "usr/lib/$library" | sed 's|.*/||') || fail "$library: in no Arch package"
  brought=$(LC_ALL=C pacman -Si "$package" | sed -n 's/^Depends On *: //p' | tr -s ' ' '\n' | sed 's/[<>=].*//')
  if ! grep -qxF -e "$package" -f <(printf '%s\n' "$brought") <<<"$owners"; then
    fail "$library: is in $owners, which $package doesn't bring"
  fi
  printf '%-22s %s\n' "$library" "$package"
done <"$repo/packaging/linux/libraries.txt"

step 'An archive of stand-ins'
version=$(bash -c 'source "$1" && printf %s "$_version"' - "$work/PKGBUILD")
stand_ins=$(mktemp -d)
mkdir -p "$stand_ins/folo-source/_internal/folo_source/contracts"
cp /usr/bin/true "$stand_ins/folo-source/folo-source"
cp "$repo/specs/generated/folo.schema.json" "$stand_ins/folo-source/_internal/folo_source/contracts/"
python -B "$repo/scripts/archives.py" build --type linux-headless --arch x64 --version "$version" \
  --node /usr/bin/true --agent /usr/bin/true --launcher /usr/bin/true --engine "$stand_ins/folo-source" --out "$work"
archive="folo_${version}_linux_x64.tar.gz"

step 'It refuses to build with the checksums in the repository'
sums=$(grep -E '^sha256sums_' "$work/PKGBUILD")
if grep -q SKIP <<<"$sums"; then fail 'a checksum is SKIP'; fi
if grep -q "('0\{64\}')" <<<"$sums"; then
  if as_builder makepkg --nodeps --verifysource; then fail 'the placeholder checksum was accepted'; fi
else
  echo 'the checksums are filled in: a release, nothing to refuse'
fi

step 'It builds with the checksum of that archive'
sum=$(sha256sum "$work/$archive" | cut -d' ' -f1)
sed -i "s/^sha256sums_x86_64=.*/sha256sums_x86_64=('$sum')/" "$work/PKGBUILD"
as_builder makepkg --nodeps
package=$(as_builder makepkg --packagelist)
lint "$package"

step 'It installs'
pacman -U --noconfirm --nodeps --nodeps "$package"
[ "$(cat /usr/lib/folo/install-type)" = aur ] || fail 'the install type is not aur'
[ "$(readlink -f /usr/bin/folo)" = /usr/lib/folo/folo ] || fail '/usr/bin/folo is not the node'
folo # the stand-in
for path in /usr/lib/folo/{folo-source,folo-capture,_internal/folo_source/contracts/folo.schema.json} \
  /usr/share/licenses/folo-bin/{LICENSE,THIRD_PARTY_NOTICES}; do
  [ -f "$path" ] || fail "$path is missing"
done
[ "$(getent passwd folo | cut -d: -f6)" = /var/lib/folo ] || fail 'no user folo'
[ "$(systemctl --root=/ is-enabled folo-controller.service || true)" = disabled ] || fail 'folo-controller is enabled'
[ "$(systemctl --root=/ --global is-enabled folo.service || true)" = disabled ] || fail 'folo is enabled'

step 'Units'
bash "$repo/packaging/linux/check-units.sh" /usr/lib/systemd
bash "$repo/packaging/linux/check-units.sh"
systemd-analyze security --offline=true --no-pager /usr/lib/systemd/system/folo-controller.service | tail -n 1

step 'All good'
