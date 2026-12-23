"""Packs the ZIP file of a release, with its SHA-256 beside it.

    python tools/pack.py target/release/lifscope.exe dist

It refuses a program that has the scripted checks in it, or that needs a library Windows does not have.
"""
import hashlib
import pathlib
import re
import sys
import zipfile

ROOT = pathlib.Path(__file__).resolve().parent.parent


def main(exe, folder):
    program = pathlib.Path(exe).read_bytes()
    for word, why in ((b"LIFSCOPE_DEMO", "has the scripted checks in it"), (b"VCRUNTIME140", "needs the Visual C++ redistributable"), (b"libgcc_s", "needs libraries of MinGW")):
        if word.lower() in program.lower():
            sys.exit(f"{exe} {why}")
    version = re.search(r'^version = "(.+?)"', (ROOT / "Cargo.toml").read_text(encoding="utf-8"), re.M)[1]
    for file in ("CHANGELOG.md", "CITATION.cff"):
        if version not in (ROOT / file).read_text(encoding="utf-8"):
            sys.exit(f"{file} does not name version {version}")
    name = f"LifScope-{version}-windows-x64"
    texts = {"LICENSE.txt": "LICENSE", "THIRD_PARTY_NOTICES.txt": "THIRD_PARTY_NOTICES.txt", "QUICKSTART.txt": "assets/QUICKSTART.txt", "CHANGELOG.txt": "CHANGELOG.md"}
    texts |= {f"licenses/{f.name}": f.relative_to(ROOT) for f in sorted((ROOT / "assets/licenses").iterdir(), key=lambda f: f.name)}
    content = {"LifScope.exe": program}
    for to, source in texts.items():
        # line ends that every Windows editor shows
        content[to] = (ROOT / source).read_text(encoding="utf-8").replace("\n", "\r\n").encode()
    out = pathlib.Path(folder)
    out.mkdir(parents=True, exist_ok=True)
    packed = out / f"{name}.zip"
    with zipfile.ZipFile(packed, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for to, data in content.items():
            z.writestr(zipfile.ZipInfo(f"{name}/{to}", (2026, 1, 1, 0, 0, 0)), data, zipfile.ZIP_DEFLATED, 9)
    digest = hashlib.sha256(packed.read_bytes()).hexdigest()
    (out / f"{name}.zip.sha256").write_text(f"{digest}  {packed.name}\n", encoding="ascii", newline="\n")
    print(f"{packed}: {packed.stat().st_size / 1e6:.1f} MB, SHA-256 {digest}")


main(*sys.argv[1:])
