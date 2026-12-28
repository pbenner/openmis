"""Build a relocatable shared WASM UI package into an explicitly selected directory."""

import argparse
import json
import shutil
import subprocess
from pathlib import Path


def build(args):
    root = args.workspace.resolve()
    output = args.output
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
            "--message-format=json",
        ],
        cwd=root,
        capture_output=True,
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
    expected = {"index.html", "app.js", "style.css", "openmis_ui.js", "openmis_ui_bg.wasm"}
    if {p.name for p in output.iterdir()} != expected:
        raise RuntimeError("Generated UI package has unsupported assets; inspect before serving")
    print(f"Shared UI package built: {output}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--workspace", type=Path, default=Path(__file__).resolve().parents[1])
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--cargo", default="cargo")
    parser.add_argument("--wasm-bindgen", default="wasm-bindgen")
    args = parser.parse_args()
    try:
        build(args)
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
        parser.exit(1, f"UI build failed: {error}\n")


if __name__ == "__main__":
    main()
