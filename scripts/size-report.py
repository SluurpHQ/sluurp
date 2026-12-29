"""What a Sluurp binary is made of, after each production build.

    python scripts/size-report.py dist/linux/sluurp [--crates]

Prints, and writes beside the binary as `size-report.md`:

- the binary's size;
- the files embedded in it (client/, ui/, vendored/), and the vendored
  packages by size;
- what's there twice: files embedded with the same bytes, and crates compiled
  in two versions (`cargo tree -d`);
- with --crates, each crate's share of the code (`cargo bloat`, a release
  build of its own, so slow).
"""
import hashlib, json, pathlib, subprocess, sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
EMBEDDED = ["client", "ui", "vendored"]


def mb(n):
    return f"{n / 1024 / 1024:.1f} MB" if n >= 1024 * 1024 else f"{n / 1024:.0f} KB"


def main():
    binary = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 and not sys.argv[1].startswith("--") else ROOT / "target" / "release" / "sluurp"
    lines = ["# Size report", ""]
    if binary.exists():
        lines += [f"Binary `{binary.name}`: **{mb(binary.stat().st_size)}**", ""]

    lines += ["## Embedded files", "", "| Folder | Size |", "|---|---|"]
    seen = {}
    for folder in EMBEDDED:
        total = 0
        for f in (ROOT / folder).rglob("*"):
            if f.is_file() and "node_modules" not in f.parts:
                data = f.read_bytes()
                total += len(data)
                seen.setdefault(hashlib.sha256(data).hexdigest(), []).append((str(f.relative_to(ROOT)).replace("\\", "/"), len(data)))
        lines.append(f"| `{folder}/` | {mb(total)} |")

    deps = json.loads((ROOT / "vendored" / "sluurp-deps.json").read_text(encoding="utf8"))
    sizes = []
    for name, p in deps.get("packages", {}).items():
        size = sum((ROOT / "vendored" / f).stat().st_size for f in p.get("files", {}) if (ROOT / "vendored" / f).exists())
        sizes.append((size, name))
    sizes.sort(reverse=True)
    lines += ["", "## Vendored packages", "", "| Package | Size |", "|---|---|"]
    lines += [f"| {name} | {mb(size)} |" for size, name in sizes[:15]]

    twice = [(paths, paths[0][1]) for paths in seen.values() if len(paths) > 1 and paths[0][1] > 1024]
    twice.sort(key=lambda t: -t[1] * (len(t[0]) - 1))
    lines += ["", "## Embedded twice", ""]
    if twice:
        lines += [f"- {mb(size)} × {len(paths)}: " + ", ".join(f"`{p}`" for p, _ in paths) for paths, size in twice[:20]]
    else:
        lines.append("Nothing: every embedded file is there once.")

    lines += ["", "## Crates in two versions", ""]
    try:
        out = subprocess.run(["cargo", "tree", "-d", "-e", "normal", "--target", "all"], cwd=ROOT, capture_output=True, text=True, timeout=300).stdout
        versions = {}
        for line in out.splitlines():
            if line and line[0].isalpha():
                parts = line.split()
                if len(parts) >= 2:
                    versions.setdefault(parts[0], set()).add(parts[1])
        dupes = sorted((k, sorted(v)) for k, v in versions.items() if len(v) > 1)
        lines += [f"- `{k}`: {', '.join(v)}" for k, v in dupes] or ["None."]
        lines += ["", "Most come in through other crates; `cargo tree -i <crate>@<version>` says which."]
    except Exception as e:
        lines.append(f"Not checked: {e}")

    if "--crates" in sys.argv:
        lines += ["", "## Code by crate", "", "```"]
        out = subprocess.run(["cargo", "bloat", "--release", "--crates", "-n", "30", "--bin", "sluurp"], cwd=ROOT, capture_output=True, text=True)
        lines += [l for l in out.stdout.splitlines() if l.strip()]
        lines.append("```")

    text = "\n".join(lines) + "\n"
    print(text)
    target = (binary.parent if binary.exists() else ROOT / "target") / "size-report.md"
    target.write_text(text, encoding="utf8")
    print(f"written to {target}")


main()
