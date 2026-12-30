"""Read actual review-package downloads from either graphical client."""

import json
from pathlib import Path

from native_fixture import digest


def read_export(path):
    if path.is_symlink() or not path.is_file() or not 0 < path.stat().st_size <= 16 * 1024 * 1024:
        raise ValueError("An actual bounded regular JSON download is required")
    return json.loads(path.read_text(encoding="utf-8")), {"file": path.name, "sha256": digest(path)}


def browser_export(page, root, selector, filename):
    destination = root / filename
    if destination.exists() or Path(filename).name != filename:
        raise ValueError("A fresh local export filename is required")
    with page.transport.page.expect_download(timeout=120_000) as pending:
        page.click(selector)
    pending.value.save_as(destination)
    return read_export(destination)


def native_export(page, downloads, selector, filename, choose):
    destination = downloads / filename
    if destination.exists() or Path(filename).name != filename:
        raise ValueError("A fresh local export filename is required")
    page.click(selector)
    choose("Save verified download", destination)

    def received():
        if not destination.exists():
            return None
        if destination.is_file() and destination.stat().st_size == 0:
            return None
        try:
            return read_export(destination)
        except (json.JSONDecodeError, UnicodeDecodeError):
            # The actual webview may still be writing its final download bytes.
            return None

    return page.wait(received, "The native application did not finish its review-package download")
