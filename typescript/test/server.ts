// A stand-in for the platform: answers each request with what the test
// queued for it, and keeps what it received.
export interface Received {
	method: string
	path: string
	query: URLSearchParams
	headers: Headers
	body: string
}

export type Answer = {
	status?: number
	json?: unknown
	/** A function makes a fresh stream for each request: an answer that comes slowly. */
	body?: string | Uint8Array | (() => ReadableStream<Uint8Array>)
	headers?: Record<string, string>
}

export function fakePlatform() {
	const received: Received[] = []
	const routes: { method: string; path: string; answers: Answer[] }[] = []
	const server = Bun.serve({
		port: 0,
		async fetch(req) {
			const url = new URL(req.url)
			received.push({
				method: req.method,
				path: url.pathname,
				query: url.searchParams,
				headers: req.headers,
				body: await req.text(),
			})
			const route = routes.find(
				(r) => r.method === req.method && r.path === url.pathname
			)
			const answer =
				route && route.answers.length > 1
					? route.answers.shift()!
					: route?.answers[0]
			if (!answer)
				return Response.json(
					{ type: 'about:blank', title: 'Not Found', status: 404 },
					{ status: 404 }
				)
			const headers = new Headers(answer.headers)
			if (answer.json !== undefined) {
				const problem = (answer.status ?? 200) >= 400
				headers.set(
					'Content-Type',
					problem ? 'application/problem+json' : 'application/json'
				)
				return new Response(JSON.stringify(answer.json), {
					status: answer.status ?? 200,
					headers,
				})
			}
			const body =
				typeof answer.body === 'function' ? answer.body() : answer.body
			return new Response((body ?? null) as BodyInit | null, {
				status: answer.status ?? 200,
				headers,
			})
		},
	})
	return {
		url: `http://127.0.0.1:${server.port}`,
		received,
		/** Answers method path with answers, in order; the last one repeats. */
		on(method: string, path: string, ...answers: Answer[]) {
			// The latest answers for a route win.
			routes.unshift({ method, path, answers })
		},
		stop: () => server.stop(true),
	}
}

export const ISSUER = {
	id: '01M4ZPXYG01S1D9JQ8GS4GHR5R',
	country: 'SV',
	tax_id: '06140101001234',
	name: 'Ejemplo, S.A. de C.V.',
	establishments: [],
	credentials: {},
	state: 'TESTING',
	environments: [],
	logo_supported: true,
	created_at: '2026-12-01T00:00:00.000Z',
	modified_at: '2026-12-01T00:00:00.000Z',
}

export const doc = (status: string, id = '01M4ZPXYG0ZWK89QT1070320GF') => ({
	id,
	country: 'SV',
	environment: 'TEST',
	issuer_id: ISSUER.id,
	type: '01',
	status,
	identifiers: [],
	warnings: [],
	artifact_sha256: '35eb',
	created_at: '2026-12-17T15:04:05.000Z',
	modified_at: '2026-12-17T15:04:05.000Z',
})
