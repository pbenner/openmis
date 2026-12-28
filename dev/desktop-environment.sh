# Optional workspace-local Ubuntu desktop development libraries; source after environment.sh.
OPENMIS_DESKTOP_ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)/.cache/desktop-sysroot"
if [ ! -d "$OPENMIS_DESKTOP_ROOT/usr/lib/x86_64-linux-gnu/pkgconfig" ]; then
    printf '%s\n' 'Local desktop dependencies are absent; use the documented system packages.' >&2
    unset OPENMIS_DESKTOP_ROOT
    return 1
fi
export PKG_CONFIG_PATH="$OPENMIS_DESKTOP_ROOT/usr/lib/x86_64-linux-gnu/pkgconfig:$OPENMIS_DESKTOP_ROOT/usr/share/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
export LIBRARY_PATH="$OPENMIS_DESKTOP_ROOT/usr/lib/x86_64-linux-gnu:$OPENMIS_DESKTOP_ROOT/usr/lib${LIBRARY_PATH:+:$LIBRARY_PATH}"
unset OPENMIS_DESKTOP_ROOT
