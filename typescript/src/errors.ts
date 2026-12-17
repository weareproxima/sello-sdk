import type { Document, ProblemDetails } from './generated/types.js'

/** Every error the SDK throws. */
export class SelloError extends Error {
	override name = 'SelloError'
}

/**
 * The platform answered with an error: its status and its problem
 * (RFC 9457), whose `type` says which one —compare it with `ProblemTypes`—
 * and whose `detail` is written for a person, in Spanish.
 */
export class APIError extends SelloError {
	override name = 'APIError'
	/** The HTTP status. */
	readonly status: number
	/** The problem's type: `about:blank`, or one of `ProblemTypes`. */
	readonly type: string
	readonly title: string
	readonly detail?: string
	/** The whole problem, with the members of its type (`findings`, `document_id`…). */
	readonly problem: ProblemDetails
	/** The request's `X-Flow-ID`: give it to Sello's support. */
	readonly flowId?: string
	readonly headers: Headers

	constructor(status: number, problem: ProblemDetails, headers: Headers) {
		super(
			`${status} ${problem.title}${problem.detail ? `: ${problem.detail}` : ''}`
		)
		this.status = status
		this.problem = problem
		this.type = problem.type
		this.title = problem.title
		this.detail = problem.detail
		this.headers = headers
		this.flowId = headers.get('x-flow-id') ?? undefined
	}

	/** Whether the problem is of `type`, one of `ProblemTypes`. */
	is(type: string): boolean {
		return this.type === type
	}

	static from(status: number, problem: ProblemDetails, headers: Headers) {
		const E =
			status === 400
				? BadRequestError
				: status === 401
					? AuthenticationError
					: status === 403
						? PermissionDeniedError
						: status === 404
							? NotFoundError
							: status === 409
								? ConflictError
								: status === 429
									? RateLimitError
									: status >= 500
										? InternalServerError
										: APIError
		return new E(status, problem, headers)
	}
}

/** `400`: the request can't be made as it is (`invalid-document`, with its `findings`…). */
export class BadRequestError extends APIError {
	override name = 'BadRequestError'
}
/** `401`: the API key is missing, malformed, unknown or revoked. */
export class AuthenticationError extends APIError {
	override name = 'AuthenticationError'
}
/** `403`: the key may not do this (its scopes, or an operation only a person may do). */
export class PermissionDeniedError extends APIError {
	override name = 'PermissionDeniedError'
}
/** `404`: it doesn't exist, or it's of the other environment. */
export class NotFoundError extends APIError {
	override name = 'NotFoundError'
}
/** `409`: permanent until something changes (`duplicate-document`, `issuer-not-ready`…). */
export class ConflictError extends APIError {
	override name = 'ConflictError'
}
/** `429`: past the key's requests per minute; the SDK already retried. */
export class RateLimitError extends APIError {
	override name = 'RateLimitError'
}
/** `5xx`: the platform couldn't now; the SDK already retried what's safe to. */
export class InternalServerError extends APIError {
	override name = 'InternalServerError'
}

/** The platform couldn't be reached, or the connection dropped. */
export class APIConnectionError extends SelloError {
	override name = 'APIConnectionError'
}

/** The request took longer than its `timeout`. */
export class APITimeoutError extends APIConnectionError {
	override name = 'APITimeoutError'
}

/** A webhook's signature doesn't verify: refuse the request. */
export class WebhookVerificationError extends SelloError {
	override name = 'WebhookVerificationError'
	constructor(
		message: string,
		/** `malformed`, `expired` or `mismatch`. */
		readonly reason: 'malformed' | 'expired' | 'mismatch'
	) {
		super(message)
	}
}

/** `documents.waitFor` ran out of time with the document still `QUEUED`. */
export class WaitTimeoutError extends SelloError {
	override name = 'WaitTimeoutError'
	constructor(
		/** The document as it was last read. */
		readonly document: Document
	) {
		super(`document ${document.id} is still ${document.status}`)
	}
}
