from __future__ import annotations

from typing import TYPE_CHECKING, Literal

import httpx

if TYPE_CHECKING:
    from .types import Document, ProblemDetails


class SelloError(Exception):
    """Every error the SDK raises."""


class APIError(SelloError):
    """The platform answered with an error: its status and its problem (RFC 9457).

    ``type`` says which one —compare it with ``ProblemType``— and ``detail``
    is written for a person, in Spanish. ``problem`` has the members of its
    type (``findings``, ``document_id``…).
    """

    status: int
    type: str
    title: str
    detail: str | None
    problem: ProblemDetails
    flow_id: str | None
    """The request's ``X-Flow-ID``: give it to Sello's support."""
    headers: httpx.Headers

    def __init__(self, status: int, problem: ProblemDetails, headers: httpx.Headers) -> None:
        self.status = status
        self.problem = problem
        self.type = problem.get("type", "about:blank")
        self.title = problem.get("title", "")
        self.detail = problem.get("detail")
        self.headers = headers
        self.flow_id = headers.get("x-flow-id")
        super().__init__(f"{status} {self.title}" + (f": {self.detail}" if self.detail else ""))

    def is_problem(self, type: str) -> bool:
        """Whether the problem is of ``type``, one of ``ProblemType``."""
        return self.type == type


class BadRequestError(APIError):
    """``400``: the request can't be made as it is (``invalid-document``, with its ``findings``…)."""


class AuthenticationError(APIError):
    """``401``: the API key is missing, malformed, unknown or revoked."""


class PermissionDeniedError(APIError):
    """``403``: the key may not do this."""


class NotFoundError(APIError):
    """``404``: it doesn't exist, or it's of the other environment."""


class ConflictError(APIError):
    """``409``: permanent until something changes (``duplicate-document``, ``issuer-not-ready``…)."""


class RateLimitError(APIError):
    """``429``: past the key's requests per minute; the SDK already retried."""


class InternalServerError(APIError):
    """``5xx``: the platform couldn't now; the SDK already retried what's safe to."""


def api_error(status: int, problem: ProblemDetails, headers: httpx.Headers) -> APIError:
    cls: type[APIError] = {
        400: BadRequestError,
        401: AuthenticationError,
        403: PermissionDeniedError,
        404: NotFoundError,
        409: ConflictError,
        429: RateLimitError,
    }.get(status, InternalServerError if status >= 500 else APIError)
    return cls(status, problem, headers)


class APIConnectionError(SelloError):
    """The platform couldn't be reached, or the connection dropped."""


class APITimeoutError(APIConnectionError):
    """The request took longer than its ``timeout``."""


class WebhookVerificationError(SelloError):
    """A webhook's signature doesn't verify: refuse the request."""

    def __init__(self, message: str, reason: Literal["malformed", "expired", "mismatch"]) -> None:
        super().__init__(message)
        self.reason = reason


class WaitTimeoutError(SelloError):
    """``documents.wait_for`` ran out of time with the document still ``QUEUED``."""

    def __init__(self, document: Document) -> None:
        super().__init__(f"document {document['id']} is still {document['status']}")
        self.document: Document = document

