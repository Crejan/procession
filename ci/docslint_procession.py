"""docslint extension of procession: the crate table in README.md, from crates/*/Cargo.toml."""

from __future__ import annotations

import tomllib

from docslint import CheckError


def _binaries(crate, manifest: dict) -> str:
    # Cargo's rule: the [[bin]] targets, else src/main.rs under the package name.
    bins = [b["name"] for b in manifest.get("bin", []) if "name" in b]
    if not bins and (crate / "src/main.rs").is_file():
        bins = [manifest["package"]["name"]]
    return ", ".join(f"`{b}`" for b in bins) or "-"


def _row(crate) -> str:
    page = next((f"crates/{crate.name}/{n}" for n in ("SPEC.md", "README.md")
                 if (crate / n).is_file()), "")
    link = f"[`{page}`]({page})" if page else "-"
    path = crate / "Cargo.toml"
    if not path.is_file():
        return f"| `{crate.name}` | - | - | {link} |"
    try:
        manifest = tomllib.loads(path.read_text(encoding="utf-8"))
        package = manifest["package"]
    except (tomllib.TOMLDecodeError, KeyError) as exc:
        raise CheckError(f"crates/{crate.name}/Cargo.toml: {exc}") from exc
    desc = package.get("description", "-").replace("|", "\\|")
    return f"| `{package['name']}` | {_binaries(crate, manifest)} | {desc} | {link} |"


def crate_table(ctx) -> str:
    crates = sorted(d for d in (ctx.root / "crates").iterdir()
                    if d.is_dir() and not d.name.startswith("."))
    return "\n".join(["| Crate | Binary | Description | Page |", "|---|---|---|---|",
                      *(_row(c) for c in crates)])


BLOCKS = {"crates": ("README.md", crate_table)}
