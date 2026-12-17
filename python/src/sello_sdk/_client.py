from __future__ import annotations

from collections.abc import Mapping, Sequence
from types import TracebackType
from typing import TYPE_CHECKING, Literal

import httpx

from ._core import AsyncCore, SyncCore
from ._resources import _AsyncResources, _SyncResources
from ._webhooks import verify_webhook

if TYPE_CHECKING:
    from .types import WebhookEvent


class Webhooks:
    """The webhooks' signatures."""

    @staticmethod
    def verify(
        payload: bytes | str,
        signature: str | None,
        secrets: str | Sequence[str],
        *,
        tolerance: float = 300,
        now: float | None = None,
    ) -> WebhookEvent:
        """See ``verify_webhook``."""
        return verify_webhook(payload, signature, secrets, tolerance=tolerance, now=now)


class Sello(_SyncResources):
    """The client of Sello's e-invoicing platform (``api.sello.tax``), with an API
    key of one organization and one environment.

    ``api_key`` defaults to ``SELLO_API_KEY``, and ``base_url`` to
    ``SELLO_BASE_URL`` or ``https://api.sello.tax``. ``timeout`` is in seconds;
    ``max_retries`` is how many times a failed request is tried again.
    """

    webhooks = Webhooks()

    def __init__(
        self,
        *,
        api_key: str | None = None,
        base_url: str | None = None,
        timeout: float = 60.0,
        max_retries: int = 2,
        default_headers: Mapping[str, str] | None = None,
        http_client: httpx.Client | None = None,
    ) -> None:
        self._core = SyncCore(
            api_key=api_key,
            base_url=base_url,
            timeout=timeout,
            max_retries=max_retries,
            default_headers=default_headers,
            http_client=http_client,
        )
        super().__init__(self._core)

    @property
    def environment(self) -> Literal["TEST", "PRODUCTION"] | None:
        """The key's environment, by its prefix."""
        return self._core.environment

    def close(self) -> None:
        self._core.http.close()

    def __enter__(self) -> Sello:
        return self

    def __exit__(self, exc_type: type[BaseException] | None, exc: BaseException | None, tb: TracebackType | None) -> None:
        self.close()


class AsyncSello(_AsyncResources):
    """``Sello`` for asyncio: every operation is a coroutine."""

    webhooks = Webhooks()

    def __init__(
        self,
        *,
        api_key: str | None = None,
        base_url: str | None = None,
        timeout: float = 60.0,
        max_retries: int = 2,
        default_headers: Mapping[str, str] | None = None,
        http_client: httpx.AsyncClient | None = None,
    ) -> None:
        self._core = AsyncCore(
            api_key=api_key,
            base_url=base_url,
            timeout=timeout,
            max_retries=max_retries,
            default_headers=default_headers,
            http_client=http_client,
        )
        super().__init__(self._core)

    @property
    def environment(self) -> Literal["TEST", "PRODUCTION"] | None:
        return self._core.environment

    async def close(self) -> None:
        await self._core.http.aclose()

    async def __aenter__(self) -> AsyncSello:
        return self

    async def __aexit__(self, exc_type: type[BaseException] | None, exc: BaseException | None, tb: TracebackType | None) -> None:
        await self.close()
