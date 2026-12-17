from __future__ import annotations

import json
import re
from dataclasses import dataclass
from typing import Any
from urllib.parse import unquote


@dataclass(frozen=True)
class FileResponse:
    """A file the platform answered with: a document's PDF, its fiscal file, the
    authority's answer, a received document's original."""

    data: bytes
    """Its bytes, as they came."""
    content_type: str
    """``application/pdf``, ``application/json``, ``application/xml``…"""
    filename: str | None = None
    """The name the platform gives it (``Content-Disposition``)."""

    def text(self) -> str:
        """Its bytes as UTF-8 text: the JSON or the XML of a fiscal file."""
        return self.data.decode("utf-8")

    def json(self) -> Any:
        """Its JSON, for the files that are JSON."""
        return json.loads(self.data)


def filename_of(disposition: str | None) -> str | None:
    if not disposition:
        return None
    star = re.search(r"filename\*\s*=\s*UTF-8''([^;]+)", disposition, re.I)
    if star:
        return unquote(star.group(1).strip())
    plain = re.search(r'filename\s*=\s*("([^"]*)"|[^;]+)', disposition, re.I)
    if not plain:
        return None
    return (plain.group(2) if plain.group(2) is not None else plain.group(1)).strip()
