/** One event of a `text/event-stream`: its name and its data, as text. */
export interface SSEEvent {
	name: string
	data: string
}

/**
 * The events of a `text/event-stream` body, each whole: several `data:` lines
 * joined with newlines, comments (`: latido`) left out, characters cut between
 * two chunks put back together.
 */
export async function* readSSE(
	body: ReadableStream<Uint8Array>
): AsyncGenerator<SSEEvent> {
	const reader = body.getReader()
	const decoder = new TextDecoder()
	let pending = ''
	let name = ''
	let data: string[] = []
	try {
		for (;;) {
			const { value, done } = await reader.read()
			pending += done
				? decoder.decode()
				: decoder.decode(value, { stream: true })
			const lines = pending.split(/\r\n|\r|\n/)
			pending = done ? '' : (lines.pop() ?? '')
			for (const line of lines) {
				if (line === '') {
					if (name || data.length)
						yield { name: name || 'message', data: data.join('\n') }
					name = ''
					data = []
				} else if (line.startsWith(':')) continue
				else if (line.startsWith('event:')) name = line.slice(6).trimStart()
				else if (line.startsWith('data:'))
					data.push(line.slice(5).replace(/^ /, ''))
			}
			if (done) {
				if (name || data.length)
					yield { name: name || 'message', data: data.join('\n') }
				return
			}
		}
	} finally {
		reader.releaseLock()
	}
}
