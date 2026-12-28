#!/usr/bin/env python3
"""Scan keiyoushi extension APKs for methods not implemented by dexvm.

Usage:
    dev/scan-dexvm-gaps.py <dexvm-source.tar.gz> <apk-cache-dir> <out.json> [lang|*]

The source archive is a tarball/zip of dexvm-wasm's source tree.  Native
method registrations are read from the `ne!(class, name, sig, ...)` tables in
the Rust sources (plus the generated throwable constructors).

The APK cache is a directory of `tachiyomi-<lang>.<source>-<version>.apk`
files.  `lang` filters by the filename language segment; `*` scans every
language.  Multiple languages may be given separated by commas, e.g.
`zh,all`.
"""

from __future__ import annotations

import datetime
import glob
import json
import os
import re
import struct
import sys
import tarfile
import zipfile
from collections import defaultdict


def read_uleb(b: bytes, i: int):
    r = s = 0
    while True:
        c = b[i]
        i += 1
        r |= (c & 127) << s
        s += 7
        if c < 128:
            return r, i


def parse_dex(b: bytes):
    """Return (defined_class_descriptors, referenced_methods)."""
    g = lambda o: struct.unpack_from("<I", b, o)[0]
    ss, so, ts, to, ps, po, fs, fo, ms, mo = [g(0x38 + 4 * k) for k in range(10)]
    cs, co = g(0x60), g(0x64)

    strings = []
    for k in range(ss):
        i = g(so + 4 * k)
        _, i = read_uleb(b, i)
        e = b.index(0, i)
        strings.append(b[i:e].decode("utf-8", "replace"))

    types = [strings[g(to + 4 * k)] for k in range(ts)]
    protos = []
    for k in range(ps):
        _, r, params_off = struct.unpack_from("<III", b, po + 12 * k)
        if params_off:
            count = g(params_off)
            params = [
                types[struct.unpack_from("<H", b, params_off + 4 + 2 * i)[0]]
                for i in range(count)
            ]
        else:
            params = []
        protos.append("(" + "".join(params) + ")" + types[r])

    defined = set()
    for k in range(cs):
        defined.add(types[g(co + 32 * k)])

    refs = set()
    for k in range(ms):
        c, p, n = struct.unpack_from("<HHI", b, mo + 8 * k)
        refs.add((types[c], strings[n], protos[p]))
    return defined, refs


def parse_apk(path: str):
    z = zipfile.ZipFile(path)
    defined = set()
    refs = set()
    for name in z.namelist():
        if name.startswith("classes") and name.endswith(".dex"):
            d, r = parse_dex(z.read(name))
            defined |= d
            refs |= r
    return defined, refs


NE_RE = re.compile(
    r'(?:ne|entry)!\s*\(\s*"([^"]+)"\s*,\s*"([^"]+)"\s*,\s*"([^"]+)"',
    re.S,
)
THROWABLE_RE = re.compile(
    r"throwable_ctors_table!\s*\[(.*?)\]\s*;", re.S
)
THROWABLE_CTORS = [
    ("<init>", "()V"),
    ("<init>", "(Ljava/lang/String;)V"),
    ("<init>", "(Ljava/lang/String;Ljava/lang/Throwable;)V"),
    ("<init>", "(Ljava/lang/Throwable;)V"),
]


def load_registry(archive_path: str):
    registry = set()
    rs_files = []
    if archive_path.endswith(".zip"):
        with zipfile.ZipFile(archive_path) as z:
            for name in z.namelist():
                if name.endswith(".rs"):
                    rs_files.append(z.read(name).decode("utf-8", "replace"))
    else:
        with tarfile.open(archive_path, "r:*") as tf:
            for member in tf.getmembers():
                if member.isfile() and member.name.endswith(".rs"):
                    f = tf.extractfile(member)
                    if f is not None:
                        rs_files.append(f.read().decode("utf-8", "replace"))

    for text in rs_files:
        for cls, name, sig in NE_RE.findall(text):
            registry.add((cls, name, sig))
        for classes in THROWABLE_RE.findall(text):
            for cls in re.findall(r'"([^"]+)"', classes):
                for name, sig in THROWABLE_CTORS:
                    registry.add((cls, name, sig))
    return registry


def apk_language(filename: str) -> str:
    base = os.path.basename(filename)
    m = re.match(r"^tachiyomi-([^.]+)\.", base)
    return m.group(1) if m else ""


def matches_language(path: str, wanted):
    if wanted is None or "*" in wanted:
        return True
    lang = apk_language(path)
    if not lang:
        return True
    # e.g. "zh" covers "zh"; "zh-Hant"/"pt-BR" are separate repo buckets.
    return lang in wanted


def main():
    if len(sys.argv) < 4:
        sys.stderr.write(__doc__)
        return 2
    source_archive, cache_dir, out_path = sys.argv[1], sys.argv[2], sys.argv[3]
    lang_arg = sys.argv[4] if len(sys.argv) > 4 else "*"
    wanted = None
    if lang_arg != "*":
        wanted = {p for p in re.split(r"[,+\s]+", lang_arg) if p}

    registry = load_registry(source_archive)

    apks = []
    if os.path.isdir(cache_dir):
        for root, _dirs, files in os.walk(cache_dir):
            for f in files:
                if f.endswith(".apk"):
                    p = os.path.join(root, f)
                    if matches_language(p, wanted):
                        apks.append(p)
    else:
        apks = [p for p in glob.glob(cache_dir) if p.endswith(".apk") and matches_language(p, wanted)]
    apks.sort()

    usages = defaultdict(set)
    by_apk = {}
    total_refs = 0
    for path in apks:
        label = os.path.basename(path)
        pkg = re.sub(r"^tachiyomi-", "", label)
        pkg = re.sub(r"-v[^-]+\.apk$", "", pkg)
        try:
            defined, refs = parse_apk(path)
        except Exception as exc:  # noqa: BLE001
            sys.stderr.write(f"warning: skipped {label}: {exc}\n")
            continue
        gaps = []
        for cls, name, sig in refs:
            if cls in defined or cls.startswith("[") or "/" not in cls:
                continue
            total_refs += 1
            if (cls, name, sig) in registry:
                continue
            usages[(cls, name, sig)].add(pkg)
            gaps.append(f"{cls}->{name}{sig}")
        by_apk[pkg] = {"apk": label, "gaps": sorted(gaps)}

    gap_list = []
    for (cls, name, sig), aps in usages.items():
        gap_list.append(
            {
                "class": cls,
                "name": name,
                "sig": sig,
                "method": f"{cls}->{name}{sig}",
                "apkCount": len(aps),
                "apks": sorted(aps),
            }
        )
    gap_list.sort(key=lambda g: (-g["apkCount"], g["class"], g["name"], g["sig"]))

    out = {
        "schema": 1,
        "generatedAt": datetime.datetime.now(datetime.timezone.utc)
        .replace(microsecond=0)
        .isoformat()
        .replace("+00:00", "Z"),
        "language": lang_arg,
        "apkCount": len(apks),
        "referenceCount": total_refs,
        "gapCount": len(gap_list),
        "gaps": gap_list,
        "byApk": by_apk,
    }
    os.makedirs(os.path.dirname(os.path.abspath(out_path)) or ".", exist_ok=True)
    with open(out_path, "w", encoding="utf-8") as f:
        json.dump(out, f, ensure_ascii=False, indent=1)
        f.write("\n")
    sys.stderr.write(
        f"scanned {len(apks)} apk(s), {total_refs} external refs, "
        f"{len(gap_list)} missing method(s); wrote {out_path}\n"
    )
    for g in gap_list[:20]:
        sys.stderr.write(
            f"  {g['apkCount']:4d}  {g['method']}\n"
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
