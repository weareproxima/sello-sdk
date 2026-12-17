export { Sello } from './client.js'
export {
	DEFAULT_BASE_URL,
	environmentOf,
	type ClientOptions,
	type IdempotencyOptions,
	type RequestOptions,
	type WaitForOptions,
	type WaitOptions,
} from './core.js'
export * from './errors.js'
export { FileResponse } from './files.js'
export { Page, PagePromise } from './pagination.js'
export { VERSION } from './version.js'
export {
	WebhookHeaders,
	verifyWebhook,
	type VerifyOptions,
} from './webhooks.js'
export * from './generated/types.js'
export type * from './generated/resources.js'
/** The content of El Salvador's documents: `sv.Factura`, `sv.CreditoFiscal`… */
export type * as sv from './generated/countries/sv.js'
/** The content of Honduras' documents: `hn.Factura`, `hn.NotaCredito`… */
export type * as hn from './generated/countries/hn.js'
