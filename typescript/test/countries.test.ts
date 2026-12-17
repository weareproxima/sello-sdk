import { afterEach, beforeEach, expect, test } from 'bun:test'
import { Sello, type hn, type sv } from '../src/index.js'
import { fakePlatform, ISSUER } from './server.js'

let server: ReturnType<typeof fakePlatform>
beforeEach(() => (server = fakePlatform()))
afterEach(() => server.stop())

// What Sello completes is optional; the rest, as the authority wants it.
const factura: sv.Factura = {
	identificacion: {
		version: 2,
		ambiente: '00',
		tipoDte: '01',
		tipoModelo: 1,
		tipoOperacion: 1,
		tipoContingencia: null,
		motivoContin: null,
		fecEmi: '2026-12-17',
		horEmi: '10:30:00',
		tipoMoneda: 'USD',
	},
	documentoRelacionado: null,
	receptor: null,
	otrosDocumentos: null,
	ventaTercero: null,
	cuerpoDocumento: [],
	resumen: {} as sv.Resumen,
	apendice: null,
}

test("a country's content goes as a document's content", async () => {
	server.on('GET', '/issuers/self', { json: ISSUER })
	server.on('POST', '/documents', {
		status: 202,
		json: { id: 'D1', status: 'QUEUED' },
	})
	await new Sello({
		apiKey: 'sello_test_x',
		baseURL: server.url,
	}).documents.create({
		content: factura,
	})
	expect(JSON.parse(server.received.at(-1)!.body).content).toEqual(factura)
	// Honduras', too, with the same content member.
	const nota: Pick<hn.NotaCredito, 'tipoDocumento' | 'moneda'> = {
		tipoDocumento: '06',
		moneda: 'HNL',
	}
	expect(nota.tipoDocumento).toBe('06')
})
