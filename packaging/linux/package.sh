#!/usr/bin/env bash
# Build and package pdf-translate for Linux (<arch> is x86_64 or aarch64):
#
#   $DIST/pdf-translate-<version>-linux-<arch>.AppImage       any distro with glibc >= the build host's
#   $DIST/pdf-translate-<version>-linux-<arch>.AppImage.zsync delta updates (needs zsyncmake)
#   $DIST/pdf-translate-<version>-linux-<arch>.deb            Debian, Ubuntu, Mint, Pop!_OS, ...
#   $DIST/pdf-translate-<version>-linux-<arch>.rpm            Fedora, openSUSE, RHEL, ...
#   $DIST/pdf-translate-<version>-linux-<arch>.tar.gz         plain FHS-style tree (usr/bin, usr/share)
#
# Every format stages the same FHS tree: the binary in usr/bin, plus
# usr/share/applications/pdf-translate.desktop and the icons under
# usr/share/icons/hicolor, so the app registers in the start menu and as an
# "Open with" for PDFs. The AppImage additionally carries the desktop file and
# icon at its root, which is what desktop integration (AppImageLauncher,
# appimaged, or a manual copy to ~/.local/share/applications) picks up.
#
# Usage: packaging/linux/package.sh [--skip-build] [--formats "appimage deb rpm tar"]
#
# Needs: cargo, curl and the network (appimagetool and the AppImage runtime are
# downloaded and SHA-256 verified when missing); nfpm for deb/rpm
# (https://nfpm.goreleaser.com). Build on an old distro (glibc 2.35, e.g.
# Ubuntu 22.04) so the binaries run on newer ones. Optional: desktop-file-validate,
# zsyncmake. Set GITHUB_REPOSITORY (default: the origin remote) to embed AppImage
# update information; without it the .zsync is not written.
set -euo pipefail
HERE="$(CDPATH= cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(CDPATH= cd -- "$HERE/../.." && pwd)"
APP_ID=pdf-translate

SKIP_BUILD=0
FORMATS="appimage deb rpm tar"
while [[ $# -gt 0 ]]; do
  case "$1" in
    --skip-build) SKIP_BUILD=1; shift ;;
    --formats) FORMATS="$2"; shift 2 ;;
    -h | --help) sed -n '2,17p' "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

ARCH="$(uname -m)"
case "$ARCH" in
  x86_64) DEB_ARCH=amd64 ;;
  aarch64 | arm64) ARCH=aarch64; DEB_ARCH=arm64 ;;
  *) echo "unsupported architecture $ARCH" >&2; exit 2 ;;
esac
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)"
BASENAME="pdf-translate-$VERSION-linux-$ARCH"
CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
BIN="$CARGO_TARGET_DIR/release"
DIST="${DIST:-$ROOT/dist}"
WORK="$CARGO_TARGET_DIR/linux-package"
STAGE="$WORK/root"
rm -rf "$WORK"
mkdir -p "$DIST"

echo "==> pdf-translate $VERSION for Linux $ARCH ($FORMATS)"

if [[ "$SKIP_BUILD" = 0 ]]; then
  (cd "$ROOT" && cargo build --release --locked)
fi

# ---- stage an FHS tree (shared by every format) ----------------------------------------------
install -Dm755 "$BIN/pdf-translate" "$STAGE/usr/bin/pdf-translate"
strip "$STAGE/usr/bin/pdf-translate" 2>/dev/null || true
install -Dm644 "$HERE/$APP_ID.desktop" "$STAGE/usr/share/applications/$APP_ID.desktop"
cp -R "$ROOT/assets/app-icon/hicolor" "$STAGE/usr/share/icons/"

if command -v desktop-file-validate >/dev/null 2>&1; then
  desktop-file-validate "$STAGE/usr/share/applications/$APP_ID.desktop"
fi

has() { case " $FORMATS " in *" $1 "*) return 0 ;; *) return 1 ;; esac; }
warn() { echo "warning: $*" >&2; }
verify_sha256() {
  local expected="$1"
  local target="$2"
  printf '%s  %s\n' "$expected" "$target" | sha256sum -c -
}

# ---- .tar.gz ---------------------------------------------------------------------------------
if has tar; then
  mkdir -p "$WORK/tar"
  cp -R "$STAGE/usr" "$WORK/tar/$BASENAME"
  tar -C "$WORK/tar" -czf "$DIST/$BASENAME.tar.gz" "$BASENAME"
  echo "wrote $DIST/$BASENAME.tar.gz"
fi

# ---- .deb / .rpm -----------------------------------------------------------------------------
if has deb || has rpm; then
  command -v nfpm >/dev/null 2>&1 || { echo "error: nfpm not found (https://nfpm.goreleaser.com)" >&2; exit 1; }
  export VERSION
  export RELEASE=1
  export NFPM_ARCH="$DEB_ARCH"
  # nfpm expands env vars in fields like `version`, but not in `contents[].src`.
  sed "s|\${STAGE}|$STAGE|g" "$HERE/nfpm.yaml" > "$WORK/nfpm.yaml"
  for fmt in deb rpm; do
    if has "$fmt"; then (cd "$ROOT" && nfpm package -f "$WORK/nfpm.yaml" -p "$fmt" -t "$DIST/$BASENAME.$fmt"); fi
  done
fi

# ---- AppImage --------------------------------------------------------------------------------
if has appimage; then
  APPIMAGETOOL_VERSION=1.9.1
  case "$ARCH" in
    x86_64) APPIMAGETOOL_SHA256=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0 ;;
    aarch64) APPIMAGETOOL_SHA256=f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158 ;;
  esac
  # appimagetool otherwise fetches the unpinned type2-runtime `continuous` build and embeds it.
  APPIMAGE_RUNTIME_VERSION=20251108
  case "$ARCH" in
    x86_64) APPIMAGE_RUNTIME_SHA256=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d ;;
    aarch64) APPIMAGE_RUNTIME_SHA256=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444 ;;
  esac
  APPDIR="$WORK/pdf-translate.AppDir"
  cp -R "$STAGE" "$APPDIR"
  ln -s usr/bin/pdf-translate "$APPDIR/AppRun"
  cp "$HERE/$APP_ID.desktop" "$APPDIR/$APP_ID.desktop"
  cp "$ROOT/assets/app-icon/pdf-translate.png" "$APPDIR/$APP_ID.png"
  ln -s "$APP_ID.png" "$APPDIR/.DirIcon"

  TOOL="${APPIMAGETOOL:-$(command -v appimagetool || true)}"
  if [[ -z "$TOOL" ]]; then
    TOOL="$CARGO_TARGET_DIR/appimagetool-$APPIMAGETOOL_VERSION-$ARCH.AppImage"
    if [[ ! -x "$TOOL" ]]; then
      download="$TOOL.download"
      curl --proto '=https' -fsSL -o "$download" \
        "https://github.com/AppImage/appimagetool/releases/download/$APPIMAGETOOL_VERSION/appimagetool-$ARCH.AppImage"
      verify_sha256 "$APPIMAGETOOL_SHA256" "$download"
      chmod 755 "$download"
      mv "$download" "$TOOL"
    fi
    verify_sha256 "$APPIMAGETOOL_SHA256" "$TOOL"
  fi
  RUNTIME="$CARGO_TARGET_DIR/appimage-runtime-$APPIMAGE_RUNTIME_VERSION-$ARCH"
  if [[ ! -f "$RUNTIME" ]]; then
    download="$RUNTIME.download"
    curl --proto '=https' -fsSL -o "$download" \
      "https://github.com/AppImage/type2-runtime/releases/download/$APPIMAGE_RUNTIME_VERSION/runtime-$ARCH"
    verify_sha256 "$APPIMAGE_RUNTIME_SHA256" "$download"
    mv "$download" "$RUNTIME"
  fi
  verify_sha256 "$APPIMAGE_RUNTIME_SHA256" "$RUNTIME"
  # Absolute paths, because appimagetool runs in $DIST below (CARGO_TARGET_DIR or APPIMAGETOOL
  # may be relative).
  OUT="$(cd "$DIST" && pwd)/$BASENAME.AppImage"
  APPDIR="$(cd "$APPDIR" && pwd)"
  TOOL="$(cd "$(dirname "$TOOL")" && pwd)/$(basename "$TOOL")"
  RUNTIME="$(cd "$(dirname "$RUNTIME")" && pwd)/$(basename "$RUNTIME")"
  # A .zsync left by an earlier run would hide a missing zsyncmake and describe another file.
  rm -f "$OUT.zsync"
  # Update information: AppImageUpdate and the like read it from the file and fetch only the
  # blocks that changed in a newer release, through the .zsync published next to each AppImage
  # on GitHub Releases. `latest` is the newest published release that is not a pre-release.
  UPDATE_ARGS=()
  if [[ -n "${GITHUB_REPOSITORY:-}" ]]; then
    UPDATE_ARGS=(-u "gh-releases-zsync|${GITHUB_REPOSITORY%%/*}|${GITHUB_REPOSITORY#*/}|latest|pdf-translate-*-linux-$ARCH.AppImage.zsync")
  else
    warn "GITHUB_REPOSITORY not set, so no update information is embedded and no .zsync is written"
  fi
  # Extract-and-run: works without FUSE (containers, CI). The output embeds the static runtime,
  # so users don't need libfuse2 either. With zsyncmake on the host appimagetool also writes the
  # .zsync, into its working directory, hence the cd.
  (cd "$DIST" && ARCH="$ARCH" APPIMAGE_EXTRACT_AND_RUN=1 "$TOOL" --no-appstream --runtime-file "$RUNTIME" "${UPDATE_ARGS[@]}" "$APPDIR" "$OUT")
  echo "wrote $OUT"
  if [[ -s "$OUT.zsync" ]]; then
    echo "wrote $OUT.zsync"
  else
    warn "zsyncmake not found, so $OUT.zsync was not written; AppImage delta updates need it"
  fi
fi

"$STAGE/usr/bin/pdf-translate" --help >/dev/null
echo "==> done"
ls -lh "$DIST"
