/**
 * A file the platform answered with: a document's PDF, its fiscal file, the
 * authority's answer, a received document's original.
 */
export class FileResponse {
	constructor(
		/** Its bytes, as they came. */
		readonly data: Uint8Array,
		/** Its media type: `application/pdf`, `application/json`, `application/xml`. */
		readonly contentType: string,
		/** The name the platform gives it (`Content-Disposition`), when it gives one. */
		readonly filename?: string
	) {}

	/** Its bytes as UTF-8 text: the JSON or the XML of a fiscal file. */
	text(): string {
		return new TextDecoder().decode(this.data)
	}

	/** Its JSON, for the files that are JSON. */
	json<T = unknown>(): T {
		return JSON.parse(this.text()) as T
	}
}

/** The file name a `Content-Disposition` header names, if any. */
export function filenameOf(disposition: string | null): string | undefined {
	if (!disposition) return undefined
	const star = /filename\*\s*=\s*UTF-8''([^;]+)/i.exec(disposition)
	if (star) {
		try {
			return decodeURIComponent(star[1]!.trim())
		} catch {
			// Falls back to the plain filename.
		}
	}
	const plain = /filename\s*=\s*("([^"]*)"|[^;]+)/i.exec(disposition)
	return plain ? (plain[2] ?? plain[1]!).trim() : undefined
}
