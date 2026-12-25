import io
import json
from pathlib import Path
import subprocess
from urllib.error import HTTPError, URLError

import pytest

import publish_crate


def test_index_paths() -> None:
    assert [
        publish_crate.index_path(name) for name in ("a", "ab", "abc", "Example")
    ] == ["1/a", "2/ab", "3/a/abc", "ex/am/example"]


@pytest.mark.parametrize("package", [False, True])
@pytest.mark.parametrize("is_listed", [False, True])
def test_publish(
    monkeypatch: pytest.MonkeyPatch, package: bool, is_listed: bool
) -> None:
    commands: list[list[str]] = []
    monkeypatch.setattr(
        publish_crate, "package_metadata", lambda _: ("example", "1.2.3")
    )
    monkeypatch.setattr(publish_crate, "listed", lambda *_: is_listed)
    monkeypatch.setattr(
        subprocess, "run", lambda command, **_: commands.append(command)
    )
    publish_crate.publish("v1.2.3", "file:///index", package)
    expected = ["cargo", "publish", "--locked"] + (["-p", "example"] if package else [])
    assert commands == ([] if is_listed else [expected])


def test_wrong_tag_stops_before_index(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr(
        publish_crate, "package_metadata", lambda _: ("example", "2.0.0")
    )
    monkeypatch.setattr(
        publish_crate, "listed", lambda *_: pytest.fail("index queried")
    )
    with pytest.raises(ValueError):
        publish_crate.publish("v1.2.3", "file:///index", False)


@pytest.mark.parametrize("status", [404, 500])
def test_http_errors(monkeypatch: pytest.MonkeyPatch, status: int) -> None:
    def fail(*_: object) -> None:
        raise HTTPError("file:///index", status, "error", {}, None)

    monkeypatch.setattr(publish_crate, "urlopen", fail)
    if status == 404:
        assert not publish_crate.listed("file:///index", "example", "1.2.3")
    else:
        with pytest.raises(HTTPError):
            publish_crate.listed("file:///index", "example", "1.2.3")


def test_listed_and_unlisted(monkeypatch: pytest.MonkeyPatch) -> None:
    body = (json.dumps({"vers": "1.2.3"}) + "\n").encode()
    monkeypatch.setattr(publish_crate, "urlopen", lambda _: io.BytesIO(body))
    assert publish_crate.listed("file:///index", "example", "1.2.3")
    assert not publish_crate.listed("file:///index", "example", "2.0.0")


def test_network_error_propagates(monkeypatch: pytest.MonkeyPatch) -> None:
    def fail(*_: object) -> None:
        raise URLError("offline")

    monkeypatch.setattr(publish_crate, "urlopen", fail)
    with pytest.raises(URLError):
        publish_crate.listed("file:///index", "example", "1.2.3")


def test_metadata_selects_root_package(
    monkeypatch: pytest.MonkeyPatch, tmp_path: Path
) -> None:
    output = json.dumps(
        {
            "packages": [
                {
                    "manifest_path": str(tmp_path / "other" / "Cargo.toml"),
                    "name": "other",
                    "version": "0",
                },
                {
                    "manifest_path": str(tmp_path / "Cargo.toml"),
                    "name": "example",
                    "version": "1.2.3",
                },
            ]
        }
    )
    monkeypatch.setattr(
        subprocess, "run", lambda *_, **__: subprocess.CompletedProcess([], 0, output)
    )
    assert publish_crate.package_metadata(tmp_path / "Cargo.toml") == (
        "example",
        "1.2.3",
    )


def test_malformed_index_fails_closed(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr(
        publish_crate, "urlopen", lambda _: io.BytesIO(b'{"vers":"1.2.3"}\ninvalid')
    )
    with pytest.raises(ValueError):
        publish_crate.listed("file:///index", "example", "1.2.3")
