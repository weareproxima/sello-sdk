from __future__ import annotations

import json
import pathlib
import unittest

import httpx

from sello_sdk import RateLimitError
from sello_sdk.chat import AsyncSelloChat, ChatAnswerError, SelloChat

from .fake import Platform

FIXTURES = json.loads((pathlib.Path(__file__).parents[2] / "testdata" / "chat.json").read_text())
SSE = {"Content-Type": "text/event-stream"}
QUOTA = {"status": 429, "headers": {"Retry-After": "0"},
         "json": {"type": "https://sello.tax/problems/quota-exceeded", "title": "Too Many Requests", "status": 429}}


class ChatTest(unittest.TestCase):
    def setUp(self) -> None:
        self.server = Platform()
        self.chat = SelloChat(api_key="sello_key", base_url="https://chat.test",
                              http_client=httpx.Client(transport=httpx.MockTransport(self.server.handle)))

    def test_an_answer_whole(self) -> None:
        self.server.on("POST", "/questions", {"body": FIXTURES["answer"].encode(), "headers": SSE})
        a = self.chat.ask("¿Por qué me rechazaron este e-CF?", jurisdiction="DO")
        self.assertEqual(a.text, FIXTURES["answer_text"])
        self.assertEqual(sorted(a.fragments), FIXTURES["answer_fragments"])
        self.assertIsNotNone(a.validation)
        self.assertIsNotNone(a.citations)
        r = self.server.received[0]
        self.assertEqual(r.headers["accept"], "text/event-stream")
        self.assertEqual(r.headers["authorization"], "Bearer sello_key")
        self.assertEqual(self.server.body(0), {"question": "¿Por qué me rechazaron este e-CF?", "jurisdiction": "DO"})

    def test_its_events_as_they_come(self) -> None:
        self.server.on("POST", "/questions", {"body": FIXTURES["answer"].encode(), "headers": SSE})
        types = [e.type for e in self.chat.stream("x")]
        self.assertEqual(types, ["question", "validation", "fragments", "token", "metrics", "citations", "done"])

    def test_an_answer_that_fails(self) -> None:
        self.server.on("POST", "/questions", {"body": FIXTURES["fail"].encode(), "headers": SSE})
        with self.assertRaises(ChatAnswerError) as e:
            self.chat.ask("x")
        self.assertEqual(str(e.exception), FIXTURES["fail_message"])

    def test_the_quota_retried_then_refused(self) -> None:
        self.server.on("POST", "/questions", QUOTA, {"body": FIXTURES["answer"].encode(), "headers": SSE})
        self.assertEqual(self.chat.ask("x").text, FIXTURES["answer_text"])
        self.server.on("POST", "/questions", QUOTA)
        with self.assertRaises(RateLimitError):
            self.chat.ask("x")

    def test_a_visitor_the_configuration_suggestions_and_a_rating(self) -> None:
        visitor = SelloChat(api_key="", base_url="https://chat.test",
                            http_client=httpx.Client(transport=httpx.MockTransport(self.server.handle)))
        self.server.on("GET", "/configuration", {"json": {"jurisdictions": []}})
        self.server.on("GET", "/documents/sv-mh%2Fx/suggestions", {"json": {"slug": "sv-mh/x", "title": "X", "questions": ["¿De qué trata?"]}})
        self.server.on("POST", "/ratings", {"status": 204})
        visitor.configuration()
        self.assertNotIn("authorization", self.server.received[0].headers)
        self.assertEqual(len(self.chat.suggestions("sv-mh/x")["questions"]), 1)
        self.chat.rate(id="Q1", question="x", helpful=True)
        self.assertEqual(self.server.body(-1), {"id": "Q1", "question": "x", "helpful": True})


class AsyncChatTest(unittest.IsolatedAsyncioTestCase):
    async def test_an_answer_and_a_failure(self) -> None:
        server = Platform()
        chat = AsyncSelloChat(base_url="https://chat.test", http_client=httpx.AsyncClient(transport=httpx.MockTransport(server.handle)))
        server.on("POST", "/questions", {"body": FIXTURES["answer"].encode(), "headers": SSE})
        self.assertEqual((await chat.ask("x")).text, FIXTURES["answer_text"])
        server.on("POST", "/questions", {"body": FIXTURES["fail"].encode(), "headers": SSE})
        with self.assertRaises(ChatAnswerError):
            await chat.ask("x")
        await chat.close()


if __name__ == "__main__":
    unittest.main()
