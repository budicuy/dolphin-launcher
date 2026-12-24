#!/usr/bin/env python3
"""Validate dolphin-launcher i18n locale JSON files against en.json."""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
LOCALES_DIR = ROOT / "crates" / "i18n" / "locales"
EN_PATH = LOCALES_DIR / "en.json"
PLACEHOLDER_RE = re.compile(r"\{([^{}]+)\}")
ASCII_WORD_RE = re.compile(r"\b[A-Za-z]{3,}\b")


def extract_placeholders(value: str) -> list[str]:
    return sorted(PLACEHOLDER_RE.findall(value))


def validate_file(path: Path, en_map: dict[str, str]) -> tuple[list[str], list[str]]:
    errors: list[str] = []
    warnings: list[str] = []

    if not path.is_file():
        return ([f"{path}: file not found"], [])

    try:
        raw_text = path.read_text(encoding="utf-8")
    except Exception as exc:
        return ([f"{path}: UTF-8 read error: {exc}"], [])

    try:
        data = json.loads(raw_text)
    except json.JSONDecodeError as exc:
        return ([f"{path}: invalid JSON: {exc}"], [])

    if not isinstance(data, dict):
        return ([f"{path}: root must be a JSON object"], [])

    for k, v in data.items():
        if not isinstance(k, str) or not isinstance(v, str):
            errors.append(f"{path.name}: key/value must be strings ({k!r})")

    if errors:
        return (errors, warnings)

    en_keys = set(en_map.keys())
    loc_keys = set(data.keys())
    missing = sorted(en_keys - loc_keys)
    extra = sorted(loc_keys - en_keys)
    if missing:
        errors.append(f"{path.name}: missing {len(missing)} keys (sample: {missing[:5]})")
    if extra:
        errors.append(f"{path.name}: extra {len(extra)} keys (sample: {extra[:5]})")

    identical_multiword: list[str] = []
    for key, en_val in en_map.items():
        if key not in data:
            continue
        val = data[key]
        if not val.strip():
            errors.append(f"{path.name}: key {key!r} is empty/whitespace")
            continue
        en_ph = extract_placeholders(en_val)
        loc_ph = extract_placeholders(val)
        if en_ph != loc_ph:
            errors.append(
                f"{path.name}: placeholder mismatch for {key!r}: expected {en_ph}, got {loc_ph}"
            )
        if path.name != "en.json" and val == en_val and len(ASCII_WORD_RE.findall(en_val)) >= 3:
            identical_multiword.append(key)

    if identical_multiword:
        warnings.append(
            f"{path.name}: {len(identical_multiword)} keys identical to en.json with >=3 ASCII words "
            f"(sample: {identical_multiword[:8]})"
        )

    return (errors, warnings)


def main(argv: list[str]) -> int:
    en_map = json.loads(EN_PATH.read_text(encoding="utf-8"))
    if not isinstance(en_map, dict) or not en_map:
        print("ERROR: en.json must be a non-empty JSON object", file=sys.stderr)
        return 1

    targets = [Path(arg) for arg in argv] if argv else sorted(LOCALES_DIR.glob("*.json"))
    if not targets:
        print("ERROR: no locale files specified or found", file=sys.stderr)
        return 1

    any_error = False
    for target in targets:
        errors, warnings = validate_file(target, en_map)
        if errors:
            any_error = True
            print(f"FAIL {target.name} ({len(errors)} errors):")
            for err in errors[:20]:
                print(f"  - {err}")
        else:
            print(f"OK   {target.name} ({len(en_map)} keys)")
        for warn in warnings:
            print(f"  WARN: {warn}")

    return 1 if any_error else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
