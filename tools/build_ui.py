"""Build the shared WASM UI for a server package or Tauri's embedded frontend."""

import argparse
import json
import shutil
import subprocess
import tempfile
from pathlib import Path

from build_desktop import ASSETS, stage_assets


def build(args, output):
    root = args.workspace.resolve()
    if not output.is_absolute() or output.exists():
        raise ValueError("Select a new absolute output directory")
    result = subprocess.run(
        [
            args.cargo,
            "build",
            "--locked",
            "-p",
            "openmis-ui",
            "--target",
            "wasm32-unknown-unknown",
            "--release",
            "--message-format=json-render-diagnostics",
        ],
        cwd=root,
        stdout=subprocess.PIPE,
        text=True,
        check=True,
    )
    binaries = []
    for line in result.stdout.splitlines():
        item = json.loads(line)
        if (
            item.get("reason") == "compiler-artifact"
            and item.get("target", {}).get("name") == "openmis_ui"
        ):
            binaries.extend(
                Path(name) for name in item.get("filenames", []) if name.endswith(".wasm")
            )
    if len(binaries) != 1:
        raise RuntimeError("The UI WASM artifact was not uniquely identified")
    subprocess.run(
        [
            args.wasm_bindgen,
            "--target",
            "web",
            "--no-typescript",
            "--out-name",
            "openmis_ui",
            "--out-dir",
            str(output),
            str(binaries[0]),
        ],
        check=True,
    )
    for name in ["index.html", "app.js", "style.css"]:
        shutil.copyfile(root / "crates/ui/assets" / name, output / name)
    if {p.name for p in output.iterdir()} != set(ASSETS):
        raise RuntimeError("Generated UI package has unsupported assets; inspect before serving")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--workspace", type=Path, default=Path(__file__).resolve().parents[1])
    target = parser.add_mutually_exclusive_group(required=True)
    target.add_argument("--output", type=Path, help="New absolute directory for the server bundle")
    target.add_argument("--desktop", action="store_true", help="Stage Tauri assets in dist/desktop")
    parser.add_argument("--cargo", default="cargo")
    parser.add_argument("--wasm-bindgen", default="wasm-bindgen")
    args = parser.parse_args()
    try:
        if args.desktop:
            destination = args.workspace.resolve() / "dist/desktop"
            with tempfile.TemporaryDirectory() as temp:
                bundle = Path(temp) / "ui"
                build(args, bundle)
                stage_assets(bundle, destination)
            print(f"Desktop UI staged: {destination}")
        else:
            build(args, args.output)
            print(f"Shared UI package built: {args.output}")
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
        parser.exit(1, f"UI build failed: {error}\n")


if __name__ == "__main__":
    main()
