#!/usr/bin/env python3
"""Publish the tagged package unless its version is already indexed."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
from urllib.error import HTTPError, URLError
from urllib.request import Request, urlopen


def package_metadata(manifest: Path) -> tuple[str, str]:
    result = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        check=True,
        capture_output=True,
        text=True,
    )
    packages = json.loads(result.stdout)["packages"]
    for package in packages:
        if Path(package["manifest_path"]) == manifest:
            return str(package["name"]), str(package["version"])
    raise ValueError("root package not found in metadata")


def index_path(name: str) -> str:
    name = name.lower()
    if len(name) == 1:
        return f"1/{name}"
    if len(name) == 2:
        return f"2/{name}"
    if len(name) == 3:
        return f"3/{name[0]}/{name}"
    return f"{name[:2]}/{name[2:4]}/{name}"


def listed(index_url: str, name: str, version: str) -> bool:
    request = Request(
        f"{index_url.rstrip('/')}/{index_path(name)}",
        headers={"User-Agent": "release-workflow"},
    )
    try:
        with urlopen(request) as response:
            records = response.read().decode("utf-8").splitlines()
    except HTTPError as error:
        if error.code == 404:
            return False
        raise
    versions = [json.loads(record)["vers"] for record in records]
    return version in versions


def publish(tag: str, index_url: str, package: bool) -> None:
    name, committed = package_metadata(Path.cwd() / "Cargo.toml")
    version = tag.removeprefix("v")
    if committed != version:
        raise ValueError(
            f"tag {tag} does not match {name}'s committed version {committed}"
        )
    if listed(index_url, name, version):
        print(f"{name} {version} is already listed")
        return
    command = ["cargo", "publish", "--locked"]
    if package:
        command.extend(["-p", name])
    subprocess.run(command, check=True)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--package", action="store_true")
    args = parser.parse_args()
    try:
        publish(
            os.environ["GITHUB_REF_NAME"], os.environ["CRATE_INDEX_URL"], args.package
        )
    except (
        KeyError,
        ValueError,
        OSError,
        URLError,
        subprocess.CalledProcessError,
    ) as error:
        print(error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
