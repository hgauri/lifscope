"""Packs the ZIP file of a release, with its SHA-256 beside it, for the system the program was built for.

    python tools/pack.py target/release/lifscope dist

It refuses a program that has the scripted checks in it, or that needs a library the system does not have.
The one for macOS becomes an app and has to be packed on a Mac, which signs it for itself only ("ad hoc").
"""
import hashlib
import pathlib
import plistlib
import re
import shutil
import subprocess
import sys
import zipfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
MACOS = "11.0"  # the oldest version of macOS for Apple processors, also in ci.yml


def app(program, version, folder):
    """LifScope.app, with the program, its icon and what macOS wants to know about it."""
    libraries = subprocess.run(["otool", "-L", program], check=True, capture_output=True, text=True).stdout.splitlines()[1:]
    if foreign := [x.strip() for x in libraries if not x.strip().startswith(("/usr/lib/", "/System/"))]:
        sys.exit(f"{program} needs {foreign}")
    out = folder / "LifScope.app"
    shutil.rmtree(out, ignore_errors=True)
    (out / "Contents/MacOS").mkdir(parents=True)
    (out / "Contents/Resources").mkdir()
    shutil.copy(program, out / "Contents/MacOS/LifScope")
    shutil.copy(ROOT / "assets/lifscope.icns", out / "Contents/Resources/LifScope.icns")
    info = {
        "CFBundleName": "LifScope",
        "CFBundleDisplayName": "LifScope",
        "CFBundleExecutable": "LifScope",
        "CFBundleIdentifier": "io.github.hgauri.lifscope",
        "CFBundleIconFile": "LifScope",
        "CFBundlePackageType": "APPL",
        "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundleShortVersionString": version,
        "CFBundleVersion": version,
        "LSApplicationCategoryType": "public.app-category.graphics-design",
        "LSMinimumSystemVersion": MACOS,
        "NSHighResolutionCapable": True,
        "NSHumanReadableCopyright": "Copyright (c) 2026 Hashir Gauri, MIT License",
    }
    (out / "Contents/Info.plist").write_bytes(plistlib.dumps(info))
    subprocess.run(["codesign", "--force", "--sign", "-", out], check=True)
    subprocess.run(["codesign", "--verify", "--strict", "--verbose", out], check=True)
    return {f"LifScope.app/{f.relative_to(out).as_posix()}": f.read_bytes() for f in sorted(out.rglob("*")) if f.is_file()}


def main(program, folder):
    data = pathlib.Path(program).read_bytes()
    # an executable for macOS on Apple processors, or one for Windows
    mac = data[:8] == bytes.fromhex("cffaedfe0c000001")
    if not mac and data[:2] != b"MZ":
        sys.exit(f"{program} is neither for Windows nor for a Mac with an Apple processor")
    for word, why in ((b"LIFSCOPE_DEMO", "has the scripted checks in it"), (b"VCRUNTIME140", "needs the Visual C++ redistributable"), (b"libgcc_s", "needs libraries of MinGW")):
        if word.lower() in data.lower():
            sys.exit(f"{program} {why}")
    version = re.search(r'^version = "(.+?)"', (ROOT / "Cargo.toml").read_text(encoding="utf-8"), re.M)[1]
    for file in ("CHANGELOG.md", "CITATION.cff"):
        if version not in (ROOT / file).read_text(encoding="utf-8"):
            sys.exit(f"{file} does not name version {version}")
    out = pathlib.Path(folder)
    out.mkdir(parents=True, exist_ok=True)
    name = f"LifScope-{version}-{'macos-arm64' if mac else 'windows-x64'}"
    content = app(program, version, out) if mac else {"LifScope.exe": data}
    texts = {"LICENSE.txt": "LICENSE", "THIRD_PARTY_NOTICES.txt": "THIRD_PARTY_NOTICES.txt", "QUICKSTART.txt": f"assets/QUICKSTART-{'macos' if mac else 'windows'}.txt", "CHANGELOG.txt": "CHANGELOG.md"}
    texts |= {f"licenses/{f.name}": f.relative_to(ROOT) for f in sorted((ROOT / "assets/licenses").iterdir(), key=lambda f: f.name)}
    for to, source in texts.items():
        text = (ROOT / source).read_text(encoding="utf-8")
        # line ends that every editor of the system shows
        content[to] = (text if mac else text.replace("\n", "\r\n")).encode()
    packed = out / f"{name}.zip"
    with zipfile.ZipFile(packed, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for to, data in content.items():
            info = zipfile.ZipInfo(f"{name}/{to}", (2026, 1, 1, 0, 0, 0))
            info.create_system = 3
            info.external_attr = (0o100755 if "/MacOS/" in to else 0o100644) << 16
            z.writestr(info, data, zipfile.ZIP_DEFLATED, 9)
    digest = hashlib.sha256(packed.read_bytes()).hexdigest()
    (out / f"{name}.zip.sha256").write_text(f"{digest}  {packed.name}\n", encoding="ascii", newline="\n")
    print(f"{packed}: {packed.stat().st_size / 1e6:.1f} MB, SHA-256 {digest}")


main(*sys.argv[1:])
