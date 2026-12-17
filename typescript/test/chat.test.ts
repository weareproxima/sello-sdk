import { afterEach, beforeEach, describe, expect, test } from 'bun:test'
import { ChatAnswerError, SelloChat } from '../src/chat/index.js'
import { RateLimitError } from '../src/index.js'
import fixtures from '../../testdata/chat.json' with { type: 'json' }
import { fakePlatform } from './server.js'

let server: ReturnType<typeof fakePlatform>
let chat: SelloChat
const sse = { 'Content-Type': 'text/event-stream' }

beforeEach(() => {
	server = fakePlatform()
	chat = new SelloChat({ apiKey: 'sello_key', baseURL: server.url })
})
afterEach(() => server.stop())

describe('Sello Chat', () => {
	test('an answer, whole', async () => {
		server.on('POST', '/questions', { body: fixtures.answer, headers: sse })
		const answer = await chat.ask({
			question: '¿Por qué me rechazaron este e-CF?',
			jurisdiction: 'DO',
		})
		expect(answer.text).toBe(fixtures.answer_text)
		expect(Object.keys(answer.fragments).sort()).toEqual(
			fixtures.answer_fragments
		)
		expect(answer.validation?.errors).toBeGreaterThan(0)
		expect(answer.citations).toBeDefined()
		expect(answer.metrics).toBeDefined()
		const r = server.received[0]!
		expect(r.headers.get('accept')).toBe('text/event-stream')
		expect(r.headers.get('authorization')).toBe('Bearer sello_key')
		expect(JSON.parse(r.body)).toEqual({
			question: '¿Por qué me rechazaron este e-CF?',
			jurisdiction: 'DO',
		})
	})

	test('its events, as they come', async () => {
		server.on('POST', '/questions', { body: fixtures.answer, headers: sse })
		const types: string[] = []
		for await (const e of chat.stream({ question: 'x' })) types.push(e.type)
		expect(types).toEqual([
			'question',
			'validation',
			'fragments',
			'token',
			'metrics',
			'citations',
			'done',
		])
	})

	test('an answer that fails', async () => {
		server.on('POST', '/questions', { body: fixtures.fail, headers: sse })
		const err = await chat.ask({ question: 'x' }).catch((e) => e)
		expect(err).toBeInstanceOf(ChatAnswerError)
		expect(err.message).toBe(fixtures.fail_message)
	})

	test('the quota, retried, and then refused', async () => {
		const quota = {
			status: 429,
			headers: { 'Retry-After': '0' },
			json: {
				type: 'https://sello.tax/problems/quota-exceeded',
				title: 'Too Many Requests',
				status: 429,
			},
		}
		server.on('POST', '/questions', quota, {
			body: fixtures.answer,
			headers: sse,
		})
		expect((await chat.ask({ question: 'x' })).text).toBe(fixtures.answer_text)
		server.on('POST', '/questions', quota)
		await expect(chat.ask({ question: 'x' })).rejects.toBeInstanceOf(
			RateLimitError
		)
	})

	test('the timeout bounds the wait for the answer, not its stream', async () => {
		const half = fixtures.answer.indexOf('event: token')
		server.on('POST', '/questions', {
			headers: sse,
			body: () =>
				new ReadableStream({
					async start(c) {
						const bytes = new TextEncoder()
						c.enqueue(bytes.encode(fixtures.answer.slice(0, half)))
						await Bun.sleep(300)
						c.enqueue(bytes.encode(fixtures.answer.slice(half)))
						c.close()
					},
				}),
		})
		const slow = new SelloChat({ baseURL: server.url, timeout: 100 })
		expect((await slow.ask({ question: 'x' })).text).toBe(fixtures.answer_text)
	})

	test('a visitor, the configuration, suggestions and a rating', async () => {
		const visitor = new SelloChat({ baseURL: server.url, apiKey: '' })
		server.on('GET', '/configuration', { json: { jurisdictions: [] } })
		server.on('GET', '/documents/sv-mh%2Fx/suggestions', {
			json: {
				slug: 'sv-mh/x',
				title: 'X',
				questions: ['¿De qué trata este documento?'],
			},
		})
		server.on('POST', '/ratings', { status: 204 })
		expect(await visitor.configuration()).toEqual({
			jurisdictions: [],
		} as never)
		expect(server.received[0]!.headers.get('authorization')).toBeNull()
		expect((await chat.suggestions('sv-mh/x')).questions).toHaveLength(1)
		await chat.rate({ id: 'Q1', question: 'x', helpful: true })
		expect(JSON.parse(server.received.at(-1)!.body)).toEqual({
			id: 'Q1',
			question: 'x',
			helpful: true,
		})
	})
})
