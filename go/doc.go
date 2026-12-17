// Package sello is the client of Sello's e-invoicing platform
// (api.sello.tax): it emits, reads, corrects, cancels and annuls electronic
// tax documents with an API key of one organization and one environment.
//
//	client := sello.NewClient(sello.WithAPIKey(os.Getenv("SELLO_API_KEY")))
//	doc, err := client.Documents.Create(ctx, sello.CreateDocument{Content: dte})
//
// Every operation takes Options after its arguments, the same ones
// NewClient takes: WithIdempotencyKey, WithWait, WithFlowID… An error the
// platform answers is an *Error, whose Problem says which one (compare its
// Type with the Problem… constants).
package sello
