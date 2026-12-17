import { retryAfter } from '../core.js'
import {
	APIConnectionError,
	APIError,
	APITimeoutError,
	SelloError,
} from '../errors.js'
import type { ProblemDetails } from '../generated/types.js'
import { readSSE } from '../sse.js'
import { VERSION } from '../version.js'
import type {
	AskedQuestion,
	Citations,
	Configuration,
	DocumentSuggestions,
	Fragment,
	Metrics,
	Question,
	Rating,
	Related,
	Validation,
} from './types.js'

export type * from './types.js'

export const DEFAULT_CHAT_BASE_URL = 'https://api.chat.sello.tax'

export interface ChatClientOptions {
	/**
	 * A personal API key of Sello Chat Pro or Equipo (`sello_…`); defaults to
	 * `SELLO_CHAT_API_KEY`. Without one, the requests are a visitor's, with a
	 * visitor's quota.
	 */
	apiKey?: string
	/** Defaults to `SELLO_CHAT_BASE_URL`, or `https://api.chat.sello.tax`. */
	baseURL?: string
	/** How long a request may take until its answer starts, in milliseconds: 60 seconds by default. */
	timeout?: number
	/** How many times a request refused for the quota (429) or unavailable (503) is tried again: 2 by default. */
	maxRetries?: number
	fetch?: typeof fetch
}

/** One event of an answer, as the server streams it. */
export type ChatEvent =
	| { type: 'question'; data: AskedQuestion }
	| { type: 'validation'; data: Validation }
	| { type: 'fragments'; data: Record<string, Fragment> }
	| { type: 'token'; text: string }
	| { type: 'metrics'; data: Metrics }
	| { type: 'related'; data: Related }
	| { type: 'citations'; data: Citations }
	| { type: 'done' }
	/** An event this version doesn't know: a client takes it as it comes, or ignores it. */
	| { type: 'unknown'; name: string; data: string }

/** A whole answer: what `ask` collects of its events. */
export interface Answer {
	/** The question's id: what `rate` takes. */
	id: string
	question: AskedQuestion
	/** The answer, in Markdown; it cites as `[F3]` or `[V1]`, the keys of `fragments`. */
	text: string
	fragments: Record<string, Fragment>
	/** Only when the question carried a document (a DTE in JSON, another country's in XML). */
	validation?: Validation
	metrics?: Metrics
	/** Questions the documentation answers, to ask next. */
	related?: Related
	/** The verifier's verdict on each cited claim. */
	citations?: Citations
}

/**
 * The answer failed: `message` is the server's sentence for the person, in
 * Spanish (the technical error stays in its log).
 */
export class ChatAnswerError extends SelloError {
	override name = 'ChatAnswerError'
}

const env = (name: string): string | undefined =>
	(globalThis as { process?: { env?: Record<string, string | undefined> } })
		.process?.env?.[name]

/**
 * The client of Sello Chat (`api.chat.sello.tax`): answers about electronic
 * invoicing, citing the official documentation.
 *
 * ```ts
 * const chat = new SelloChat({ apiKey: process.env.SELLO_CHAT_API_KEY })
 * const answer = await chat.ask({ question: '¿Cuándo vence un DTE en contingencia?', jurisdiction: 'SV' })
 * ```
 */
export class SelloChat {
	readonly baseURL: string
	private readonly apiKey?: string
	private readonly timeout: number
	private readonly maxRetries: number
	private readonly fetch: typeof fetch

	constructor(options: ChatClientOptions = {}) {
		this.apiKey = options.apiKey ?? env('SELLO_CHAT_API_KEY')
		this.baseURL = (
			options.baseURL ??
			env('SELLO_CHAT_BASE_URL') ??
			DEFAULT_CHAT_BASE_URL
		).replace(/\/+$/, '')
		this.timeout = options.timeout ?? 60_000
		this.maxRetries = options.maxRetries ?? 2
		const f = options.fetch ?? globalThis.fetch
		if (!f) throw new SelloError('No fetch: pass one in options.fetch.')
		this.fetch = f.bind(globalThis)
	}

	/**
	 * The answer's events as the server streams them: the question, the
	 * fragments it read, each piece of the text, the metrics… until `done`.
	 * A `fail` event throws `ChatAnswerError`.
	 */
	async *stream(
		question: Question,
		options: { signal?: AbortSignal } = {}
	): AsyncGenerator<ChatEvent> {
		const res = await this.send(
			'POST',
			'/questions',
			question,
			'text/event-stream',
			options.signal
		)
		if (!res.body)
			throw new APIConnectionError('the answer came without a body')
		for await (const e of readSSE(res.body)) {
			switch (e.name) {
				case 'question':
				case 'validation':
				case 'fragments':
				case 'metrics':
				case 'related':
				case 'citations':
					yield { type: e.name, data: JSON.parse(e.data) } as ChatEvent
					break
				case 'token':
					yield { type: 'token', text: e.data }
					break
				case 'done':
					yield { type: 'done' }
					return
				case 'fail':
					throw new ChatAnswerError(e.data)
				default:
					yield { type: 'unknown', name: e.name, data: e.data }
			}
		}
	}

	/** The whole answer to `question`, once it's done. */
	async ask(
		question: Question,
		options: { signal?: AbortSignal } = {}
	): Promise<Answer> {
		const answer: Partial<Answer> & { fragments: Record<string, Fragment> } = {
			text: '',
			fragments: {},
		}
		for await (const e of this.stream(question, options)) {
			switch (e.type) {
				case 'question':
					answer.question = e.data
					answer.id = e.data.id
					break
				case 'token':
					answer.text += e.text
					break
				case 'fragments':
					Object.assign(answer.fragments, e.data)
					break
				case 'validation':
				case 'metrics':
				case 'related':
				case 'citations':
					answer[e.type] = e.data as never
					break
			}
		}
		if (!answer.question)
			throw new APIConnectionError('the answer ended before its question')
		return answer as Answer
	}

	/** The countries, their documentation, versions and example questions the server answers about. */
	async configuration(): Promise<Configuration> {
		return (
			await this.send('GET', '/configuration')
		).json() as Promise<Configuration>
	}

	/** Questions a document of the documentation answers, for whoever names it (`@slug`) without asking anything. */
	async suggestions(slug: string): Promise<DocumentSuggestions> {
		return (
			await this.send(
				'GET',
				`/documents/${encodeURIComponent(slug)}/suggestions`
			)
		).json() as Promise<DocumentSuggestions>
	}

	/** Rates an answer: `id` is the question's, as `ask` returns it. */
	async rate(rating: Rating): Promise<void> {
		const res = await this.send('POST', '/ratings', rating)
		await res.body?.cancel()
	}

	private async send(
		method: string,
		path: string,
		body?: unknown,
		accept = 'application/json',
		signal?: AbortSignal
	): Promise<Response> {
		const headers: Record<string, string> = {
			Accept: accept,
			'User-Agent': `sello-sdk-typescript/${VERSION}`,
		}
		if (this.apiKey) headers.Authorization = `Bearer ${this.apiKey}`
		if (body !== undefined) headers['Content-Type'] = 'application/json'
		const payload = body === undefined ? undefined : JSON.stringify(body)
		for (let attempt = 0; ; attempt++) {
			// The timeout bounds only the wait for the answer to start: the
			// fetch's signal also governs its body, an answer's whole stream.
			const timer = new AbortController()
			const timeout = setTimeout(() => timer.abort(), this.timeout)
			let res: Response
			try {
				res = await this.fetch(this.baseURL + path, {
					method,
					headers,
					body: payload,
					signal: signal
						? AbortSignal.any([signal, timer.signal])
						: timer.signal,
				})
			} catch (err) {
				if (signal?.aborted) throw err
				if (timer.signal.aborted)
					throw new APITimeoutError(`${method} ${path} timed out`, {
						cause: err,
					})
				throw new APIConnectionError(
					`${method} ${path}: ${(err as Error)?.message ?? err}`,
					{ cause: err }
				)
			} finally {
				clearTimeout(timeout)
			}
			if (res.ok) return res
			// Nothing was answered nor charged: the quota, or the server unavailable.
			const wait = retryAfter(res.headers) ?? 500 * 2 ** attempt
			if (
				(res.status === 429 || res.status === 503) &&
				attempt < this.maxRetries &&
				wait <= 60_000
			) {
				await res.body?.cancel()
				await new Promise((r) => setTimeout(r, wait))
				continue
			}
			const text = await res.text().catch(() => '')
			let problem: ProblemDetails
			try {
				problem = JSON.parse(text) as ProblemDetails
			} catch {
				problem = {
					type: 'about:blank',
					title: res.statusText || `HTTP ${res.status}`,
					status: res.status,
					...(text ? { detail: text.slice(0, 500) } : {}),
				}
			}
			problem.type ??= 'about:blank'
			problem.status ??= res.status
			throw APIError.from(res.status, problem, res.headers)
		}
	}
}
