#!/usr/bin/env python3
"""Update the pinned API description from a release tag."""

import argparse
from pathlib import Path
from urllib.request import urlopen


def source_for_tag(source: str, tag: str) -> str:
    prefix, marker, path = source.strip().partition("/raw/tag/")
    old_tag, separator, suffix = path.partition("/")
    if not marker:
        raise ValueError("invalid source URL")
    if not old_tag or not separator or not tag or "/" in tag:
        raise ValueError("invalid source URL or tag")
    return f"{prefix}/raw/tag/{tag}/{suffix}"


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("tag")
    args = parser.parse_args()
    root = Path(__file__).resolve().parent.parent
    source_file = root / "spec" / "SOURCE"
    url = source_for_tag(source_file.read_text(), args.tag)
    with urlopen(url) as response:
        template = response.read().decode("utf-8")
    content = template.replace("{{AppSubUrl | JSEscape}}", "").replace(
        "{{AppVer | JSEscape}}", args.tag.removeprefix("v")
    )
    (root / "spec" / "forgejo.v1.json").write_text(content)
    source_file.write_text(url + "\n")
    print(f"pinned spec {args.tag}")


if __name__ == "__main__":
    main()
