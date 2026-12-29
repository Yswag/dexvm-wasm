#!/usr/bin/env python3
"""Scan keiyoushi extension APKs for methods, fields and classes dexvm lacks.

Usage:
    dev/scan-dexvm-gaps.py <dexvm-source.tar.gz> <apk-cache-dir> <out.json> [lang,lang...|*]

The source archive is a tarball of `vendor/dexvm/src`. The APKs of the current
keiyoushi repository are downloaded into the cache directory; languages are its
package buckets (default `zh,all`).

A reference counts as covered when dexvm would resolve it: class, superclasses,
interfaces, mangled names of inline classes, and, for calls on an interface or a
base class, any subclass. Gaps listed in COMPAT.md (the ```gaps block) go to
`documented` instead of `gaps`.

A gap is only referenced, not necessarily reached. No gap says that a method
exists, not that it behaves: see test/parity and dev/live-census.mjs for that.
"""

import collections
import concurrent.futures
import datetime
import json
import os
import re
import struct
import sys
import tarfile
import threading
import urllib.request
import zipfile

INDEX = "https://raw.githubusercontent.com/keiyoushi/extensions/repo/index.json"
COMPAT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "COMPAT.md")
OBJECT = "Ljava/lang/Object;"


def load_registry(path):
    natives = collections.defaultdict(set)
    shims = {}
    statics = collections.defaultdict(set)
    supertypes = {}
    archive = tarfile.open(path)
    for member in archive:
        if not member.isfile() or not member.name.endswith(".rs"):
            continue
        name = member.name.split("/", 1)[1]
        if name.endswith("tests.rs") or "/tests/" in name or "/bin/" in name:
            continue
        text = archive.extractfile(member).read().decode("utf8", "replace")
        text = re.sub(r"^\s*//.*$", "", text, flags=re.M)
        consts = dict(re.findall(r'const (\w+): &(?:\'static )?str\s*=\s*"([^"]*)"', text))
        value = lambda raw: raw[1:-1] if raw.startswith('"') else consts.get(raw, "")
        token = r'("[^"]*"|[A-Z][A-Z0-9_]*)'
        for cls, method, sig in re.findall(token + r",\s*" + token + r",\s*" + token, text):
            cls, method, sig = value(cls), value(method), value(sig)
            if sig.startswith("(") and cls.startswith(("L", "[")):
                natives[cls].add((method, sig))
        table = re.search(r"THROWABLE_CTORS[^\[]*\[NativeEntry\] = throwable_ctors_table!\[(.*?)\];", text, re.S)
        if table:
            for cls in re.findall(r'"(L[^"]+;)"', table.group(1)):
                for sig in ("()V", "(Ljava/lang/String;)V", "(Ljava/lang/String;Ljava/lang/Throwable;)V", "(Ljava/lang/Throwable;)V"):
                    natives[cls].add(("<init>", sig))
        if name.endswith("vm/class.rs"):
            blocks = re.split(r"\bshim!\(", text)[1:]
            for block in blocks:
                head = re.match(r'\s*"([^"]+)",\s*(None|Some\(\s*"([^"]+)"\s*,?\s*\)),\s*&\[(.*?)\]', block, re.S)
                if not head:
                    continue
                shims[head.group(1)] = (head.group(3), re.findall(r'"([^"]+)"', head.group(4)))
                body = block[head.end():]
                pairs = re.findall(r'"(\w+)",\s*"(\[*(?:L[^"]+;|[ZBSCIJFD]))"', body)
                pairs += re.findall(r'name:\s*"(\w+)",\s*ty:\s*"([^"]+)"', body)
                statics[head.group(1)].update(pairs)
        if name.endswith("vm/supertypes.rs"):
            for cls, ups in re.findall(r'\(\s*"(L[^"]+;)",\s*&\[(.*?)\]', text, re.S):
                supertypes[cls] = re.findall(r'"([^"]+)"', ups)
    return natives, shims, statics, supertypes


def uleb(data, at):
    result = shift = 0
    while True:
        byte = data[at]
        at += 1
        result |= (byte & 0x7F) << shift
        if byte < 0x80:
            return result, at
        shift += 7


def parse_dex(data):
    sizes = struct.unpack_from("<14I", data, 0x38)
    strings = []
    for i in range(sizes[0]):
        at = struct.unpack_from("<I", data, sizes[1] + i * 4)[0]
        _, at = uleb(data, at)
        strings.append(data[at:data.index(b"\0", at)].decode("utf8", "replace"))
    types = [strings[struct.unpack_from("<I", data, sizes[3] + i * 4)[0]] for i in range(sizes[2])]

    def type_list(at):
        if not at:
            return []
        count = struct.unpack_from("<I", data, at)[0]
        return [types[k] for k in struct.unpack_from("<%dH" % count, data, at + 4)]

    protos = []
    for i in range(sizes[4]):
        _, ret, params = struct.unpack_from("<3I", data, sizes[5] + i * 12)
        protos.append("(" + "".join(type_list(params)) + ")" + types[ret])
    fields = []
    for i in range(sizes[6]):
        cls, kind, name = struct.unpack_from("<HHI", data, sizes[7] + i * 8)
        fields.append((types[cls], strings[name], types[kind]))
    methods = []
    for i in range(sizes[8]):
        cls, proto, name = struct.unpack_from("<HHI", data, sizes[9] + i * 8)
        methods.append((types[cls], strings[name], protos[proto]))
    classes = {}
    for i in range(sizes[10]):
        row = struct.unpack_from("<8I", data, sizes[11] + i * 32)
        defined_methods, defined_fields = set(), set()
        if row[6]:
            at = row[6]
            counts = []
            for _ in range(4):
                n, at = uleb(data, at)
                counts.append(n)
            for group in range(2):
                index = 0
                for _ in range(counts[group]):
                    step, at = uleb(data, at)
                    _, at = uleb(data, at)
                    index += step
                    defined_fields.add(fields[index][1:])
            for group in range(2, 4):
                index = 0
                for _ in range(counts[group]):
                    step, at = uleb(data, at)
                    _, at = uleb(data, at)
                    _, at = uleb(data, at)
                    index += step
                    defined_methods.add(methods[index][1:])
        parent = types[row[2]] if row[2] != 0xFFFFFFFF else None
        classes[types[row[0]]] = (parent, type_list(row[3]), defined_methods, defined_fields)
    return methods, fields, classes


class Resolver:
    def __init__(self, registry):
        self.natives, self.shims, self.statics, supertypes = registry
        self.children = collections.defaultdict(set)
        for cls, (parent, interfaces) in self.shims.items():
            for up in [parent, *interfaces]:
                if up:
                    self.children[up].add(cls)
        # Only the type of the receiver: dexvm looks no methods up through these.
        for cls, ups in supertypes.items():
            for up in ups:
                self.children[up].add(cls)

    def known(self, cls):
        return cls in self.shims or cls in self.natives

    def ups(self, cls, dex):
        seen, queue = [], [cls]
        while queue:
            current = queue.pop()
            if not current or current in seen:
                continue
            seen.append(current)
            if current in dex:
                queue += [dex[current][0], *dex[current][1]]
            elif current in self.shims:
                queue += [self.shims[current][0], *self.shims[current][1]]
        return seen + ([] if OBJECT in seen else [OBJECT])

    def downs(self, cls, dex):
        seen, queue = set(), [cls]
        while queue:
            current = queue.pop()
            if current in seen:
                continue
            seen.add(current)
            queue += self.children.get(current, ())
            queue += [name for name, row in dex.items() if row[0] == current or current in row[1]]
        return seen

    def method(self, cls, name, sig, dex):
        # Kotlin lambdas come from the extension, or from natives that handle them.
        if name == "invoke" and re.fullmatch(r"Lkotlin/jvm/functions/Function(\d+|N);", cls):
            return True
        keys = {(name, sig)}
        if "-" in name:
            base, suffix = name.split("-", 1)
            keys.add((base + "$default" if suffix.endswith("$default") else base, sig))
        has = lambda c: bool(keys & self.natives.get(c, set())) or (c in dex and bool(keys & dex[c][2]))
        chain = self.ups(cls, dex)
        if any(has(c) for c in chain):
            return True
        if name != "<init>":
            for low in self.downs(cls, dex):
                if any(has(c) for c in self.ups(low, dex)):
                    return True
        return False

    def field(self, cls, name, kind, dex):
        for c in self.ups(cls, dex):
            if (name, kind) in self.statics.get(c, ()) or (c in dex and (name, kind) in dex[c][3]):
                return True
        return False


def fetch(entry, cache):
    url = entry["resources"]["apkUrl"]
    path = os.path.join(cache, "-".join(url.split("/")[-2:]))
    if not os.path.exists(path):
        request = urllib.request.Request(url, headers={"User-Agent": "dexvm-gap-scan"})
        body = urllib.request.urlopen(request, timeout=60).read()
        with open(path + ".part", "wb") as handle:
            handle.write(body)
        os.replace(path + ".part", path)
    return entry["packageName"].split(".extension.", 1)[-1], path


def documented_gaps():
    """The ```gaps block of COMPAT.md: prefixes of references, and `@source` for
    whatever only that source needs. `#` starts a comment."""
    with open(COMPAT, encoding="utf8") as handle:
        block = re.search(r"^```gaps\n(.*?)^```", handle.read(), re.S | re.M)
    lines = block.group(1).splitlines() if block else []
    return [line.split("#")[0].strip() for line in lines if line.split("#")[0].strip()]


def scan(path, resolver):
    """The references of one APK to things dexvm lacks, and their total number."""
    with zipfile.ZipFile(path) as archive:
        parsed = [parse_dex(archive.read(n)) for n in archive.namelist() if re.fullmatch(r"classes\d*\.dex", n)]
    dex = {}
    for _, _, classes in parsed:
        dex.update(classes)
    gaps, references = set(), 0
    for methods, fields, _ in parsed:
        for cls, name, sig in methods:
            if cls.startswith("["):
                continue
            references += cls not in dex
            if cls not in dex and not resolver.known(cls):
                gaps.add(("class", cls, name, sig))
            elif not resolver.method(cls, name, sig, dex):
                gaps.add(("method", cls, name, sig))
        for cls, name, kind in fields:
            if cls.startswith("["):
                continue
            references += cls not in dex
            if cls not in dex and not resolver.known(cls):
                gaps.add(("class", cls, name, ":" + kind))
            elif not resolver.field(cls, name, kind, dex):
                gaps.add(("field", cls, name, ":" + kind))
    return gaps, references


def main():
    if len(sys.argv) < 4:
        sys.exit(__doc__)
    source, cache, out = sys.argv[1:4]
    language = sys.argv[4] if len(sys.argv) > 4 else "zh,all"
    languages = {part for part in re.split(r"[,+\s]+", language) if part}
    os.makedirs(cache, exist_ok=True)
    resolver = Resolver(load_registry(source))

    entries = json.load(urllib.request.urlopen(INDEX, timeout=60))["extensionList"]["extensions"]
    language_of = lambda entry: entry["packageName"].split(".extension.", 1)[-1].split(".")[0]
    chosen = [entry for entry in entries if "*" in languages or language_of(entry) in languages]
    threading.stack_size(1024 * 1024)
    apks, failed = [], []
    with concurrent.futures.ThreadPoolExecutor(6) as pool:
        jobs = {pool.submit(fetch, entry, cache): entry["packageName"] for entry in chosen}
        for job, package in jobs.items():
            try:
                apks.append(job.result())
            except Exception as error:  # noqa: BLE001
                failed.append(f"{package}: {error}")

    usages = collections.defaultdict(set)
    by_apk = {}
    total = 0
    for package, path in sorted(apks):
        gaps, references = scan(path, resolver)
        total += references
        for gap in gaps:
            usages[gap].add(package)
        by_apk[package] = {"apk": os.path.basename(path), "gaps": sorted(f"{c}->{n}{s}" for _, c, n, s in gaps)}

    rows = [
        {"kind": kind, "class": cls, "name": name, "sig": sig, "method": f"{cls}->{name}{sig}", "apkCount": len(users), "apks": sorted(users)}
        for (kind, cls, name, sig), users in usages.items()
    ]
    rows.sort(key=lambda row: (-row["apkCount"], row["method"]))
    known = documented_gaps()
    sources = {line[1:] for line in known if line.startswith("@")}
    prefixes = [line for line in known if not line.startswith("@")]
    used, open_gaps, documented = set(), [], []
    for row in rows:
        reasons = [prefix for prefix in prefixes if row["method"].startswith(prefix)]
        if not reasons and sources.issuperset(row["apks"]):
            reasons = ["@" + package for package in row["apks"]]
        used.update(reasons)
        (documented if reasons else open_gaps).append(row)
    report = {
        "schema": 2,
        "generatedAt": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "language": language,
        "apkCount": len(apks),
        "failed": failed,
        "referenceCount": total,
        "gapCount": len(open_gaps),
        "gaps": open_gaps,
        "documented": documented,
        "byApk": by_apk,
    }
    with open(out, "w", encoding="utf8") as handle:
        json.dump(report, handle, ensure_ascii=False, indent=1)
        handle.write("\n")
    print(
        f"scanned {len(apks)} apks ({len(failed)} not downloaded), {total} external references: "
        f"{len(open_gaps)} gaps, {len(documented)} documented in COMPAT.md"
    )
    for row in open_gaps[:40]:
        print(f"  {row['apkCount']:4d}  {row['method']}  {', '.join(row['apks'][:3])}")
    # A scan of a few languages does not see every documented gap.
    for line in known:
        if line not in used and languages >= {"zh", "all"}:
            print(f"  no longer needed in COMPAT.md: {line}")


if __name__ == "__main__":
    main()
