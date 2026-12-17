package sello

import "iter"

// Page is one page of a list: its items and where the next one starts.
type Page[T any] struct {
	Items []T `json:"items"`
	// Next is the next page's cursor; empty on the last page.
	Next string `json:"next,omitempty"`
}

// HasNext says whether there's a page after this one.
func (p *Page[T]) HasNext() bool { return p.Next != "" }

// autoPage goes through every item of every page, asking for each page with
// the previous one's cursor.
func autoPage[T any](fetch func(cursor string) (*Page[T], error)) iter.Seq2[T, error] {
	return func(yield func(T, error) bool) {
		cursor := ""
		for {
			page, err := fetch(cursor)
			if err != nil {
				var zero T
				yield(zero, err)
				return
			}
			for _, item := range page.Items {
				if !yield(item, nil) {
					return
				}
			}
			if !page.HasNext() {
				return
			}
			cursor = page.Next
		}
	}
}
