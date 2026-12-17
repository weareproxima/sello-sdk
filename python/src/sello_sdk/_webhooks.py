from __future__ import annotations

import hashlib
import hmac
import json
import time
from collections.abc import Sequence
from typing import TYPE_CHECKING, cast

from ._errors import WebhookVerificationError

if TYPE_CHECKING:
    from .types import WebhookEvent

SIGNATURE_HEADER = "Sello-Signature"
"""``t=<unix>,v1=<hex>``: what ``verify_webhook`` checks."""
EVENT_ID_HEADER = "Sello-Event-Id"
"""The event's ``metadata.eid``, the same in every retry: deduplicate by it."""
EVENT_TYPE_HEADER = "Sello-Event-Type"
DELIVERY_ID_HEADER = "Sello-Delivery-Id"


def verify_webhook(
    payload: bytes | str,
    signature: str | None,
    secrets: str | Sequence[str],
    *,
    tolerance: float = 300,
    now: float | None = None,
) -> WebhookEvent:
    """The event of a webhook request, once its ``Sello-Signature`` verifies.

    The signature is the HMAC-SHA256 of ``<t>.<raw body>``, keyed by the
    webhook's secret, with ``t`` within ``tolerance`` seconds of now. Pass the
    body as it came —parsed and serialized again it won't verify— and every
    secret that may sign it (for 24 hours after a rotation, both). Raises
    ``WebhookVerificationError`` otherwise.
    """
    body = payload.encode() if isinstance(payload, str) else payload
    malformed = WebhookVerificationError("the signature isn't t=<unix>,v1=<hex>", "malformed")
    if not signature:
        raise malformed
    t: str | None = None
    sigs: list[str] = []
    for part in signature.split(","):
        k, sep, v = part.strip().partition("=")
        if not sep:
            raise malformed
        if k == "t":
            t = v
        elif k == "v1":
            sigs.append(v)
    if t is None or not sigs:
        raise malformed
    try:
        ts = int(t)
    except ValueError:
        raise malformed from None
    if abs((time.time() if now is None else now) - ts) > tolerance:
        raise WebhookVerificationError("the signature's time is outside the tolerance", "expired")
    for secret in [secrets] if isinstance(secrets, str) else secrets:
        want = hmac.new(secret.encode(), t.encode() + b"." + body, hashlib.sha256).hexdigest()
        if any(s.isascii() and hmac.compare_digest(s, want) for s in sigs):
            return cast("WebhookEvent", json.loads(body))
    raise WebhookVerificationError("no v1 signature matches the secret", "mismatch")
