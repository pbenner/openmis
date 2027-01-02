# Linux desktop builds

Run release builds on x86-64 Ubuntu 22.04 with the repository's pinned Rust
toolchain, Tauri CLI 2.13.1 and wasm-bindgen CLI 0.2.131. The
[desktop workflow](../.github/workflows/desktop.yml) installs these tools and builds
both package formats. It retains packages and receipts as CI artifacts without
publishing a release.

Install the build dependencies listed in that workflow. Compile the shared UI
with `tools/build_ui.py`, giving it an absolute output directory and an explicit
wasm-bindgen executable. From the repository root, compile `xtask` and launch it
directly. Using `cargo run` adds library directories to `LD_LIBRARY_PATH` and
triggers the release builder's check for foreign libraries.

```bash
cargo build --locked -p xtask --target-dir "$OPENMIS_SOURCE/target"
"$OPENMIS_SOURCE/target/debug/xtask" desktop build \
  --format deb \
  --root "$OPENMIS_SOURCE" \
  --ui-bundle "$OPENMIS_SHARED_UI" \
  --output "$OPENMIS_PACKAGE_OUTPUT" \
  --build-directory "$OPENMIS_BUILD_CACHE" \
  --tauri "$OPENMIS_TAURI_CLI"
```

All path variables must contain explicit absolute paths. Output must be a fresh
directory; the build cache can be reused. Use `--format appimage` and a different
output directory for AppImage. The builder rejects a newer distribution baseline,
foreign library/search-path overrides, an unexpected Tauri CLI, or an executable
requiring GLIBC newer than 2.35. This follows
[Tauri's baseline guidance](https://v2.tauri.app/distribute/appimage/).

For a reproducible AppImage runtime, also pass
`--appimage-runtime "$OPENMIS_APPIMAGE_RUNTIME"`, selecting a verified local runtime
file by absolute path. Its SHA-256 is recorded in the build receipt. The builder
passes this explicit input through the plugin's documented
[`LDAI_RUNTIME_FILE` option](https://github.com/linuxdeploy/linuxdeploy-plugin-appimage#optional-variables);
an ambient value is rejected. Without the explicit option, the upstream bundler may
download its current runtime, so that build has no separately pinned runtime input.
T141 uses the unchanged ELF runtime prefix from the previously qualified T123 package;
`artifacts/t141-appimage-runtime.json` binds the source package checksum, filesystem
offset and extracted-runtime checksum. No application files are reused from that package.

The output includes the package, native executable, relocatable `openmis` launcher,
runtime requirements, build log and `manifest.json`. The receipt records the
package/binary/UI hashes, source inputs, lockfile, tool/runtime versions and measured
GLIBC requirement. The builder extracts the actual package and runs its launcher
with `--runtime-check` from an unrelated directory. This is a headless packaging
check; the separate graphical client matrix qualifies workflows, displays, native
dialogs, credential storage, accessibility and large transfers.

Packaging normalizes copies of the launcher, icon and runtime metadata so a
restrictive checkout umask cannot make installed resources unreadable. The package
check inspects extracted directory/file permissions and rejects privileged bits or
shared writable files. For AppImage it inspects the actual SquashFS filesystem;
the runtime's own extraction command deliberately creates a private directory.
If packaging fails, download `openmis-linux-<format>-diagnostics` from the CI run.
It contains the driver's console output even if a preflight check failed before
`build.log` existed, plus any build and extraction logs. CI uploads packages and
receipts only after all packaging checks pass.

Installed desktop entries use `openmis`, which resolves the native executable next
to itself and reports missing libraries before starting it. `openmis --runtime-check`
checks that the binary's linked runtime loads without opening a window. An unlocked
user-session Secret Service is additionally needed to retain credentials; the
headless runtime check does not claim that authentication is configured. Application
preferences and cache remain platform-resolved or explicitly overridden with
`--preferences-dir` and `--cache-dir`.

The packaged requirements are in
[runtime.json](../crates/desktop/packaging/runtime.json). Supported display and
distribution claims require the recorded client acceptance matrix; successful
package creation alone does not establish them.
