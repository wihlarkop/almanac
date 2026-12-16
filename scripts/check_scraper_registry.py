#!/usr/bin/env python3
"""Generate and verify the scraper registry against catalog, CLI and workflow."""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
REGISTRY = ROOT / "scraper" / "providers.json"
MAIN = ROOT / "scraper" / "src" / "main.rs"
WORKFLOW = ROOT / ".github" / "workflows" / "scraper.yml"


def ids_from_yaml(root: Path = ROOT) -> dict[str, dict[str, str | None]]:
    result = {}
    for path in sorted((root / "providers").glob("*.yaml")):
        content = path.read_text(encoding="utf-8")
        provider = re.search(r"(?m)^id:\s*([a-z0-9_-]+)\s*$", content)
        if not provider:
            raise SystemExit(f"missing provider id: {path}")
        docs = re.search(r"(?m)^api_docs:\s*(.*?)\s*$", content)
        result[provider.group(1)] = {
            "display_name": (re.search(r"(?m)^display_name:\s*(.*?)\s*$", content) or [None, None])[1],
            "api_docs": docs.group(1).strip('"\'') if docs else None,
        }
    return result


def parse_dispatch(main: Path = MAIN) -> tuple[list[str], list[str]]:
    source = main.read_text(encoding="utf-8")
    simple_block = source.split("const SIMPLE_PROVIDERS:", 1)[1].split("];", 1)[0]
    custom = re.findall(r'run_custom!\("([a-z0-9_-]+)"\s*,', source)
    simple = re.findall(r'"([a-z0-9_-]+)"\s*,', simple_block)
    return custom, simple


def workflow_ids(workflow: Path = WORKFLOW) -> set[str]:
    text = workflow.read_text(encoding="utf-8")
    block = text.split("      provider:", 1)[1].split("    runs-on:", 1)[0]
    options = block.split("        options:", 1)[1]
    return set(re.findall(r"(?m)^\s*-\s*([a-z0-9_-]+)\s*$", options))


def build_registry(providers: dict[str, dict[str, str | None]], custom: set[str], simple: set[str]):
    records = []
    for provider, metadata in sorted(providers.items()):
        registration = "custom" if provider in custom else "generic" if provider in simple else "none"
        records.append(
            {
                "id": provider,
                "display_name": metadata["display_name"],
                "api_docs": metadata["api_docs"],
                "registration": registration,
                "extraction_status": "unverified",
                "disposition": "registered_unverified" if registration != "none" else "unregistered_unverified",
            }
        )
    return {"schema_version": 1, "providers": records}


def validate(providers, custom, simple, workflow):
    custom, simple = list(custom), list(simple)
    for category, ids in (("custom", custom), ("generic", simple)):
        duplicates = sorted({item for item in ids if ids.count(item) > 1})
        if duplicates:
            raise SystemExit(f"duplicate {category} dispatch registrations: {duplicates}")
    custom, simple = set(custom), set(simple)
    unknown_dispatch = (custom | simple) - providers.keys()
    if unknown_dispatch:
        raise SystemExit(f"CLI dispatch references unknown providers: {sorted(unknown_dispatch)}")
    if custom & simple:
        raise SystemExit(f"providers have duplicate dispatch registrations: {sorted(custom & simple)}")
    expected = build_registry(providers, custom, simple)
    if workflow != (custom | simple) | {"all"}:
        raise SystemExit(
            f"workflow provider options mismatch: missing={sorted(((custom | simple) | {'all'}) - workflow)}, "
            f"extra={sorted(workflow - ((custom | simple) | {'all'}))}"
        )
    return expected


def check_registry(actual, expected):
    if actual != expected:
        raise SystemExit("scraper/providers.json is stale; run python scripts/check_scraper_registry.py --write")


def main() -> int:
    providers = ids_from_yaml()
    custom, simple = parse_dispatch()
    runnable = set(custom) | set(simple)
    workflow = workflow_ids()
    if "--write-workflow" in sys.argv:
        text = WORKFLOW.read_text(encoding="utf-8")
        prefix, suffix = text.split("        options:\n", 1)
        _, tail = suffix.split("\n\nconcurrency:", 1)
        choices = "        options:\n          - all\n" + "".join(
            f"          - {provider}\n" for provider in sorted(runnable)
        )
        WORKFLOW.write_text(prefix + choices + "\nconcurrency:" + tail, encoding="utf-8")
        workflow = workflow_ids()
    expected = validate(providers, custom, simple, workflow)
    if "--write" in sys.argv:
        REGISTRY.parent.mkdir(parents=True, exist_ok=True)
        REGISTRY.write_text(json.dumps(expected, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    elif not REGISTRY.exists():
        raise SystemExit("scraper/providers.json is stale; run python scripts/check_scraper_registry.py --write")
    else:
        check_registry(json.loads(REGISTRY.read_text(encoding="utf-8")), expected)

    unregistered = providers.keys() - runnable
    print(f"registry ok: {len(providers)} providers, {len(custom)} custom, {len(simple)} generic, {len(unregistered)} unregistered")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
