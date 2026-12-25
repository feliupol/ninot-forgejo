import pytest

from update_spec import source_for_tag


def test_source_for_tag() -> None:
    assert (
        source_for_tag("file:///raw/tag/v1/template\n", "v2")
        == "file:///raw/tag/v2/template"
    )


@pytest.mark.parametrize("source,tag", [("", "v2"), ("file:///raw/tag/v1/x", "../x")])
def test_invalid_source_or_tag(source: str, tag: str) -> None:
    with pytest.raises(ValueError):
        source_for_tag(source, tag)
