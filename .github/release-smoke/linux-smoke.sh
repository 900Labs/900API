#!/usr/bin/env bash
set -euo pipefail
[[ $# == 4 ]] || { echo 'Usage: linux-smoke.sh CANDIDATE_APPIMAGE BASELINE_APPIMAGE CANDIDATE_RPM BASELINE_RPM' >&2; exit 2; }
for artifact in "$@"; do [[ "$artifact" = /* && -f "$artifact" ]] || { echo "Missing absolute artifact: $artifact" >&2; exit 2; }; done
script_dir=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/900api-linux-smoke.XXXXXX")
trap 'rm -rf "$work"' EXIT
# AppImages use the supported built-in extract-and-run mode; no FUSE mount.
cp "$1" "$work/candidate.AppImage"
cp "$2" "$work/baseline.AppImage"
chmod +x "$work/"*.AppImage
for image in "$work/baseline.AppImage" "$work/candidate.AppImage"; do
  # Type-2 AppImage magic and ELF64 little-endian x86-64 architecture.
  test "$(od -An -tx1 -j8 -N3 "$image" | tr -d " \n")" = 414902
  test "$(od -An -tx1 -j0 -N6 "$image" | tr -d " \n")" = 7f454c460201
  test "$(od -An -tx1 -j18 -N2 "$image" | tr -d " \n")" = 3e00
done
export APPIMAGE_EXTRACT_AND_RUN=1
run_appimage() {
 dbus-run-session -- xvfb-run -a bash "$script_dir/linux-profile.sh" "$1" "$2" "$3"
}
run_appimage baseline "$work/baseline.AppImage" "$work/upgrade-profile"
run_appimage upgraded "$work/candidate.AppImage" "$work/upgrade-profile"
run_appimage clean "$work/candidate.AppImage" "$work/fresh-profile"
unset APPIMAGE_EXTRACT_AND_RUN
# Copy into a dedicated bind mount so arbitrary artifact paths need not be shared.
mkdir "$work/container"
cp "$3" "$work/container/candidate.rpm"
cp "$4" "$work/container/baseline.rpm"
cp "$script_dir/linux-profile.sh" "$work/container/profile.sh"
chmod -R a+rX "$work/container"
docker run --rm --network bridge -v "$work/container:/artifacts:ro" fedora:44@sha256:b189269dfee735c54ebcd3b4e43ff2dc0d4a4b07855468970217c9df57968eb0 bash -euxo pipefail -c '
 dnf -y install gtk3 webkit2gtk4.1 xorg-x11-server-Xvfb xwininfo xprop sqlite dbus-x11 mesa-dri-drivers shadow-utils
 package=$(rpm -qp --qf "%{NAME}" /artifacts/baseline.rpm)
 test "$(rpm -qp --qf "%{NAME}" /artifacts/candidate.rpm)" = "$package"
 test "$(rpm -qp --qf "%{VERSION}" /artifacts/baseline.rpm)" = 0.2.1
 test "$(rpm -qp --qf "%{VERSION}" /artifacts/candidate.rpm)" = 0.2.2
 test "$(rpm -qp --qf "%{ARCH}" /artifacts/baseline.rpm)" = x86_64
 test "$(rpm -qp --qf "%{ARCH}" /artifacts/candidate.rpm)" = x86_64
 useradd -m smoketest
 run_profile() { runuser -u smoketest -- dbus-run-session -- xvfb-run -a bash /artifacts/profile.sh "$1" /usr/bin/api900 "/home/smoketest/$2"; }
 dnf -y install /artifacts/baseline.rpm
 test "$(rpm -q --qf "%{VERSION}" "$package")" = 0.2.1
 run_profile baseline upgrade
 dnf -y upgrade /artifacts/candidate.rpm
 test "$(rpm -q --qf "%{VERSION}" "$package")" = 0.2.2
 run_profile upgraded upgrade
 dnf -y remove "$package"
 dnf -y install /artifacts/candidate.rpm
 test "$(rpm -q --qf "%{VERSION}" "$package")" = 0.2.2
 run_profile clean fresh
'
