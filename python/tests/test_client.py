from __future__ import annotations

import os
import re
import unittest
from unittest import mock

import httpx

from sello_sdk import (
    AsyncSello,
    AuthenticationError,
    BadRequestError,
    ConflictError,
    InternalServerError,
    ProblemType,
    RateLimitError,
    Sello,
    SelloError,
    WaitTimeoutError,
)

from .fake import ISSUER, KEY, Platform, doc, problem

UUID = re.compile(r"^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$")


class SyncTest(unittest.TestCase):
    def setUp(self) -> None:
        self.platform = Platform()
        self.sello = Sello(api_key=KEY, base_url="https://sello.test", http_client=httpx.Client(transport=httpx.MockTransport(self.platform.handle)))

    def test_the_key_and_the_environment(self) -> None:
        self.platform.on("GET", "/issuers/self", {"json": ISSUER})
        self.sello.organization.retrieve_issuer(flow_id="flow-1")
        r = self.platform.received[0]
        self.assertEqual(r.headers["authorization"], f"Bearer {KEY}")
        self.assertTrue(r.headers["user-agent"].startswith("sello-sdk-python/"))
        self.assertEqual(r.headers["x-flow-id"], "flow-1")
        self.assertEqual(self.sello.environment, "TEST")
        self.assertEqual(Sello(api_key="sello_prod_x").environment, "PRODUCTION")
        with mock.patch.dict(os.environ, {"SELLO_API_KEY": ""}):
            with self.assertRaises(SelloError):
                Sello()

    def test_emitting_completes_the_issuer_once(self) -> None:
        self.platform.on("GET", "/issuers/self", {"json": ISSUER})
        self.platform.on("POST", "/documents", {"status": 201, "json": doc("ACCEPTED")})
        self.sello.documents.create(content={"a": 1}, wait=5)
        self.sello.documents.create(content={"a": 2})
        selfs = [r for r in self.platform.received if r.url.path == "/issuers/self"]
        posts = [i for i, r in enumerate(self.platform.received) if r.method == "POST"]
        self.assertEqual(len(selfs), 1)
        self.assertEqual(self.platform.body(posts[0]), {"content": {"a": 1}, "country": "SV", "issuer_id": ISSUER["id"]})
        first, second = (self.platform.received[i] for i in posts)
        self.assertEqual(first.headers["prefer"], "wait=5")
        self.assertNotIn("prefer", second.headers)
        self.assertRegex(first.headers["idempotency-key"], UUID)
        self.assertNotEqual(first.headers["idempotency-key"], second.headers["idempotency-key"])

    def test_a_503_is_retried_with_the_same_key(self) -> None:
        self.platform.on(
            "POST", "/documents",
            {"status": 503, "json": problem(503), "headers": {"Retry-After": "0"}},
            {"status": 201, "json": doc("ACCEPTED")},
        )
        d = self.sello.documents.create(country="SV", issuer_id="X", content={}, idempotency_key="mine")
        self.assertEqual(d["status"], "ACCEPTED")
        self.assertEqual([r.headers["idempotency-key"] for r in self.platform.received], ["mine", "mine"])

    def test_a_batch_is_completed(self) -> None:
        self.platform.on("GET", "/issuers/self", {"json": ISSUER})
        self.platform.on("POST", "/document-batches", {"status": 207, "json": {"id": "B", "items": []}})
        self.sello.document_batches.create(documents=[{"content": {}}, {"content": {}, "idempotency_key": "k2"}])
        sent = self.platform.body(-1)
        self.assertEqual(sent["country"], "SV")
        self.assertEqual(sent["documents"][0]["issuer_id"], ISSUER["id"])
        self.assertRegex(sent["documents"][0]["idempotency_key"], UUID)
        self.assertEqual(sent["documents"][1]["idempotency_key"], "k2")

    def test_wait_for(self) -> None:
        self.platform.on("GET", "/documents/D", {"json": doc("QUEUED", "D")}, {"json": doc("ACCEPTED", "D")})
        self.assertEqual(self.sello.documents.wait_for("D", interval=0.001)["status"], "ACCEPTED")
        self.platform.on("GET", "/documents/Q", {"json": doc("QUEUED", "Q")})
        with self.assertRaises(WaitTimeoutError) as e:
            self.sello.documents.wait_for("Q", max_wait=0.02, interval=0.005)
        self.assertEqual(e.exception.document["id"], "Q")

    def test_a_problem(self) -> None:
        self.platform.on("POST", "/documents", {
            "status": 400, "headers": {"X-Flow-ID": "flow-9"},
            "json": problem(400, ProblemType.INVALID_DOCUMENT, detail="El documento tiene errores.",
                            findings=[{"field": "resumen", "severity": "ERROR", "message": "Falta.", "source": "SCHEMA"}]),
        })
        with self.assertRaises(BadRequestError) as e:
            self.sello.documents.create(country="SV", issuer_id="X", content={})
        err = e.exception
        self.assertTrue(err.is_problem(ProblemType.INVALID_DOCUMENT))
        self.assertEqual(err.problem["findings"][0]["field"], "resumen")
        self.assertEqual(err.flow_id, "flow-9")
        self.assertEqual(err.detail, "El documento tiene errores.")
        self.assertEqual(len(self.platform.received), 1)

    def test_what_isnt_retried(self) -> None:
        self.platform.on("POST", "/documents/D/cancellations", {"status": 409, "json": problem(409, "https://sello.tax/problems/document-not-cancellable")})
        with self.assertRaises(ConflictError):
            self.sello.documents.cancel("D", reason="x")
        self.platform.on("POST", "/integrations", {"status": 500, "json": problem(500)})
        with self.assertRaises(InternalServerError):
            self.sello.integrations.create(type="WEBHOOK")
        self.assertEqual(len(self.platform.received), 2)
        self.platform.on("GET", "/integrations/I", {"status": 500, "json": problem(500)})
        with self.assertRaises(InternalServerError):
            self.sello.integrations.retrieve("I", max_retries=1)
        self.assertEqual(len(self.platform.received), 4)
        self.platform.on("POST", "/integrations", {"status": 429, "json": problem(429), "headers": {"Retry-After": "3600"}})
        with self.assertRaises(RateLimitError):
            self.sello.integrations.create(type="WEBHOOK")
        self.assertEqual(len(self.platform.received), 5)
        self.platform.on("GET", "/issuers", {"status": 401, "json": problem(401)})
        with self.assertRaises(AuthenticationError):
            self.sello.issuers.list()
        self.platform.on("GET", "/issuers/self", {"status": 502, "body": b"<html>bad gateway</html>"})
        with self.assertRaises(InternalServerError) as e:
            self.sello.organization.retrieve_issuer(max_retries=0)
        self.assertEqual((e.exception.status, e.exception.type), (502, "about:blank"))

    def test_pages_and_files(self) -> None:
        self.platform.on(
            "GET", "/documents",
            {"json": {"items": [doc("ACCEPTED", "A"), doc("ACCEPTED", "B")], "next": "c2"}},
            {"json": {"items": [doc("REJECTED", "C")]}},
        )
        ids = [d["id"] for d in self.sello.documents.list(status=["ACCEPTED", "REJECTED"], limit=2)]
        self.assertEqual(ids, ["A", "B", "C"])
        first, second = self.platform.received
        self.assertEqual(first.url.params["status"], "ACCEPTED,REJECTED")
        self.assertNotIn("cursor", first.url.params)
        self.assertEqual((second.url.params["cursor"], second.url.params["limit"]), ("c2", "2"))

        self.platform.on("GET", "/documents/D", {"body": b"%PDF", "headers": {"Content-Type": "application/pdf", "Content-Disposition": 'attachment; filename="DTE-01.pdf"'}})
        f = self.sello.documents.retrieve_pdf("D")
        self.assertEqual(self.platform.received[-1].headers["accept"], "application/pdf")
        self.assertEqual((f.content_type, f.filename, f.text()), ("application/pdf", "DTE-01.pdf", "%PDF"))
        self.platform.on("GET", "/documents/a%2Fb/fiscal-file", {"json": {"firmaElectronica": "x"}})
        self.assertEqual(self.sello.documents.retrieve_fiscal_file("a/b").json(), {"firmaElectronica": "x"})
        self.platform.on("DELETE", "/integrations/I", {"status": 204})
        self.assertIsNone(self.sello.integrations.delete("I"))

    def test_a_null_member_is_sent(self) -> None:
        self.platform.on("PATCH", "/integrations/I", {"json": {}})
        self.sello.integrations.update("I", storage={"prefix": None})
        self.assertEqual(self.platform.body(0), {"storage": {"prefix": None}})


class AsyncTest(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self) -> None:
        self.platform = Platform()
        self.sello = AsyncSello(api_key=KEY, base_url="https://sello.test", http_client=httpx.AsyncClient(transport=httpx.MockTransport(self.platform.handle)))

    async def asyncTearDown(self) -> None:
        await self.sello.close()

    async def test_emitting_and_waiting(self) -> None:
        self.platform.on("GET", "/issuers/self", {"json": ISSUER})
        self.platform.on("POST", "/documents", {"status": 503, "json": problem(503), "headers": {"Retry-After": "0"}}, {"status": 201, "json": doc("QUEUED", "D")})
        self.platform.on("GET", "/documents/D", {"json": doc("ACCEPTED", "D")})
        d = await self.sello.documents.create(content={})
        self.assertEqual(d["status"], "QUEUED")
        self.assertEqual((await self.sello.documents.wait_for(d["id"]))["status"], "ACCEPTED")
        posts = [r for r in self.platform.received if r.method == "POST"]
        self.assertEqual(posts[0].headers["idempotency-key"], posts[1].headers["idempotency-key"])

    async def test_pages(self) -> None:
        self.platform.on("GET", "/issuers", {"json": {"items": [ISSUER], "next": "n"}}, {"json": {"items": [ISSUER]}})
        page = await self.sello.issuers.list()
        self.assertTrue(page.has_next_page())
        self.assertEqual(len([i async for i in page]), 2)


if __name__ == "__main__":
    unittest.main()
