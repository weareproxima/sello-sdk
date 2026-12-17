"""A stand-in for the platform, as an httpx transport."""

from __future__ import annotations

import json
from typing import Any

import httpx

KEY = "sello_test_0123456789abcdefghijklmnopqrstuvwxyzABCDEFG"

ISSUER = {
    "id": "01M4ZPXYG01S1D9JQ8GS4GHR5R", "country": "SV", "tax_id": "06140101001234", "name": "Ejemplo",
    "establishments": [], "credentials": {}, "state": "TESTING", "environments": [], "logo_supported": True,
    "created_at": "2026-12-01T00:00:00.000Z", "modified_at": "2026-12-01T00:00:00.000Z",
}


def doc(status: str, id: str = "01M4ZPXYG0ZWK89QT1070320GF") -> dict[str, Any]:
    return {
        "id": id, "country": "SV", "environment": "TEST", "issuer_id": ISSUER["id"], "type": "01", "status": status,
        "identifiers": [], "warnings": [], "artifact_sha256": "35eb",
        "created_at": "2026-12-17T15:04:05.000Z", "modified_at": "2026-12-17T15:04:05.000Z",
    }


def problem(status: int, type: str = "about:blank", **members: Any) -> dict[str, Any]:
    return {"type": type, "title": "Error", "status": status, **members}


class Platform:
    """Answers each route with its answers, in order; the last one repeats."""

    def __init__(self) -> None:
        self.received: list[httpx.Request] = []
        self.routes: dict[str, list[dict[str, Any]]] = {}

    def on(self, method: str, path: str, *answers: dict[str, Any]) -> None:
        self.routes[f"{method} {path}"] = list(answers)

    def handle(self, request: httpx.Request) -> httpx.Response:
        request.read()
        self.received.append(request)
        answers = self.routes.get(f"{request.method} {request.url.raw_path.decode().split('?')[0]}")
        if not answers:
            return httpx.Response(404, json=problem(404))
        a = answers.pop(0) if len(answers) > 1 else answers[0]
        status = a.get("status", 200)
        headers = dict(a.get("headers", {}))
        if "json" in a:
            headers["Content-Type"] = "application/problem+json" if status >= 400 else "application/json"
            return httpx.Response(status, content=json.dumps(a["json"]).encode(), headers=headers)
        return httpx.Response(status, content=a.get("body", b""), headers=headers)

    def body(self, i: int) -> Any:
        return json.loads(self.received[i].content)
