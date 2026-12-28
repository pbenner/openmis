# Source this file from bash to use the workspace-local Rust installation, if present.
OPENMIS_ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
if [ -x "$OPENMIS_ROOT/.cache/cargo/bin/rustup" ]; then
    export RUSTUP_HOME="$OPENMIS_ROOT/.cache/rustup"
    export CARGO_HOME="$OPENMIS_ROOT/.cache/cargo"
    export PATH="$CARGO_HOME/bin:$PATH"
fi
# An empty GCC library-search component means the working directory. In this
# repository that makes GCC mistake the Spec Kit specs/ directory for its specs file.
if [ "${LIBRARY_PATH+x}" = x ]; then
    OPENMIS_LIBRARY_PATH=""
    IFS=: read -r -a OPENMIS_LIBRARY_DIRS <<< "$LIBRARY_PATH"
    for OPENMIS_LIBRARY_DIR in "${OPENMIS_LIBRARY_DIRS[@]}"; do
        if [ -n "$OPENMIS_LIBRARY_DIR" ]; then
            OPENMIS_LIBRARY_PATH="${OPENMIS_LIBRARY_PATH:+$OPENMIS_LIBRARY_PATH:}$OPENMIS_LIBRARY_DIR"
        fi
    done
    if [ -n "$OPENMIS_LIBRARY_PATH" ]; then
        export LIBRARY_PATH="$OPENMIS_LIBRARY_PATH"
    else
        unset LIBRARY_PATH
    fi
    unset OPENMIS_LIBRARY_PATH OPENMIS_LIBRARY_DIR OPENMIS_LIBRARY_DIRS
fi
unset OPENMIS_ROOT

