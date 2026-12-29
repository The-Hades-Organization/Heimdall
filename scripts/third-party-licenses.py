#!/usr/bin/env python3
"""Writes THIRD_PARTY_LICENSES.txt: what the APK contains from others, and the license texts.

Run it after the steps of `nsh-apk.yml` that build the APK, on the same commit:

    scripts/third-party-licenses.py [--runner DIR] [--libs DIR] [--gradle-home DIR]

It downloads and builds nothing. The texts come from the crates in the local registry of
cargo and from the libraries that Gradle downloaded. The list of crates is what cargo links,
so it may have some that the linker then drops. It fails on a license it does not know.
"""

import argparse
import json
import os
import re
import subprocess
import sys
import xml.etree.ElementTree as ET
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGET = "aarch64-linux-android"
RUNNER = "nsh-app-heimdall-nsh-rust-android"
APACHE = "Apache-2.0"
# Preferred first: Apache asks for one copy of its text, and most crates offer it.
KNOWN = [
    APACHE, "MIT", "Zlib", "ISC", "BSD-2-Clause", "BSD-3-Clause", "Unicode-3.0",
    "CDLA-Permissive-2.0", "0BSD", "MIT-0", "BSL-1.0", "Unlicense", "CC0-1.0",
]
LICENSE_FILE = re.compile(r"(?i)^(licen[sc]e|copying|unlicense|ofl|notice)|\.licen[sc]e")
NOT_SHIPPED = {"tests", "test", "examples", "benches", "html5lib-tests", "xml5lib-tests"}
# zstd is offered under BSD or GPL-2.0. This is the text of the one not taken.
NOT_TAKEN = {"zstd/COPYING"}
APACHE_POM = re.compile(r"(?i)apache")
# CameraX has libyuv inside, under a BSD license whose text is not in its file.
LIBYUV = ("androidx.camera:camera-core", ["The Apache Software License, Version 2.0", "BSD License"])
ANDROID_SDK = "Android Software Development Kit License"

MIT_TEXT = """Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE."""

INTRO = """THIRD-PARTY SOFTWARE IN HEIMDALL {version}

Made by scripts/third-party-licenses.py. Do not edit by hand.

Heimdall itself is under the MIT license, in LICENSE. The APK also contains the software
below, each part under its own license. Where a license gives a choice, Heimdall takes the
one named here. No crate or library below declares a copyleft license.

The Google Play Services libraries are not open source. They come under the Android Software
Development Kit License (https://developer.android.com/studio/terms.html), and Heimdall
passes them on unchanged, only as a part of the app. The MIT license of Heimdall does not
cover them. Their notices, at the end, are copied as Google ships them. They name whole
projects, such as the Kotlin compiler and J2ObjC, and so have GNU texts for files that are
not in the APK.

The icons of the interface are Material Symbols, by Google, under Apache-2.0. The APK has no
font files. It also has the Rust standard library, under MIT or Apache-2.0.
"""


def cargo(*args, cwd):
    command = ["cargo", *args, "--locked", "--offline"]
    return subprocess.run(command, cwd=cwd, check=True, stdout=subprocess.PIPE, text=True).stdout


def crates(cwd, package):
    """What cargo links into `package`, less our own crates."""
    metadata = cargo("metadata", "--format-version=1", f"--filter-platform={TARGET}", cwd=cwd)
    packages = {(p["name"], p["version"]): p for p in json.loads(metadata)["packages"]}
    # Unlike the metadata, the tree only has the features of this package.
    tree = cargo("tree", "-p", package, "--target", TARGET, "-e", "normal,no-proc-macro",
                 "--prefix", "none", "-f", "{p}", cwd=cwd)
    keys = {(line.split()[0], line.split()[1][1:]) for line in tree.splitlines() if line}
    return {key: packages[key] for key in keys if packages[key]["source"]}


def choose(expression):
    """The licenses to follow: all the parts of an AND, and one of each OR."""
    taken = []
    for part in re.split(r"\s+AND\s+", expression):
        options = [option.strip(" ()") for option in re.split(r"\s+OR\s+|/", part)]
        known = [name for name in KNOWN if name in options]
        if not known:
            sys.exit(f"unknown license: {expression}")
        taken.append(known[0])
    return taken


def license_files(crate, only_apache):
    folder = Path(crate["manifest_path"]).parent
    for path in sorted(folder.rglob("*")):
        inside = path.relative_to(folder)
        if not path.is_file() or path.suffix == ".rs" or NOT_SHIPPED & set(inside.parts):
            continue
        if not LICENSE_FILE.search(path.name) or str(inside) in NOT_TAKEN:
            continue
        # One copy of the Apache text is enough, but not for the code of others inside.
        is_notice = path.name.lower().startswith("notice")
        if only_apache and len(inside.parts) == 1 and not is_notice:
            continue
        if re.search(r"(?i)apache|unlicense", path.name):
            continue
        yield path


def pom_license(gradle, artifact):
    """The group and the license of a file such as `core-1.17.0.aar`."""
    name, version = re.fullmatch(r"(.+?)-(\d.*)\.(?:aar|jar)", artifact).groups()
    poms = list(gradle.glob(f"*/{name}/{version}/*/{name}-{version}.pom"))
    if len(poms) != 1:
        sys.exit(f"{artifact}: {len(poms)} POM files")
    pom, group = poms[0], poms[0].parts[-5]
    while True:
        xml = ET.parse(pom).getroot()
        found = [e.text.strip() for e in xml.iterfind("{*}licenses/{*}license/{*}name")]
        if found:
            break
        parent = xml.find("{*}parent")
        if parent is None:
            sys.exit(f"{artifact}: no license")
        g, a, v = (parent.findtext(f"{{*}}{tag}") for tag in ("groupId", "artifactId", "version"))
        pom = next(gradle.glob(f"{g}/{a}/{v}/*/{a}-{v}.pom"))
    if all(APACHE_POM.search(text) for text in found):
        return f"{group}:{name} {version}", APACHE
    if (f"{group}:{name}", found) == LIBYUV:
        return f"{group}:{name} {version}", "Apache-2.0 AND BSD-3-Clause (libyuv)"
    if found == [ANDROID_SDK]:
        return f"{group}:{name} {version}", ANDROID_SDK
    sys.exit(f"{artifact}: unknown license {found}")


def google_notices(libraries):
    """What the Google Play Services libraries say about the open source inside them."""
    texts = {}
    for library in libraries:
        with zipfile.ZipFile(library) as archive:
            if "third_party_licenses.json" not in archive.namelist():
                continue
            index = json.loads(archive.read("third_party_licenses.json"))
            whole = archive.read("third_party_licenses.txt")
        for name, spot in index.items():
            text = whole[spot["start"]:spot["start"] + spot["length"]].decode()
            texts.setdefault(text.strip(), set()).add(name)
    # The same notice grows from one library to the next: the longest has the others.
    lines = {text: set(text.splitlines()) for text in texts}
    for text, names in list(texts.items()):
        for other in texts:
            if other is not text and names <= texts[other] and lines[text] <= lines[other]:
                del texts[text]
                break
    return texts


def block(title, text):
    return f"{'=' * 80}\n{title}\n{'=' * 80}\n\n{text.strip()}\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    home = os.environ.get("GRADLE_USER_HOME", Path.home() / ".gradle")
    parser.add_argument("--runner", type=Path, default=ROOT / "nsh/.nsh/rust-describe")
    parser.add_argument("--libs", type=Path, default=ROOT / "nsh/android/libs")
    parser.add_argument("--gradle-home", type=Path, default=home)
    args = parser.parse_args()

    linked = crates(args.runner, RUNNER) | crates(ROOT, "heimdall-privileged")
    rows, texts, missing, apache = [], {}, [], None
    for (name, version), crate in sorted(linked.items()):
        taken = choose(crate["license"])
        title = f"{name} {version}"
        rows.append(f"{title:<44}{' AND '.join(taken)}")
        files = list(license_files(crate, taken == [APACHE]))
        for path in files:
            text = path.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").strip()
            texts.setdefault(text, []).append(title)
        if apache is None and taken == [APACHE]:
            own = Path(crate["manifest_path"]).with_name("LICENSE-APACHE")
            apache = own.read_text() if own.exists() else None
        if not files and taken != [APACHE]:
            if taken != ["MIT"]:
                sys.exit(f"{title}: no license file, and the license is {taken}")
            missing.append(title)
            authors = ", ".join(re.sub(r" <.*", "", a) for a in crate["authors"])
            holder = authors or f"the authors of {crate['repository']}"
            texts.setdefault(f"Copyright (c) {holder}\n\n{MIT_TEXT}", []).append(title)

    libraries = [p for p in sorted(args.libs.iterdir()) if not p.name.startswith("heimdall")]
    gradle = args.gradle_home / "caches/modules-2/files-2.1"
    library_rows = [f"{n:<64}{lic}" for n, lic in (pom_license(gradle, p.name) for p in libraries)]

    version = json.loads((ROOT / "nsh/nsh.json").read_text())["version"]
    parts = [INTRO.format(version=version)]
    if missing:
        parts.append("These crates have no license file in their package. The text below is the "
                     "standard one\nof the license they declare, with the authors they declare:\n"
                     + "\n".join(f"- {title}" for title in missing) + "\n")
    parts.append(block("RUST CRATES", "\n".join(rows)))
    parts.append(block("ANDROID LIBRARIES", "\n".join(library_rows)))
    parts.append(block("Apache-2.0, for everything above under it", apache))
    for text, titles in texts.items():
        parts.append(block("\n".join(dict.fromkeys(titles)), text))
    libyuv = (ROOT / "scripts/licenses/libyuv.txt").read_text()
    parts.append(block("libyuv, inside androidx.camera:camera-core", libyuv))
    for text, names in google_notices(libraries).items():
        parts.append(block("Notice of the Google Play Services libraries: "
                           + ", ".join(sorted(names)), text))
    whole = "\n".join(parts)
    output = "\n".join(line.rstrip() for line in whole.splitlines()) + "\n"
    (ROOT / "THIRD_PARTY_LICENSES.txt").write_text(output, encoding="utf-8")
    print(f"{len(rows)} crates, {len(library_rows)} libraries, {len(texts)} texts")
    for title in missing:
        print(f"no license file: {title}", file=sys.stderr)


if __name__ == "__main__":
    main()
