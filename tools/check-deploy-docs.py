#!/usr/bin/env python3
"""Every setting the deployment page names must exist in a server.

A documentation page is a promise, and this one is dense with the exact strings
an operator will paste into a compose file. A variable that gets renamed, or a
metric that gets dropped, leaves the page confidently wrong — and unlike prose
that goes vague, a wrong `OPENCALC_*` name costs somebody an afternoon before
they conclude the documentation is lying.

Checked in one direction only. Every name **on the page** must exist in the
code; the code may hold names the page does not mention, because the page is
deliberately the settings an operator changes rather than an exhaustive dump.

The same holds for the Docker Hub overviews in `docs/registry/`, which are the
first thing somebody reads before `docker run`: a variable named there that no
server reads is a setting that silently does nothing.

And the page's commands must agree with the compose files they run. A compose
file whose services only `build:` cannot be pulled, so `docker compose up`
without `--build` reuses whatever was built last — stale after a `git pull` —
and a page saying the stack "pulls" describes images the file never names.
"""

import re
import sys
from pathlib import Path

PAGE = Path("webapp/deploy.html")
REGISTRY = Path("docs/registry")
SERVERS = ["casual-calc-host", "casual-calc-collab-server", "casual-calc-wopi"]
DEFAULT_COMPOSE = "docker-compose.yml"


def build_only_services(compose: str) -> list[str]:
    """Services that declare `build:` and no `image:`, so nothing can be pulled.

    Read by indentation rather than with a YAML library, so the gate needs no
    dependency: a service is a two-space key under `services:`, and its own
    keys sit at four spaces.
    """
    services: dict[str, set[str]] = {}
    current = None
    in_services = False
    for line in compose.splitlines():
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        if not line.startswith(" "):
            in_services = line.rstrip() == "services:"
            current = None
            continue
        if not in_services:
            continue
        key = re.match(r"^  ([A-Za-z0-9_.-]+):", line)
        if key:
            current = services.setdefault(key.group(1), set())
            continue
        own = re.match(r"^    ([A-Za-z_]+):", line)
        if own and current is not None:
            current.add(own.group(1))
    return sorted(
        name
        for name, keys in services.items()
        if "build" in keys and "image" not in keys
    )


def compose_problems(page: str) -> list[str]:
    problems = []
    blocks = re.findall(r"<pre[^>]*>(.*?)</pre>", page, flags=re.DOTALL)
    for block in blocks:
        for line in re.sub(r"<[^>]+>", "", block).splitlines():
            command = line.split("#", 1)[0].split()
            if command[:2] != ["docker", "compose"] or "up" not in command:
                continue
            file = DEFAULT_COMPOSE
            if "-f" in command and command.index("-f") + 1 < len(command):
                file = command[command.index("-f") + 1]
            if not Path(file).exists():
                problems.append(
                    f"{PAGE} runs `{' '.join(command)}` against {file}, which is missing"
                )
                continue
            built = build_only_services(Path(file).read_text())
            if built and "--build" not in command:
                problems.append(
                    f"{PAGE} runs `{' '.join(command)}` without --build, but {file} only builds "
                    f"{', '.join(built)} — a later run reuses a stale build"
                )
    built = build_only_services(Path(DEFAULT_COMPOSE).read_text())
    if built and re.search(r"pulls\s+rather\s+than\s+builds", page):
        problems.append(
            f"{PAGE} says the stack pulls rather than builds, but {DEFAULT_COMPOSE} "
            f"names no image for {', '.join(built)}"
        )
    return problems


def main() -> int:
    if not PAGE.exists():
        print(f"::error::{PAGE} is missing", file=sys.stderr)
        return 1

    page = PAGE.read_text()
    source = "".join(
        f.read_text()
        for server in SERVERS
        for f in Path("server", server, "src").rglob("*.rs")
    )

    problems = []

    variables = sorted(set(re.findall(r"OPENCALC_[A-Z_0-9]+", page)))
    for name in variables:
        if f'"{name}"' not in source:
            problems.append(f"{PAGE} documents {name}, which no server reads")

    metrics = sorted(set(re.findall(r"opencalc_[a-z_]+", page)))
    for name in metrics:
        if name not in source:
            problems.append(f"{PAGE} documents the metric {name}, which nothing emits")

    for overview in sorted(REGISTRY.glob("*.md")):
        for name in sorted(
            set(re.findall(r"OPENCALC_[A-Z_0-9]+", overview.read_text()))
        ):
            if f'"{name}"' not in source:
                problems.append(f"{overview} documents {name}, which no server reads")

    problems += compose_problems(page)

    # A page that names nothing would pass every check above.
    if len(variables) < 20:
        problems.append(
            f"{PAGE} names only {len(variables)} settings — it used to document far more, "
            "so either a section was lost or this check is reading the wrong file"
        )

    for problem in problems:
        print(f"::error::{problem}", file=sys.stderr)
    if problems:
        return 1

    print(f"deployment page: {len(variables)} settings and {len(metrics)} metrics all exist")
    return 0


if __name__ == "__main__":
    sys.exit(main())
