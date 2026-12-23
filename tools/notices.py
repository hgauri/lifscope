"""Writes THIRD_PARTY_NOTICES.txt: everything in the programs for Windows and macOS that others made, with its licences.

    python tools/notices.py            write it
    python tools/notices.py --check    fail if it is not up to date

Run it after a change to Cargo.lock. It needs cargo, and the sources of the packages (`cargo fetch`).
"""
import json
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "THIRD_PARTY_NOTICES.txt"
TARGETS = ("x86_64-pc-windows-msvc", "aarch64-apple-darwin")
RULE = "=" * 80
LICENSES = ROOT / "assets" / "licenses"

HEAD = """LifScope is made with the work of others. This file names all of it that is part of
the programs for Windows and macOS, with the licences it comes under. LifScope itself is under
the MIT License (LICENSE.txt).

LifScope can use ffmpeg (ffmpeg.org) to write MP4 files if you installed it yourself.
It is not part of this program.
"""

# what is built in besides the packages: name, what it is, and the file with its licence
BUILT_IN = [
    ("IBM Plex Sans 3.006", "Font (assets/IBMPlexSans-*.ttf), complete and unchanged except for the file format (WOFF to TTF). SIL Open Font License 1.1.", "IBMPlexSans.txt"),
    ("Lucide", "Icons (assets/Lucide.ttf), cut down to the ones in use. ISC License, partly MIT.", "Lucide.txt"),
    ("czifile", "The reader of .czi files (src/czi.rs) follows it. BSD 3-Clause License.", "czifile.txt"),
    ("Colour maps from Matplotlib 3.11.2", """Tables in assets/luts.bin, made from the maps afmhot (named Fire here), viridis,
inferno, magma, plasma, turbo, jet, winter (Ice) and coolwarm, stored as 8-bit values.
turbo: Copyright 2019 Google LLC, by Anton Mikhailov, Apache License 2.0 (text below).
coolwarm: after "Diverging Color Maps for Scientific Visualization" by Kenneth Moreland.
viridis, inferno, magma and plasma: by Nathaniel J. Smith, Stefan van der Walt and
Eric Firing (viridis), released under CC0.""", "matplotlib.txt"),
]


# packages without the licence in them, where the standard text is not enough: it is in their repository, or only named
OBJC2 = ("block2", "dispatch2", "objc-sys", "objc2")


def of_repository(name):
    if name == "dispatch":
        mit = tidy((LICENSES / "objc2.txt").read_text(encoding="utf-8"))
        return "By Steven Sheldon, who names the MIT License in the package.\n\n" + mit[mit.index("Permission is hereby granted"):]
    if name in OBJC2 or name.startswith("objc2-"):
        return tidy((LICENSES / "objc2.txt").read_text(encoding="utf-8"))
    return None


def run(*args):
    return subprocess.run(["cargo", *args, "--locked"], cwd=ROOT, check=True, capture_output=True, text=True, encoding="utf-8").stdout


def tidy(text):
    return "\n".join(line.rstrip() for line in text.replace("\ufeff", "").replace("\f", "").splitlines()).strip()


def packages():
    """Name, version, licence, place and folder of every package that is linked into the program."""
    used = {tuple(line.split()[:2]) for t in TARGETS for line in run("tree", "--target", t, "--edges", "normal", "--prefix", "none", "--format", "{p}").splitlines() if line}
    all_of = json.loads(run("metadata", "--format-version", "1"))["packages"]
    found = [p for p in all_of if (p["name"], "v" + p["version"]) in used and p["name"] != "lifscope"]
    # packages that only run while the program is built are not part of it
    return sorted((p for p in found if not any("proc-macro" in t["kind"] for t in p["targets"])), key=lambda p: (p["name"].lower(), p["version"]))


def texts(p):
    """The licence texts of a package: one of those it offers to choose from, and any notice."""
    folder = pathlib.Path(p["manifest_path"]).parent
    files = sorted((f for f in folder.iterdir() if f.is_file() and f.name.lower().startswith(("licen", "copying", "notice", "unlicense", "copyright"))), key=lambda f: f.name)
    notices = [f for f in files if "notice" in f.name.lower()]
    files = [f for f in files if f not in notices]
    if " OR " in p["license"].replace("/", " OR ") and " AND " not in p["license"]:
        files = [f for f in files if "mit" in f.name.lower()][:1] or files
    found = [tidy(f.read_text(encoding="utf-8", errors="replace")) for f in files + notices]
    return found or [t for t in [of_repository(p["name"])] if t]


def main():
    ps = packages()
    by_text, order, apache, boost = {}, [], None, None
    without = []
    for p in ps:
        name = f"{p['name']} {p['version']}"
        found = texts(p)
        if not found:
            without.append((name, p["license"]))
        for t in found:
            if t not in by_text:
                by_text[t] = []
                order.append(t)
            by_text[t].append(name)
            if t.startswith("Apache License\n") and "END OF TERMS AND CONDITIONS" in t:
                apache = apache or t
            if t.startswith("Boost Software License"):
                boost = boost or t
    # packages without a file of their own state their licence in Cargo.toml: its standard text applies
    for name, license in without:
        t = boost if "BSL-1.0" in license else apache if "Apache-2.0" in license else None
        if t is None:
            sys.exit(f"{name} ({license}) has no licence text")
        by_text[t].append(name)
    by_text[apache] += ["the Rust standard library", "the colour map turbo"]

    out = [HEAD, RULE, "Built into the program", RULE, ""]
    for name, what, file in BUILT_IN:
        out += [name, "-" * len(name), what, "", tidy((LICENSES / file).read_text(encoding="utf-8")), ""]
    out += [RULE, "Rust packages", RULE, "", "Name, version, licence as stated by its authors, and where it comes from:", ""]
    out += [f"{p['name']} {p['version']}  ({p['license']})  {p['repository'] or 'https://crates.io/crates/' + p['name']}" for p in ps]
    for t in order:
        out += ["", RULE, "Used by " + ", ".join(sorted(set(by_text[t]), key=str.lower)), RULE, "", t]
    text = "\n".join(out) + "\n"
    if "--check" in sys.argv:
        if not OUT.exists() or OUT.read_text(encoding="utf-8") != text:
            sys.exit("THIRD_PARTY_NOTICES.txt is not up to date: run python tools/notices.py")
        print("THIRD_PARTY_NOTICES.txt is up to date")
        return
    OUT.write_text(text, encoding="utf-8", newline="\n")
    print(f"{len(ps)} packages, {len(order)} texts, {len(without)} without a file of their own, {len(text) // 1024} KB")


main()
