from __future__ import annotations

import json
import pathlib
import unittest

from sello_sdk import WebhookVerificationError, verify_webhook
from sello_sdk.types import is_document_batch_webhook_event, is_document_webhook_event

VECTORS = json.loads((pathlib.Path(__file__).parents[2] / "testdata" / "webhooks.json").read_text())["vectors"]


class WebhookTest(unittest.TestCase):
    def test_the_notifiers_signatures(self) -> None:
        for v in VECTORS:
            with self.subTest(v["name"]):
                def verify() -> object:
                    return verify_webhook(v["body"], v["header"], v["secrets"], tolerance=v["tolerance"], now=v["now"])

                if not v.get("error"):
                    event = verify_webhook(v["body"], v["header"], v["secrets"], tolerance=v["tolerance"], now=v["now"])
                    self.assertTrue(is_document_webhook_event(event))
                    self.assertFalse(is_document_batch_webhook_event(event))
                    self.assertEqual(event["data"]["id"], "01M4ZPXYG0ZWK89QT1070320GF")
                    continue
                with self.assertRaises(WebhookVerificationError) as e:
                    verify()
                self.assertEqual(e.exception.reason, v["error"])

    def test_bytes(self) -> None:
        v = VECTORS[0]
        event = verify_webhook(v["body"].encode(), v["header"], v["secrets"][0], now=v["now"])
        self.assertEqual(event["metadata"]["event_type"], "sello-platform.document-accepted")


if __name__ == "__main__":
    unittest.main()
