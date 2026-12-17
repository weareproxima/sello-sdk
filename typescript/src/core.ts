import {
	APIConnectionError,
	APIError,
	APITimeoutError,
	SelloError,
	WaitTimeoutError,
} from './errors.js'
import { FileResponse, filenameOf } from './files.js'
import type {
	CreateDocument,
	CreateDocumentBatch,
	Document,
	Environment,
	Issuer,
	ProblemDetails,
} from './generated/types.js'
import { Page, PagePromise } from './pagination.js'
import { VERSION } from './version.js'

export const DEFAULT_BASE_URL = 'https://api.sello.tax'

export interface ClientOptions {
	/** The platform's API key (`sello_test_…` or `sello_prod_…`). Defaults to `SELLO_API_KEY`. */
	apiKey?: string
	/** Defaults to `SELLO_BASE_URL`, or `https://api.sello.tax`. */
	baseURL?: string
	/** How long a request may take, in milliseconds: 60 seconds by default. */
	timeout?: number
	/** How many times a failed request is tried again: 2 by default. */
	maxRetries?: number
	/** The `fetch` to use; the global one by default. */
	fetch?: typeof fetch
	/** Headers sent with every request. */
	defaultHeaders?: Record<string, string>
}

export interface RequestOptions {
	/** The request's `X-Flow-ID`, to correlate it; the platform makes one otherwise. */
	flowId?: string
	/** This request's timeout, in milliseconds. */
	timeout?: number
	/** This request's retries. */
	maxRetries?: number
	signal?: AbortSignal
	headers?: Record<string, string>
}

export interface IdempotencyOptions {
	/**
	 * The request's `Idempotency-Key`: the same key and body again answer
	 * with what the first one made. The SDK makes one when it's left out, and
	 * sends the same one in its retries.
	 */
	idempotencyKey?: string
}

export interface WaitOptions {
	/**
	 * How many seconds to wait for the tax authority's verdict before
	 * answering, from 0 to 10 (`Prefer: wait`): the platform's 8 by default.
	 */
	wait?: number
}

export interface WaitForOptions {
	/** How long to wait, in milliseconds: 60 seconds by default. */
	timeout?: number
	/** The first wait between readings, in milliseconds: 1 second by default; it grows up to 10. */
	interval?: number
	signal?: AbortSignal
}

/** A request as the generated resources describe it. */
export interface RequestSpec {
	method: 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE'
	path: string
	query?: Record<string, string | number | boolean | string[] | undefined>
	body?: unknown
	/** It takes `Idempotency-Key`. */
	idempotencyKey?: boolean
	/** It takes `Prefer: wait`. */
	prefer?: boolean
	accept?: string
	/** Sending it again can't make a second thing. */
	retrySafe: boolean
	response: 'json' | 'file' | 'none'
	/** What to complete from the key's issuer before sending it. */
	autofill?: 'document' | 'batch'
}

type Options = RequestOptions & IdempotencyOptions & WaitOptions

const MAX_RETRY_AFTER = 60_000

/** The environment a key is of, by its prefix. */
export function environmentOf(apiKey: string): Environment | undefined {
	if (apiKey.startsWith('sello_test_')) return 'TEST'
	if (apiKey.startsWith('sello_prod_')) return 'PRODUCTION'
	return undefined
}

const env = (name: string): string | undefined =>
	(globalThis as { process?: { env?: Record<string, string | undefined> } })
		.process?.env?.[name]

/** What every generated resource sends its requests through. */
export class Core {
	readonly apiKey: string
	readonly baseURL: string
	readonly environment?: Environment
	private readonly timeout: number
	private readonly maxRetries: number
	private readonly fetch: typeof fetch
	private readonly defaultHeaders: Record<string, string>
	private issuer?: Promise<Issuer>

	constructor(options: ClientOptions = {}) {
		const apiKey = options.apiKey ?? env('SELLO_API_KEY')
		if (!apiKey)
			throw new SelloError(
				'No API key: pass apiKey or set SELLO_API_KEY (sello_test_… or sello_prod_…).'
			)
		this.apiKey = apiKey
		this.environment = environmentOf(apiKey)
		this.baseURL = (
			options.baseURL ??
			env('SELLO_BASE_URL') ??
			DEFAULT_BASE_URL
		).replace(/\/+$/, '')
		this.timeout = options.timeout ?? 60_000
		this.maxRetries = options.maxRetries ?? 2
		const f = options.fetch ?? globalThis.fetch
		if (!f) throw new SelloError('No fetch: pass one in options.fetch.')
		this.fetch = f.bind(globalThis)
		this.defaultHeaders = options.defaultHeaders ?? {}
	}

	async request<T>(spec: RequestSpec, options: Options = {}): Promise<T> {
		let body = spec.body
		if (spec.autofill === 'document')
			body = await this.completeDocument(body as CreateDocument)
		if (spec.autofill === 'batch')
			body = await this.completeBatch(body as CreateDocumentBatch)

		const url = new URL(this.baseURL + spec.path)
		for (const [k, v] of Object.entries(spec.query ?? {})) {
			if (v === undefined) continue
			if (Array.isArray(v)) v.forEach((x) => url.searchParams.append(k, x))
			else url.searchParams.set(k, String(v))
		}

		const headers: Record<string, string> = {
			Authorization: `Bearer ${this.apiKey}`,
			Accept: spec.accept ?? 'application/json',
			'User-Agent': `sello-sdk-typescript/${VERSION}`,
			...this.defaultHeaders,
		}
		if (body !== undefined) headers['Content-Type'] = 'application/json'
		if (spec.idempotencyKey)
			headers['Idempotency-Key'] =
				options.idempotencyKey ?? globalThis.crypto.randomUUID()
		if (spec.prefer && options.wait !== undefined)
			headers['Prefer'] = `wait=${Math.max(0, Math.round(options.wait))}`
		if (options.flowId) headers['X-Flow-ID'] = options.flowId
		Object.assign(headers, options.headers)
		const payload = body === undefined ? undefined : JSON.stringify(body)

		const retries = options.maxRetries ?? this.maxRetries
		const timeout = options.timeout ?? this.timeout
		for (let attempt = 0; ; attempt++) {
			let res: Response
			try {
				res = await this.send(
					url,
					spec.method,
					headers,
					payload,
					timeout,
					options.signal
				)
			} catch (err) {
				if (options.signal?.aborted) throw err
				if (spec.retrySafe && attempt < retries) {
					await sleep(backoff(attempt), options.signal)
					continue
				}
				throw err
			}
			if (res.ok) return (await this.parse(spec, res)) as T

			const error = await this.error(res)
			if (attempt < retries && retryable(res.status, spec.retrySafe)) {
				const wait = retryAfter(res.headers) ?? backoff(attempt)
				if (wait <= MAX_RETRY_AFTER) {
					await sleep(wait, options.signal)
					continue
				}
			}
			throw error
		}
	}

	/** A list's pages, each asked for with the previous one's `next`. */
	page<T>(spec: RequestSpec, options: Options = {}): PagePromise<T> {
		const fetchPage = async (cursor?: string): Promise<Page<T>> => {
			const query = { ...spec.query, ...(cursor ? { cursor } : {}) }
			const r = await this.request<{ items: T[]; next?: string }>(
				{ ...spec, query },
				options
			)
			return new Page(r.items ?? [], r.next, fetchPage)
		}
		return new PagePromise(() => fetchPage())
	}

	/** Reads `get` until its document isn't `QUEUED`. */
	async waitFor(
		get: () => Promise<Document>,
		options: WaitForOptions = {}
	): Promise<Document> {
		const deadline = Date.now() + (options.timeout ?? 60_000)
		let interval = options.interval ?? 1_000
		for (;;) {
			const doc = await get()
			if (doc.status !== 'QUEUED') return doc
			if (Date.now() + interval > deadline) throw new WaitTimeoutError(doc)
			await sleep(interval, options.signal)
			interval = Math.min(interval * 1.5, 10_000)
		}
	}

	/** The key's issuer (`GET /issuers/self`), asked for once. */
	selfIssuer(): Promise<Issuer> {
		this.issuer ??= this.request<Issuer>({
			method: 'GET',
			path: '/issuers/self',
			retrySafe: true,
			response: 'json',
		}).catch((err) => {
			this.issuer = undefined
			throw err
		})
		return this.issuer
	}

	private async completeDocument(
		body: CreateDocument
	): Promise<CreateDocument> {
		if (body.country && body.issuer_id) return body
		const issuer = await this.selfIssuer()
		return {
			...body,
			country: body.country ?? issuer.country,
			issuer_id: body.issuer_id ?? issuer.id,
		}
	}

	private async completeBatch(
		body: CreateDocumentBatch
	): Promise<CreateDocumentBatch> {
		const needsIssuer =
			!body.country || body.documents.some((d) => !d.issuer_id)
		const issuer = needsIssuer ? await this.selfIssuer() : undefined
		return {
			...body,
			country: body.country ?? issuer?.country,
			documents: body.documents.map((d) => ({
				...d,
				issuer_id: d.issuer_id ?? issuer?.id,
				idempotency_key: d.idempotency_key ?? globalThis.crypto.randomUUID(),
			})),
		}
	}

	private async send(
		url: URL,
		method: string,
		headers: Record<string, string>,
		body: string | undefined,
		timeout: number,
		signal?: AbortSignal
	): Promise<Response> {
		const timer = AbortSignal.timeout(timeout)
		const combined = signal ? AbortSignal.any([signal, timer]) : timer
		try {
			return await this.fetch(url, { method, headers, body, signal: combined })
		} catch (err) {
			if (signal?.aborted) throw err
			if (timer.aborted)
				throw new APITimeoutError(`${method} ${url.pathname} timed out`, {
					cause: err,
				})
			throw new APIConnectionError(
				`${method} ${url.pathname}: ${(err as Error)?.message ?? err}`,
				{ cause: err }
			)
		}
	}

	private async parse(spec: RequestSpec, res: Response): Promise<unknown> {
		if (spec.response === 'none' || res.status === 204) {
			await res.body?.cancel()
			return undefined
		}
		if (spec.response === 'file')
			return new FileResponse(
				new Uint8Array(await res.arrayBuffer()),
				res.headers.get('content-type') ?? 'application/octet-stream',
				filenameOf(res.headers.get('content-disposition'))
			)
		return res.json()
	}

	private async error(res: Response): Promise<APIError> {
		const text = await res.text().catch(() => '')
		let problem: ProblemDetails
		try {
			problem = JSON.parse(text) as ProblemDetails
			if (typeof problem !== 'object' || problem === null) throw new Error()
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
		problem.title ??= res.statusText
		return APIError.from(res.status, problem, res.headers)
	}
}

/** `429` always —nothing was done—, the rest only for what's safe to send again. */
function retryable(status: number, safe: boolean): boolean {
	if (status === 429) return true
	return safe && (status === 408 || status >= 500)
}

/** 0.5 s, 1 s, 2 s… up to 8 s, with jitter. */
function backoff(attempt: number): number {
	const base = Math.min(500 * 2 ** attempt, 8_000)
	return base * (0.75 + Math.random() * 0.25)
}

/** `Retry-After`, in milliseconds: seconds, or an HTTP date. */
export function retryAfter(headers: Headers): number | undefined {
	const v = headers.get('retry-after')
	if (!v) return undefined
	if (/^\d+$/.test(v.trim())) return Number(v) * 1000
	const date = Date.parse(v)
	return Number.isNaN(date) ? undefined : Math.max(0, date - Date.now())
}

function sleep(ms: number, signal?: AbortSignal): Promise<void> {
	return new Promise((resolve, reject) => {
		if (signal?.aborted) return reject(signal.reason)
		const t = setTimeout(resolve, ms)
		signal?.addEventListener(
			'abort',
			() => {
				clearTimeout(t)
				reject(signal.reason)
			},
			{ once: true }
		)
	})
}
