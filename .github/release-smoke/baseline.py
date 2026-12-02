"""Download exact, checksum-verified baseline release packages."""
from hashlib import sha256
from pathlib import Path
from shutil import copyfileobj
import sys
import time
from urllib.request import urlopen

RELEASE = "https://github.com/900Labs/900API/releases/download/v0.2.1"
MANIFEST_DIGEST = "994ac5e69e0fb8eac9234dbe767f90371ad54ab331a8b25a74fe8876901ec6b4"


def fetch(directory, name, expected):
    target = directory / name
    for attempt in range(3):
        try:
            with urlopen(f"{RELEASE}/{name}", timeout=60) as response, target.open("wb") as file:
                copyfileobj(response, file)
            break
        except OSError:
            if attempt == 2:
                raise
            time.sleep(2**attempt)
    digest = sha256()
    with target.open("rb") as file:
        for chunk in iter(lambda: file.read(1024 * 1024), b""):
            digest.update(chunk)
    if digest.hexdigest() != expected:
        raise SystemExit(f"Checksum mismatch: {name}")
    print(f"Verified {name}")
    return target


directory = Path(sys.argv[1])
directory.mkdir(exist_ok=True)
manifest = fetch(directory, "SHA256SUMS.txt", MANIFEST_DIGEST)
checksums = {
    Path(name).name: checksum
    for checksum, name in (line.split(maxsplit=1) for line in manifest.read_text().splitlines() if line)
}
for name in filter(None, sys.argv[2:]):
    if Path(name).name != name or name not in checksums:
        raise SystemExit(f"Missing release checksum: {name}")
    fetch(directory, name, checksums[name])
