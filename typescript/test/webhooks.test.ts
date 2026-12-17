import { describe, expect, test } from 'bun:test'
import {
	WebhookVerificationError,
	isDocumentWebhookEvent,
	verifyWebhook,
} from '../src/index.js'
import vectors from '../../testdata/webhooks.json' with { type: 'json' }

describe("the notifier's signatures", () => {
	for (const v of vectors.vectors) {
		test(v.name, async () => {
			const verify = () =>
				verifyWebhook(v.body, v.header, v.secrets, {
					now: new Date(v.now * 1000),
					tolerance: v.tolerance,
				})
			if (!v.error) {
				const event = await verify()
				expect(event.metadata.event_type).toBe(
					'sello-platform.document-accepted'
				)
				expect(isDocumentWebhookEvent(event)).toBe(true)
				return
			}
			const err = await verify().catch((e) => e)
			expect(err).toBeInstanceOf(WebhookVerificationError)
			expect(err.reason).toBe(v.error)
		})
	}

	test('the bytes of the body, as they came', async () => {
		const v = vectors.vectors[0]!
		const event = await verifyWebhook(
			new TextEncoder().encode(v.body),
			v.header,
			v.secrets[0]!,
			{ now: new Date(v.now * 1000) }
		)
		expect(event.data.id).toBe('01M4ZPXYG0ZWK89QT1070320GF')
	})
})
