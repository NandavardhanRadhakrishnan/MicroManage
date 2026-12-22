"""Package the native cargo install output from the workspace root."""

import os
from pathlib import Path
import subprocess
import tarfile
import zipfile


def output(*args):
    return subprocess.check_output(args, text=True).strip()


def main():
    host = next(line.split()[1] for line in output("rustc", "-vV").splitlines()
                if line.startswith("host:"))
    windows = "windows" in host
    binary = Path("target/install/bin") / ("micromanage.exe" if windows else "micromanage")
    version = output(binary, "--version")
    if not version.startswith("micromanage "):
        raise SystemExit(f"Unexpected version output: {version}")
    tag = "v" + version.split()[1]
    expected = os.environ.get("RELEASE_TAG")
    if expected and expected != tag:
        raise SystemExit(f"Tag {expected} does not match installed version {tag}")

    fonts = Path("crates/micromanage-app/assets/fonts")
    files = [binary, fonts / "OFL-BigBoardMono.txt", fonts / "OFL-JetBrainsMono.txt"]
    dist = Path("target/dist")
    dist.mkdir(parents=True, exist_ok=True)
    name = f"micromanage-{tag}-{host}"
    if windows:
        with zipfile.ZipFile(dist / (name + ".zip"), "w", zipfile.ZIP_DEFLATED) as archive:
            for path in files:
                archive.write(path, path.name)
    else:
        with tarfile.open(dist / (name + ".tar.gz"), "w:gz") as archive:
            for path in files:
                archive.add(path, arcname=path.name)


if __name__ == "__main__":
    main()
