from __future__ import annotations

import asyncio
import email.utils
import json
import math
import os
import random
import threading
import time
import uuid
from collections.abc import Mapping
from dataclasses import dataclass, field, replace
from typing import TYPE_CHECKING, Any, Literal, TypedDict, cast

import httpx

from ._errors import APIConnectionError, APIError, APITimeoutError, SelloError, WaitTimeoutError, api_error
from ._files import FileResponse, filename_of
from ._pagination import AsyncPage, SyncPage
from ._version import __version__

if TYPE_CHECKING:
    from .types import Document, Issuer, ProblemDetails

DEFAULT_BASE_URL = "https://api.sello.tax"
MAX_RETRY_AFTER = 60.0


class NotGiven:
    """A member left out of the request, unlike ``None``, which sends ``null``."""

    def __bool__(self) -> Literal[False]:
        return False

    def __repr__(self) -> str:
        return "NOT_GIVEN"


NOT_GIVEN = NotGiven()


class RequestOptions(TypedDict, total=False):
    """What every operation takes, after its own arguments."""

    flow_id: str
    """The request's ``X-Flow-ID``, to correlate it; the platform makes one otherwise."""
    timeout: float
    """This request's timeout, in seconds."""
    max_retries: int
    extra_headers: Mapping[str, str]


@dataclass(frozen=True)
class Spec:
    """A request as the generated resources describe it."""

    method: str
    path: str
    query: Mapping[str, Any] = field(default_factory=dict)
    body: Any = None
    idempotency_key: bool = False
    prefer: bool = False
    accept: str | None = None
    retry_safe: bool = True
    response: Literal["json", "file", "none"] = "json"
    autofill: Literal["document", "batch"] | None = None


def comma(values: Any) -> Any:
    """An array of the query, comma-separated."""
    if isinstance(values, NotGiven) or values is None:
        return values
    return ",".join(str(v) for v in values)


def environment_of(api_key: str) -> Literal["TEST", "PRODUCTION"] | None:
    """The environment a key is of, by its prefix."""
    if api_key.startswith("sello_test_"):
        return "TEST"
    if api_key.startswith("sello_prod_"):
        return "PRODUCTION"
    return None


def omit(**members: Any) -> dict[str, Any]:
    """The members given: a body or a query without what's ``NOT_GIVEN``."""
    return {k: v for k, v in members.items() if not isinstance(v, NotGiven)}


class _Base:
    def __init__(
        self,
        api_key: str | None,
        base_url: str | None,
        timeout: float,
        max_retries: int,
        default_headers: Mapping[str, str] | None,
    ) -> None:
        key = api_key or os.environ.get("SELLO_API_KEY")
        if not key:
            raise SelloError("No API key: pass api_key or set SELLO_API_KEY (sello_test_… or sello_prod_…).")
        self.api_key = key
        self.environment = environment_of(key)
        self.base_url = (base_url or os.environ.get("SELLO_BASE_URL") or DEFAULT_BASE_URL).rstrip("/")
        self.timeout = timeout
        self.max_retries = max_retries
        self.default_headers = dict(default_headers or {})
        self._issuer: Issuer | None = None

    def _url(self, spec: Spec) -> httpx.URL:
        params: list[tuple[str, str]] = []
        for k, v in spec.query.items():
            if v is None or isinstance(v, NotGiven):
                continue
            if isinstance(v, (list, tuple)):
                params.extend((k, str(x)) for x in v)
            elif isinstance(v, bool):
                params.append((k, "true" if v else "false"))
            else:
                params.append((k, str(v)))
        return httpx.URL(self.base_url + spec.path, params=params)

    def _headers(self, spec: Spec, idempotency_key: str | None, wait: float | None, opts: RequestOptions) -> dict[str, str]:
        headers = {
            "Authorization": f"Bearer {self.api_key}",
            "Accept": spec.accept or "application/json",
            "User-Agent": f"sello-sdk-python/{__version__}",
            **self.default_headers,
        }
        if spec.body is not None:
            headers["Content-Type"] = "application/json"
        if spec.idempotency_key:
            headers["Idempotency-Key"] = idempotency_key or str(uuid.uuid4())
        if spec.prefer and wait is not None:
            headers["Prefer"] = f"wait={max(0, round(wait))}"
        if "flow_id" in opts:
            headers["X-Flow-ID"] = opts["flow_id"]
        headers.update(opts.get("extra_headers", {}))
        return headers

    def _complete(self, spec: Spec, issuer: Issuer | None) -> Spec:
        body = dict(spec.body)
        if spec.autofill == "document":
            if issuer:
                body.setdefault("country", issuer["country"])
                body.setdefault("issuer_id", issuer["id"])
        elif spec.autofill == "batch":
            if issuer:
                body.setdefault("country", issuer["country"])
            docs = []
            for d in body.get("documents", []):
                d = dict(d)
                if issuer:
                    d.setdefault("issuer_id", issuer["id"])
                d.setdefault("idempotency_key", str(uuid.uuid4()))
                docs.append(d)
            body["documents"] = docs
        return replace(spec, body=body)

    @staticmethod
    def _needs_issuer(spec: Spec) -> bool:
        b = spec.body or {}
        if spec.autofill == "document":
            return not (b.get("country") and b.get("issuer_id"))
        if spec.autofill == "batch":
            return not b.get("country") or any(not d.get("issuer_id") for d in b.get("documents", []))
        return False

    @staticmethod
    def _parse(spec: Spec, res: httpx.Response) -> Any:
        if spec.response == "none" or res.status_code == 204:
            return None
        if spec.response == "file":
            return FileResponse(
                data=res.content,
                content_type=res.headers.get("content-type", "application/octet-stream"),
                filename=filename_of(res.headers.get("content-disposition")),
            )
        return res.json()

    @staticmethod
    def _error(res: httpx.Response) -> APIError:
        problem: dict[str, Any]
        try:
            parsed = res.json()
            problem = parsed if isinstance(parsed, dict) else {}
        except (json.JSONDecodeError, UnicodeDecodeError):
            problem = {}
        if not problem:
            problem = {"type": "about:blank", "title": res.reason_phrase or f"HTTP {res.status_code}", "status": res.status_code}
            if res.text:
                problem["detail"] = res.text[:500]
        problem.setdefault("type", "about:blank")
        problem.setdefault("status", res.status_code)
        problem.setdefault("title", res.reason_phrase)
        return api_error(res.status_code, cast("ProblemDetails", problem), res.headers)

    def _retry_wait(self, res: httpx.Response | None, attempt: int) -> float:
        if res is not None:
            after = retry_after(res.headers)
            if after is not None:
                return after
        return backoff(attempt)


class SyncCore(_Base):
    """What every generated resource of ``Sello`` sends its requests through."""

    def __init__(self, *, http_client: httpx.Client | None = None, **kwargs: Any) -> None:
        super().__init__(**kwargs)
        self.http = http_client or httpx.Client()
        self._lock = threading.Lock()

    def self_issuer(self) -> Issuer:
        """The key's issuer (``GET /issuers/self``), asked for once."""
        with self._lock:
            if self._issuer is None:
                self._issuer = cast("Issuer", self.request(Spec("GET", "/issuers/self"), None, None, {}))
            return self._issuer

    def request(self, spec: Spec, idempotency_key: str | None, wait: float | None, opts: RequestOptions) -> Any:
        if spec.autofill:
            spec = self._complete(spec, self.self_issuer() if self._needs_issuer(spec) else None)
        url = self._url(spec)
        headers = self._headers(spec, idempotency_key, wait, opts)
        content = None if spec.body is None else json.dumps(spec.body).encode()
        retries = opts.get("max_retries", self.max_retries)
        timeout = opts.get("timeout", self.timeout)
        attempt = 0
        while True:
            try:
                res = self.http.request(spec.method, url, headers=headers, content=content, timeout=timeout)
            except httpx.TimeoutException as e:
                err: SelloError = APITimeoutError(f"{spec.method} {spec.path} timed out")
                cause: Exception = e
            except httpx.TransportError as e:
                err, cause = APIConnectionError(f"{spec.method} {spec.path}: {e}"), e
            else:
                if res.is_success:
                    return self._parse(spec, res)
                error = self._error(res)
                if attempt < retries and retryable(res.status_code, spec.retry_safe):
                    wait_s = self._retry_wait(res, attempt)
                    if wait_s <= MAX_RETRY_AFTER:
                        time.sleep(wait_s)
                        attempt += 1
                        continue
                raise error
            if spec.retry_safe and attempt < retries:
                time.sleep(backoff(attempt))
                attempt += 1
                continue
            raise err from cause

    def page(self, spec: Spec, opts: RequestOptions) -> SyncPage[Any]:
        def fetch(cursor: str | None) -> SyncPage[Any]:
            query = dict(spec.query)
            if cursor:
                query["cursor"] = cursor
            r = self.request(replace(spec, query=query), None, None, opts)
            return SyncPage(r.get("items", []), r.get("next"), fetch)

        return fetch(None)

    def wait_for(self, document_id: str, timeout: float, interval: float, opts: RequestOptions) -> Document:
        deadline = time.monotonic() + timeout
        while True:
            doc = cast("Document", self.request(Spec("GET", f"/documents/{quote(document_id)}"), None, None, opts))
            if doc["status"] != "QUEUED":
                return doc
            if time.monotonic() + interval > deadline:
                raise WaitTimeoutError(doc)
            time.sleep(interval)
            interval = min(interval * 1.5, 10.0)


class AsyncCore(_Base):
    """What every generated resource of ``AsyncSello`` sends its requests through."""

    def __init__(self, *, http_client: httpx.AsyncClient | None = None, **kwargs: Any) -> None:
        super().__init__(**kwargs)
        self.http = http_client or httpx.AsyncClient()
        self._lock = asyncio.Lock()

    async def self_issuer(self) -> Issuer:
        async with self._lock:
            if self._issuer is None:
                self._issuer = cast("Issuer", await self.request(Spec("GET", "/issuers/self"), None, None, {}))
            return self._issuer

    async def request(self, spec: Spec, idempotency_key: str | None, wait: float | None, opts: RequestOptions) -> Any:
        if spec.autofill:
            spec = self._complete(spec, await self.self_issuer() if self._needs_issuer(spec) else None)
        url = self._url(spec)
        headers = self._headers(spec, idempotency_key, wait, opts)
        content = None if spec.body is None else json.dumps(spec.body).encode()
        retries = opts.get("max_retries", self.max_retries)
        timeout = opts.get("timeout", self.timeout)
        attempt = 0
        while True:
            try:
                res = await self.http.request(spec.method, url, headers=headers, content=content, timeout=timeout)
            except httpx.TimeoutException as e:
                err: SelloError = APITimeoutError(f"{spec.method} {spec.path} timed out")
                cause: Exception = e
            except httpx.TransportError as e:
                err, cause = APIConnectionError(f"{spec.method} {spec.path}: {e}"), e
            else:
                if res.is_success:
                    return self._parse(spec, res)
                error = self._error(res)
                if attempt < retries and retryable(res.status_code, spec.retry_safe):
                    wait_s = self._retry_wait(res, attempt)
                    if wait_s <= MAX_RETRY_AFTER:
                        await asyncio.sleep(wait_s)
                        attempt += 1
                        continue
                raise error
            if spec.retry_safe and attempt < retries:
                await asyncio.sleep(backoff(attempt))
                attempt += 1
                continue
            raise err from cause

    async def page(self, spec: Spec, opts: RequestOptions) -> AsyncPage[Any]:
        async def fetch(cursor: str | None) -> AsyncPage[Any]:
            query = dict(spec.query)
            if cursor:
                query["cursor"] = cursor
            r = await self.request(replace(spec, query=query), None, None, opts)
            return AsyncPage(r.get("items", []), r.get("next"), fetch)

        return await fetch(None)

    async def wait_for(self, document_id: str, timeout: float, interval: float, opts: RequestOptions) -> Document:
        deadline = time.monotonic() + timeout
        while True:
            doc = cast("Document", await self.request(Spec("GET", f"/documents/{quote(document_id)}"), None, None, opts))
            if doc["status"] != "QUEUED":
                return doc
            if time.monotonic() + interval > deadline:
                raise WaitTimeoutError(doc)
            await asyncio.sleep(interval)
            interval = min(interval * 1.5, 10.0)


def quote(segment: str) -> str:
    """A path segment, escaped."""
    from urllib.parse import quote as q

    return q(segment, safe="")


def retryable(status: int, safe: bool) -> bool:
    """``429`` always —nothing was done—, the rest only for what's safe to send again."""
    if status == 429:
        return True
    return safe and (status == 408 or status >= 500)


def backoff(attempt: int) -> float:
    """0.5 s, 1 s, 2 s… up to 8 s, with jitter."""
    return min(0.5 * 2**attempt, 8.0) * (0.75 + random.random() * 0.25)


def retry_after(headers: httpx.Headers) -> float | None:
    """``Retry-After``, in seconds: seconds, or an HTTP date."""
    v = headers.get("retry-after", "").strip()
    if not v:
        return None
    if v.isdigit():
        return float(v)
    try:
        when = email.utils.parsedate_to_datetime(v)
    except (TypeError, ValueError):
        return None
    return max(0.0, when.timestamp() - time.time()) if not math.isnan(when.timestamp()) else None
