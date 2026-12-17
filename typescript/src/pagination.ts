/** One page of a list: its items and where the next one starts. */
export class Page<T> implements AsyncIterable<T> {
	constructor(
		readonly items: T[],
		/** The next page's cursor; absent on the last page. */
		readonly next: string | undefined,
		private readonly fetchPage: (cursor: string) => Promise<Page<T>>
	) {}

	hasNextPage(): boolean {
		return !!this.next
	}

	/** The next page; throws on the last one (check `hasNextPage()`). */
	getNextPage(): Promise<Page<T>> {
		if (!this.next) throw new Error('this is the last page')
		return this.fetchPage(this.next)
	}

	/** Every item of this page and of the ones after it, asking for them as they're needed. */
	async *[Symbol.asyncIterator](): AsyncIterator<T> {
		let page: Page<T> = this
		for (;;) {
			yield* page.items
			if (!page.hasNextPage()) return
			page = await page.getNextPage()
		}
	}
}

/**
 * A list's first page, to `await`, or every item of the list, to go through
 * with `for await`.
 */
export class PagePromise<T> implements PromiseLike<Page<T>>, AsyncIterable<T> {
	private promise?: Promise<Page<T>>

	constructor(private readonly first: () => Promise<Page<T>>) {}

	private get page(): Promise<Page<T>> {
		return (this.promise ??= this.first())
	}

	then<A = Page<T>, B = never>(
		onfulfilled?: ((value: Page<T>) => A | PromiseLike<A>) | null,
		onrejected?: ((reason: unknown) => B | PromiseLike<B>) | null
	): Promise<A | B> {
		return this.page.then(onfulfilled, onrejected)
	}

	async *[Symbol.asyncIterator](): AsyncIterator<T> {
		yield* await this.page
	}
}
