"""Fresh private output; bounded raw observations are never silently truncated."""

import json
import os
from pathlib import Path


class Lines:
    def __init__(self, path, *, max_bytes=2 * 1024 * 1024 * 1024):
        self.path, self.max_bytes, self.bytes, self.count = Path(path), max_bytes, 0, 0
        self.file = os.fdopen(os.open(path, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600), "wb")

    def write(self, value):
        line = (json.dumps(value, separators=(",", ":"), allow_nan=False) + "\n").encode()
        if self.bytes + len(line) > self.max_bytes:
            raise ValueError("Raw load observations exhausted their explicit output budget")
        self.file.write(line)
        self.count += 1
        self.bytes += len(line)

    def close(self):
        self.file.flush()
        os.fsync(self.file.fileno())
        self.file.close()

    def __enter__(self):
        return self

    def __exit__(self, *_args):
        self.close()


def document(path, value):
    with Lines(path) as output:
        output.write(value)
