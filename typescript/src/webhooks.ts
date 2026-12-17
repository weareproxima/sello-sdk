import { WebhookVerificationError } from './errors.js'
import type { WebhookEvent } from './generated/types.js'

/** The headers of every webhook request. */
export const WebhookHeaders = {
	/** `t=<unix>,v1=<hex>`: what `verifyWebhook` checks. */
	Signature: 'Sello-Signature',
	/** The event's `metadata.eid`: the same in every retry; deduplicate by it. */
	EventId: 'Sello-Event-Id',
	EventType: 'Sello-Event-Type',
	DeliveryId: 'Sello-Delivery-Id',
} as const

export interface VerifyOptions {
	/** How far, either way, the signature's time may be from now, in seconds: 300 by default. */
	tolerance?: number
	/** Now, for tests. */
	now?: Date
}

/**
 * The event of a webhook request, once its `Sello-Signature` verifies with
 * one of `secrets`: the HMAC-SHA256 of `<t>.<raw body>`, keyed by the
 * webhook's secret, with `t` within `tolerance` of now. Pass the body as it
 * came —parsed and serialized again it won't verify—, and every secret that
 * may sign it (for 24 hours after a rotation, both). Throws
 * `WebhookVerificationError` otherwise. Deduplicate by `metadata.eid`.
 */
export async function verifyWebhook(
	payload: string | Uint8Array | ArrayBuffer,
	signature: string | null | undefined,
	secrets: string | string[],
	options: VerifyOptions = {}
): Promise<WebhookEvent> {
	const body =
		typeof payload === 'string'
			? new TextEncoder().encode(payload)
			: payload instanceof Uint8Array
				? payload
				: new Uint8Array(payload)
	if (!signature)
		throw new WebhookVerificationError('no Sello-Signature header', 'malformed')

	let t: string | undefined
	const sigs: string[] = []
	for (const part of signature.split(',')) {
		const i = part.indexOf('=')
		if (i < 0)
			throw new WebhookVerificationError(
				"the signature isn't t=<unix>,v1=<hex>",
				'malformed'
			)
		const k = part.slice(0, i).trim()
		const v = part.slice(i + 1).trim()
		if (k === 't') t = v
		else if (k === 'v1') sigs.push(v)
	}
	if (!t || !/^-?\d+$/.test(t) || sigs.length === 0)
		throw new WebhookVerificationError(
			"the signature isn't t=<unix>,v1=<hex>",
			'malformed'
		)

	const tolerance = options.tolerance ?? 300
	const now = Math.floor((options.now ?? new Date()).getTime() / 1000)
	if (Math.abs(now - Number(t)) > tolerance)
		throw new WebhookVerificationError(
			"the signature's time is outside the tolerance",
			'expired'
		)

	const signed = new Uint8Array(t.length + 1 + body.length)
	signed.set(new TextEncoder().encode(t + '.'))
	signed.set(body, t.length + 1)
	for (const secret of Array.isArray(secrets) ? secrets : [secrets]) {
		const want = await hmacHex(secret, signed)
		if (sigs.some((s) => equal(s, want)))
			return JSON.parse(new TextDecoder().decode(body)) as WebhookEvent
	}
	throw new WebhookVerificationError(
		'no v1 signature matches the secret',
		'mismatch'
	)
}

async function hmacHex(secret: string, data: Uint8Array): Promise<string> {
	const key = await globalThis.crypto.subtle.importKey(
		'raw',
		new TextEncoder().encode(secret),
		{ name: 'HMAC', hash: 'SHA-256' },
		false,
		['sign']
	)
	const mac = new Uint8Array(
		await globalThis.crypto.subtle.sign('HMAC', key, data as BufferSource)
	)
	return Array.from(mac, (b) => b.toString(16).padStart(2, '0')).join('')
}

/** Compares in constant time for strings of the same length. */
function equal(a: string, b: string): boolean {
	if (a.length !== b.length) return false
	let diff = 0
	for (let i = 0; i < a.length; i++) diff |= a.charCodeAt(i) ^ b.charCodeAt(i)
	return diff === 0
}
