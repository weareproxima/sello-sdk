import { Core, type ClientOptions } from './core.js'
import type { Environment } from './generated/types.js'
import { Resources } from './generated/resources.js'
import { verifyWebhook, type VerifyOptions } from './webhooks.js'

/**
 * The client of Sello's e-invoicing platform (`api.sello.tax`), with an API
 * key of one organization and one environment.
 *
 * ```ts
 * const sello = new Sello({ apiKey: process.env.SELLO_API_KEY })
 * const doc = await sello.documents.create({ content: dte })
 * ```
 */
export class Sello extends Resources {
	/** The key's environment, by its prefix: `TEST` or `PRODUCTION`. */
	readonly environment?: Environment
	readonly webhooks = {
		/** See `verifyWebhook`. */
		verify: (
			payload: string | Uint8Array | ArrayBuffer,
			signature: string | null | undefined,
			secrets: string | string[],
			options?: VerifyOptions
		) => verifyWebhook(payload, signature, secrets, options),
	}

	constructor(options: ClientOptions = {}) {
		const core = new Core(options)
		super(core)
		this.environment = core.environment
	}
}
