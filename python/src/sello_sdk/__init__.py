"""The client of Sello's e-invoicing platform (``api.sello.tax``)."""

from . import types
from ._client import AsyncSello, Sello, Webhooks
from ._core import DEFAULT_BASE_URL, NOT_GIVEN, NotGiven, RequestOptions, environment_of
from ._errors import (
    APIConnectionError,
    APIError,
    APITimeoutError,
    AuthenticationError,
    BadRequestError,
    ConflictError,
    InternalServerError,
    NotFoundError,
    PermissionDeniedError,
    RateLimitError,
    SelloError,
    WaitTimeoutError,
    WebhookVerificationError,
)
from ._files import FileResponse
from ._pagination import AsyncPage, SyncPage
from ._version import __version__
from ._webhooks import DELIVERY_ID_HEADER, EVENT_ID_HEADER, EVENT_TYPE_HEADER, SIGNATURE_HEADER, verify_webhook
from .types import ProblemType

__all__ = [
    "APIConnectionError",
    "APIError",
    "APITimeoutError",
    "AsyncPage",
    "AsyncSello",
    "AuthenticationError",
    "BadRequestError",
    "ConflictError",
    "DEFAULT_BASE_URL",
    "DELIVERY_ID_HEADER",
    "EVENT_ID_HEADER",
    "EVENT_TYPE_HEADER",
    "FileResponse",
    "InternalServerError",
    "NOT_GIVEN",
    "NotFoundError",
    "NotGiven",
    "PermissionDeniedError",
    "ProblemType",
    "RateLimitError",
    "RequestOptions",
    "SIGNATURE_HEADER",
    "Sello",
    "SelloError",
    "SyncPage",
    "WaitTimeoutError",
    "WebhookVerificationError",
    "Webhooks",
    "__version__",
    "environment_of",
    "types",
    "verify_webhook",
]
