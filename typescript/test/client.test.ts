import { afterEach, beforeEach, describe, expect, test } from 'bun:test'
import {
	AuthenticationError,
	BadRequestError,
	ConflictError,
	InternalServerError,
	ProblemTypes,
	RateLimitError,
	Sello,
	SelloError,
	WaitTimeoutError,
} from '../src/index.js'
import { ISSUER, doc, fakePlatform } from './server.js'

let platform: ReturnType<typeof fakePlatform>
let sello: Sello
const KEY = 'sello_test_0123456789abcdefghijklmnopqrstuvwxyzABCDEFG'
const UUID =
	/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/

beforeEach(() => {
	platform = fakePlatform()
	sello = new Sello({ apiKey: KEY, baseURL: platform.url })
})
afterEach(() => platform.stop())

describe('the client', () => {
	test('needs a key, and says its environment', () => {
		const before = process.env.SELLO_API_KEY
		delete process.env.SELLO_API_KEY
		expect(() => new Sello()).toThrow(SelloError)
		process.env.SELLO_API_KEY = before
		expect(sello.environment).toBe('TEST')
		expect(new Sello({ apiKey: 'sello_prod_x' }).environment).toBe('PRODUCTION')
	})

	test('sends the key and its own User-Agent', async () => {
		platform.on('GET', '/issuers/self', { json: ISSUER })
		await sello.organization.retrieveIssuer({ flowId: 'flow-1' })
		const r = platform.received[0]!
		expect(r.headers.get('authorization')).toBe(`Bearer ${KEY}`)
		expect(r.headers.get('user-agent')).toMatch(/^sello-sdk-typescript\//)
		expect(r.headers.get('x-flow-id')).toBe('flow-1')
	})
})

describe('emitting', () => {
	test("completes the country and the issuer from the key's issuer, once", async () => {
		platform.on('GET', '/issuers/self', { json: ISSUER })
		platform.on('POST', '/documents', { status: 201, json: doc('ACCEPTED') })
		await sello.documents.create({ content: { a: 1 } }, { wait: 5 })
		await sello.documents.create({ content: { a: 2 } })
		const posts = platform.received.filter((r) => r.method === 'POST')
		expect(
			platform.received.filter((r) => r.path === '/issuers/self')
		).toHaveLength(1)
		expect(JSON.parse(posts[0]!.body)).toEqual({
			content: { a: 1 },
			country: 'SV',
			issuer_id: ISSUER.id,
		})
		expect(posts[0]!.headers.get('prefer')).toBe('wait=5')
		expect(posts[1]!.headers.get('prefer')).toBeNull()
		expect(posts[0]!.headers.get('idempotency-key')).toMatch(UUID)
		expect(posts[0]!.headers.get('idempotency-key')).not.toBe(
			posts[1]!.headers.get('idempotency-key')
		)
	})

	test('sends what the caller says as it is', async () => {
		platform.on('POST', '/documents', { status: 201, json: doc('QUEUED') })
		await sello.documents.create(
			{ country: 'CR', issuer_id: 'X', content: {} },
			{ idempotencyKey: 'mine' }
		)
		expect(platform.received).toHaveLength(1)
		expect(platform.received[0]!.headers.get('idempotency-key')).toBe('mine')
	})

	test('retries a 503 with the same Idempotency-Key, after Retry-After', async () => {
		platform.on(
			'POST',
			'/documents',
			{
				status: 503,
				json: {
					type: 'about:blank',
					title: 'Service Unavailable',
					status: 503,
				},
				headers: { 'Retry-After': '0' },
			},
			{ status: 201, json: doc('ACCEPTED') }
		)
		const d = await sello.documents.create({
			country: 'SV',
			issuer_id: 'X',
			content: {},
		})
		expect(d.status).toBe('ACCEPTED')
		const [a, b] = platform.received
		expect(a!.headers.get('idempotency-key')).toBe(
			b!.headers.get('idempotency-key')
		)
	})

	test('completes a batch: country, issuer and a key per document', async () => {
		platform.on('GET', '/issuers/self', { json: ISSUER })
		platform.on('POST', '/document-batches', {
			status: 207,
			json: { id: 'B', items: [] },
		})
		await sello.documentBatches.create({
			documents: [{ content: {} }, { content: {}, idempotency_key: 'k2' }],
		})
		const sent = JSON.parse(platform.received.at(-1)!.body)
		expect(sent.country).toBe('SV')
		expect(sent.documents[0].issuer_id).toBe(ISSUER.id)
		expect(sent.documents[0].idempotency_key).toMatch(UUID)
		expect(sent.documents[1].idempotency_key).toBe('k2')
	})

	test('waits for the verdict', async () => {
		platform.on(
			'GET',
			'/documents/D',
			{ json: doc('QUEUED', 'D') },
			{ json: doc('ACCEPTED', 'D') }
		)
		const d = await sello.documents.waitFor('D', { interval: 1 })
		expect(d.status).toBe('ACCEPTED')
		platform.on('GET', '/documents/Q', { json: doc('QUEUED', 'Q') })
		await expect(
			sello.documents.waitFor('Q', { interval: 5, timeout: 20 })
		).rejects.toBeInstanceOf(WaitTimeoutError)
	})
})

describe('errors', () => {
	test('a problem, with its type and members', async () => {
		platform.on('POST', '/documents', {
			status: 400,
			headers: { 'X-Flow-ID': 'flow-9' },
			json: {
				type: ProblemTypes.InvalidDocument,
				title: 'Bad Request',
				status: 400,
				detail: 'El documento tiene errores.',
				findings: [
					{
						field: 'resumen',
						severity: 'ERROR',
						message: 'Falta.',
						source: 'SCHEMA',
					},
				],
			},
		})
		const err = await sello.documents
			.create({ country: 'SV', issuer_id: 'X', content: {} })
			.catch((e) => e)
		expect(err).toBeInstanceOf(BadRequestError)
		expect(err.is(ProblemTypes.InvalidDocument)).toBe(true)
		expect(err.problem.findings[0].field).toBe('resumen')
		expect(err.flowId).toBe('flow-9')
		expect(err.detail).toBe('El documento tiene errores.')
		expect(platform.received).toHaveLength(1)
	})

	test('a 409 is never retried; a 401 neither', async () => {
		platform.on('POST', '/documents/D/cancellations', {
			status: 409,
			json: {
				type: 'https://sello.tax/problems/document-not-cancellable',
				title: 'Conflict',
				status: 409,
			},
		})
		await expect(
			sello.documents.cancel('D', { reason: 'x' })
		).rejects.toBeInstanceOf(ConflictError)
		platform.on('GET', '/issuers', {
			status: 401,
			json: { type: 'about:blank', title: 'Unauthorized', status: 401 },
		})
		await expect(Promise.resolve(sello.issuers.list())).rejects.toBeInstanceOf(
			AuthenticationError
		)
	})

	test("a 500 isn't retried where sending again could make a second thing", async () => {
		const fail = {
			status: 500,
			json: {
				type: 'about:blank',
				title: 'Internal Server Error',
				status: 500,
			},
		}
		platform.on('POST', '/integrations', fail)
		await expect(
			sello.integrations.create({ type: 'WEBHOOK' })
		).rejects.toBeInstanceOf(InternalServerError)
		expect(platform.received).toHaveLength(1)
		platform.on('GET', '/integrations/I', fail)
		await expect(
			sello.integrations.retrieve('I', { maxRetries: 1 })
		).rejects.toBeInstanceOf(InternalServerError)
		expect(platform.received).toHaveLength(3)
	})

	test('a 429 is retried, and gives up when Retry-After is too long', async () => {
		platform.on('POST', '/integrations', {
			status: 429,
			headers: { 'Retry-After': '3600' },
			json: { type: 'about:blank', title: 'Too Many Requests', status: 429 },
		})
		await expect(
			sello.integrations.create({ type: 'WEBHOOK' })
		).rejects.toBeInstanceOf(RateLimitError)
		expect(platform.received).toHaveLength(1)
	})

	test("an answer that isn't a problem", async () => {
		platform.on('GET', '/issuers/self', {
			status: 502,
			body: '<html>bad gateway</html>',
		})
		const err = await sello.organization
			.retrieveIssuer({ maxRetries: 0 })
			.catch((e) => e)
		expect(err).toBeInstanceOf(InternalServerError)
		expect(err.status).toBe(502)
		expect(err.type).toBe('about:blank')
	})
})

describe('lists and files', () => {
	test('goes through every page', async () => {
		platform.on(
			'GET',
			'/documents',
			{
				json: {
					items: [doc('ACCEPTED', 'A'), doc('ACCEPTED', 'B')],
					next: 'c2',
				},
			},
			{ json: { items: [doc('REJECTED', 'C')] } }
		)
		const ids: string[] = []
		for await (const d of sello.documents.list({
			status: ['ACCEPTED', 'REJECTED'],
			limit: 2,
		}))
			ids.push(d.id)
		expect(ids).toEqual(['A', 'B', 'C'])
		const [first, second] = platform.received
		expect(first!.query.get('status')).toBe('ACCEPTED,REJECTED')
		expect(first!.query.get('cursor')).toBeNull()
		expect(second!.query.get('cursor')).toBe('c2')
		expect(second!.query.get('limit')).toBe('2')
	})

	test('a page, awaited', async () => {
		platform.on('GET', '/issuers', { json: { items: [ISSUER], next: 'n' } })
		const page = await sello.issuers.list()
		expect(page.items).toHaveLength(1)
		expect(page.hasNextPage()).toBe(true)
	})

	test("a document's PDF", async () => {
		platform.on('GET', '/documents/D', {
			body: new Uint8Array([37, 80, 68, 70]),
			headers: {
				'Content-Type': 'application/pdf',
				'Content-Disposition': 'attachment; filename="DTE-01.pdf"',
			},
		})
		const file = await sello.documents.retrievePdf('D')
		expect(platform.received[0]!.headers.get('accept')).toBe('application/pdf')
		expect(file.contentType).toBe('application/pdf')
		expect(file.filename).toBe('DTE-01.pdf')
		expect(file.text()).toBe('%PDF')
	})

	test('a fiscal file, and a path that needs escaping', async () => {
		platform.on('GET', '/documents/a%2Fb/fiscal-file', {
			json: { firmaElectronica: 'x' },
		})
		const file = await sello.documents.retrieveFiscalFile('a/b')
		expect(file.json()).toEqual({ firmaElectronica: 'x' })
	})

	test('a delete answers nothing', async () => {
		platform.on('DELETE', '/integrations/I', { status: 204 })
		expect(await sello.integrations.delete('I')).toBeUndefined()
	})
})
