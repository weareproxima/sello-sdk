"""The client of Sello Chat (``api.chat.sello.tax``): answers about electronic
invoicing, citing the official documentation."""

from __future__ import annotations

import asyncio
import json
import os
import time
from collections.abc import AsyncIterator, Iterator, Sequence
from dataclasses import dataclass, field
from typing import Any, cast
from urllib.parse import quote

import httpx

from .._core import retry_after
from .._errors import APIConnectionError, APITimeoutError, SelloError, api_error
from .._version import __version__
from .types import (
    AskedQuestion,
    Citations,
    Configuration,
    DocumentSuggestions,
    Fragment,
    HistoryTurn,
    Metrics,
    Related,
    Validation,
)

DEFAULT_CHAT_BASE_URL = "https://api.chat.sello.tax"
_JSON_EVENTS = {"question", "validation", "fragments", "metrics", "related", "citations"}


@dataclass(frozen=True)
class ChatEvent:
    """One event of an answer, as the server streams it.

    ``type`` is ``question``, ``validation``, ``fragments``, ``token``,
    ``metrics``, ``related``, ``citations`` or ``done``, or the name of an
    event this version doesn't know. ``data`` is its JSON; ``text``, a
    token's piece of the answer, in Markdown, or an unknown event's data.
    """

    type: str
    data: Any = None
    text: str = ""


@dataclass
class Answer:
    """A whole answer: what ``ask`` collects of its events."""

    id: str
    """The question's: what ``rate`` takes."""
    question: AskedQuestion
    text: str = ""
    """The answer, in Markdown; it cites as ``[F3]`` or ``[V1]``, the keys of ``fragments``."""
    fragments: dict[str, Fragment] = field(default_factory=dict)
    validation: Validation | None = None
    """Only when the question carried a document."""
    metrics: Metrics | None = None
    related: Related | None = None
    citations: Citations | None = None


class ChatAnswerError(SelloError):
    """The answer failed: the message is the server's sentence for the person, in Spanish."""


def _body(question: str, jurisdiction: str | None, version: str | None, documents: Sequence[str] | None,
          history: Sequence[HistoryTurn] | None, fresh: bool | None) -> dict[str, Any]:
    body: dict[str, Any] = {"question": question}
    for k, v in (("jurisdiction", jurisdiction), ("version", version), ("fresh", fresh)):
        if v is not None:
            body[k] = v
    if documents is not None:
        body["documents"] = list(documents)
    if history is not None:
        body["history"] = list(history)
    return body


class _SSE:
    """Reads a ``text/event-stream`` line by line: each whole event, once its
    blank line comes; comments (``: latido``) left out."""

    def __init__(self) -> None:
        self.name = ""
        self.data: list[str] = []

    def feed(self, line: str) -> ChatEvent | None:
        if line == "":
            return self.end()
        if line.startswith("event:"):
            self.name = line[6:].lstrip()
        elif line.startswith("data:"):
            self.data.append(line[6:] if line[5:6] == " " else line[5:])
        return None

    def end(self) -> ChatEvent | None:
        if not self.name and not self.data:
            return None
        e = _event(self.name or "message", "\n".join(self.data))
        self.name, self.data = "", []
        return e


def _event(name: str, data: str) -> ChatEvent:
    if name in _JSON_EVENTS:
        return ChatEvent(name, json.loads(data))
    if name == "token":
        return ChatEvent(name, text=data)
    if name == "fail":
        raise ChatAnswerError(data)
    return ChatEvent(name, text=data)


class _Collector:
    def __init__(self) -> None:
        self.answer: Answer | None = None
        self.parts: list[str] = []
        self.rest: dict[str, Any] = {"fragments": {}}

    def add(self, e: ChatEvent) -> None:
        if e.type == "question":
            q = cast(AskedQuestion, e.data)
            self.answer = Answer(id=q["id"], question=q)
        elif e.type == "token":
            self.parts.append(e.text)
        elif e.type == "fragments":
            self.rest["fragments"].update(e.data)
        elif e.type in ("validation", "metrics", "related", "citations"):
            self.rest[e.type] = e.data

    def result(self) -> Answer:
        if self.answer is None:
            raise APIConnectionError("the answer ended before its question")
        a = self.answer
        a.text = "".join(self.parts)
        a.fragments = self.rest["fragments"]
        a.validation, a.metrics = self.rest.get("validation"), self.rest.get("metrics")
        a.related, a.citations = self.rest.get("related"), self.rest.get("citations")
        return a


class _Base:
    def __init__(self, api_key: str | None, base_url: str | None, timeout: float, max_retries: int) -> None:
        self.api_key = api_key if api_key is not None else os.environ.get("SELLO_CHAT_API_KEY") or None
        self.base_url = (base_url or os.environ.get("SELLO_CHAT_BASE_URL") or DEFAULT_CHAT_BASE_URL).rstrip("/")
        self.timeout = timeout
        self.max_retries = max_retries

    def _headers(self, accept: str, body: bool) -> dict[str, str]:
        h = {"Accept": accept, "User-Agent": f"sello-sdk-python/{__version__}"}
        if self.api_key:
            h["Authorization"] = f"Bearer {self.api_key}"
        if body:
            h["Content-Type"] = "application/json"
        return h

    def _retry(self, res: httpx.Response, attempt: int) -> float | None:
        """How long to wait before trying a 429 or a 503 again —nothing was
        answered nor charged—, or None to give up."""
        if res.status_code not in (429, 503) or attempt >= self.max_retries:
            return None
        wait = retry_after(res.headers)
        wait = 0.5 * 2**attempt if wait is None else wait
        return wait if wait <= 60 else None

    @staticmethod
    def _error(res: httpx.Response) -> Exception:
        try:
            problem = res.json()
        except (json.JSONDecodeError, UnicodeDecodeError):
            problem = None
        if not isinstance(problem, dict):
            problem = {"type": "about:blank", "title": res.reason_phrase, "status": res.status_code}
        problem.setdefault("type", "about:blank")
        problem.setdefault("status", res.status_code)
        problem.setdefault("title", res.reason_phrase)
        return api_error(res.status_code, cast(Any, problem), res.headers)


class SelloChat(_Base):
    """The client of Sello Chat. ``api_key`` is a personal key of Sello Chat Pro
    or Equipo (``sello_…``), ``SELLO_CHAT_API_KEY`` by default; without one, the
    requests are a visitor's. ``timeout`` (60 seconds) bounds each wait for the
    server: for the answer to start, and any silence that long in it, not a
    whole answer that keeps coming."""

    def __init__(self, *, api_key: str | None = None, base_url: str | None = None, timeout: float = 60.0,
                 max_retries: int = 2, http_client: httpx.Client | None = None) -> None:
        super().__init__(api_key, base_url, timeout, max_retries)
        self.http = http_client or httpx.Client()

    def stream(self, question: str, *, jurisdiction: str | None = None, version: str | None = None,
               documents: Sequence[str] | None = None, history: Sequence[HistoryTurn] | None = None,
               fresh: bool | None = None) -> Iterator[ChatEvent]:
        """The answer's events as the server streams them, until ``done``; a
        ``fail`` event raises ``ChatAnswerError``."""
        body = json.dumps(_body(question, jurisdiction, version, documents, history, fresh)).encode()
        for attempt in range(self.max_retries + 1):
            try:
                with self.http.stream("POST", self.base_url + "/questions", content=body,
                                      headers=self._headers("text/event-stream", True), timeout=self.timeout) as res:
                    if res.is_success:
                        sse = _SSE()
                        for line in [*res.iter_lines(), ""]:
                            e = sse.feed(line)
                            if e is not None:
                                yield e
                                if e.type == "done":
                                    return
                        return
                    res.read()
                    wait = self._retry(res, attempt)
                    if wait is None:
                        raise self._error(res)
            except httpx.TimeoutException as e:
                raise APITimeoutError("POST /questions timed out") from e
            except httpx.TransportError as e:
                raise APIConnectionError(f"POST /questions: {e}") from e
            time.sleep(wait)

    def ask(self, question: str, *, jurisdiction: str | None = None, version: str | None = None,
            documents: Sequence[str] | None = None, history: Sequence[HistoryTurn] | None = None,
            fresh: bool | None = None) -> Answer:
        """The whole answer to ``question``, once it's done."""
        c = _Collector()
        for e in self.stream(question, jurisdiction=jurisdiction, version=version, documents=documents,
                             history=history, fresh=fresh):
            c.add(e)
        return c.result()

    def configuration(self) -> Configuration:
        """The countries, their documentation, versions and example questions the server answers about."""
        return cast(Configuration, self._json("GET", "/configuration"))

    def suggestions(self, slug: str) -> DocumentSuggestions:
        """Questions a document answers, for whoever names it (``@slug``) without asking anything."""
        return cast(DocumentSuggestions, self._json("GET", f"/documents/{quote(slug, safe='')}/suggestions"))

    def rate(self, *, id: str, question: str, helpful: bool, reason: str | None = None,
             comment: str | None = None, jurisdiction: str | None = None) -> None:
        """Rates an answer: ``id`` is the question's, as ``ask`` returns it."""
        body: dict[str, Any] = {"id": id, "question": question, "helpful": helpful}
        for k, v in (("reason", reason), ("comment", comment), ("jurisdiction", jurisdiction)):
            if v is not None:
                body[k] = v
        self._json("POST", "/ratings", body)

    def _json(self, method: str, path: str, body: Any = None) -> Any:
        content = None if body is None else json.dumps(body).encode()
        for attempt in range(self.max_retries + 1):
            try:
                res = self.http.request(method, self.base_url + path, content=content,
                                        headers=self._headers("application/json", body is not None), timeout=self.timeout)
            except httpx.TimeoutException as e:
                raise APITimeoutError(f"{method} {path} timed out") from e
            except httpx.TransportError as e:
                raise APIConnectionError(f"{method} {path}: {e}") from e
            if res.is_success:
                return None if res.status_code == 204 or not res.content else res.json()
            wait = self._retry(res, attempt)
            if wait is None:
                raise self._error(res)
            time.sleep(wait)
        raise AssertionError("unreachable")

    def close(self) -> None:
        self.http.close()


class AsyncSelloChat(_Base):
    """``SelloChat`` for asyncio."""

    def __init__(self, *, api_key: str | None = None, base_url: str | None = None, timeout: float = 60.0,
                 max_retries: int = 2, http_client: httpx.AsyncClient | None = None) -> None:
        super().__init__(api_key, base_url, timeout, max_retries)
        self.http = http_client or httpx.AsyncClient()

    async def stream(self, question: str, *, jurisdiction: str | None = None, version: str | None = None,
                     documents: Sequence[str] | None = None, history: Sequence[HistoryTurn] | None = None,
                     fresh: bool | None = None) -> AsyncIterator[ChatEvent]:
        """The answer's events as the server streams them, until ``done``."""
        body = json.dumps(_body(question, jurisdiction, version, documents, history, fresh)).encode()
        for attempt in range(self.max_retries + 1):
            try:
                async with self.http.stream("POST", self.base_url + "/questions", content=body,
                                            headers=self._headers("text/event-stream", True), timeout=self.timeout) as res:
                    if res.is_success:
                        sse = _SSE()
                        async for line in res.aiter_lines():
                            e = sse.feed(line)
                            if e is not None:
                                yield e
                                if e.type == "done":
                                    return
                        last = sse.end()
                        if last is not None:
                            yield last
                        return
                    await res.aread()
                    wait = self._retry(res, attempt)
                    if wait is None:
                        raise self._error(res)
            except httpx.TimeoutException as e:
                raise APITimeoutError("POST /questions timed out") from e
            except httpx.TransportError as e:
                raise APIConnectionError(f"POST /questions: {e}") from e
            await asyncio.sleep(wait)

    async def ask(self, question: str, *, jurisdiction: str | None = None, version: str | None = None,
                  documents: Sequence[str] | None = None, history: Sequence[HistoryTurn] | None = None,
                  fresh: bool | None = None) -> Answer:
        c = _Collector()
        async for e in self.stream(question, jurisdiction=jurisdiction, version=version, documents=documents,
                                   history=history, fresh=fresh):
            c.add(e)
        return c.result()

    async def configuration(self) -> Configuration:
        return cast(Configuration, await self._json("GET", "/configuration"))

    async def suggestions(self, slug: str) -> DocumentSuggestions:
        return cast(DocumentSuggestions, await self._json("GET", f"/documents/{quote(slug, safe='')}/suggestions"))

    async def rate(self, *, id: str, question: str, helpful: bool, reason: str | None = None,
                   comment: str | None = None, jurisdiction: str | None = None) -> None:
        body: dict[str, Any] = {"id": id, "question": question, "helpful": helpful}
        for k, v in (("reason", reason), ("comment", comment), ("jurisdiction", jurisdiction)):
            if v is not None:
                body[k] = v
        await self._json("POST", "/ratings", body)

    async def _json(self, method: str, path: str, body: Any = None) -> Any:
        content = None if body is None else json.dumps(body).encode()
        for attempt in range(self.max_retries + 1):
            try:
                res = await self.http.request(method, self.base_url + path, content=content,
                                              headers=self._headers("application/json", body is not None), timeout=self.timeout)
            except httpx.TimeoutException as e:
                raise APITimeoutError(f"{method} {path} timed out") from e
            except httpx.TransportError as e:
                raise APIConnectionError(f"{method} {path}: {e}") from e
            if res.is_success:
                return None if res.status_code == 204 or not res.content else res.json()
            wait = self._retry(res, attempt)
            if wait is None:
                raise self._error(res)
            await asyncio.sleep(wait)
        raise AssertionError("unreachable")

    async def close(self) -> None:
        await self.http.aclose()


__all__ = ["DEFAULT_CHAT_BASE_URL", "Answer", "AsyncSelloChat", "ChatAnswerError", "ChatEvent", "SelloChat"]
