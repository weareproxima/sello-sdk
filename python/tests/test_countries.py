from __future__ import annotations

import unittest

import httpx

from sello_sdk import Sello, hn, sv

from .fake import ISSUER, KEY, Platform, doc


class CountriesTest(unittest.TestCase):
    def test_a_countrys_content_goes_as_a_documents_content(self) -> None:
        platform = Platform()
        sello = Sello(api_key=KEY, base_url="https://sello.test", http_client=httpx.Client(transport=httpx.MockTransport(platform.handle)))
        platform.on("GET", "/issuers/self", {"json": ISSUER})
        platform.on("POST", "/documents", {"status": 201, "json": doc("ACCEPTED")})
        # What Sello completes (the issuer, the identifiers) is left out.
        factura: sv.Factura = {
            "identificacion": {
                "version": 2,
                "ambiente": "00",
                "tipoDte": "01",
                "tipoModelo": 1,
                "tipoOperacion": 1,
                "tipoContingencia": None,
                "motivoContin": None,
                "fecEmi": "2026-12-17",
                "horEmi": "10:30:00",
                "tipoMoneda": "USD",
            },
            "documentoRelacionado": None,
            "receptor": None,
            "otrosDocumentos": None,
            "ventaTercero": None,
            "cuerpoDocumento": [],
            "resumen": {},  # type: ignore[typeddict-item]
            "apendice": None,
        }
        sello.documents.create(content=factura)
        self.assertEqual(platform.body(-1)["content"], factura)
        # A plain dict still goes, and Honduras' types are there too.
        sello.documents.create(content={"tipoDocumento": "01"})
        nota: hn.Content = {"tipoDocumento": "06"}  # type: ignore[assignment]
        self.assertEqual(nota["tipoDocumento"], "06")
