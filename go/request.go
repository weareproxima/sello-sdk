package sello

import (
	"bytes"
	"context"
	"crypto/rand"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"math"
	mrand "math/rand/v2"
	"mime"
	"net/http"
	"net/url"
	"strconv"
	"strings"
	"time"
)

// A request as the generated services describe it.
type spec struct {
	method string
	path   string
	query  url.Values
	body   any
	// It takes Idempotency-Key.
	idempotencyKey bool
	// It takes Prefer: wait.
	prefer bool
	accept string
	// Sending it again can't make a second thing.
	retrySafe bool
	// What to complete from the key's issuer before sending it.
	autofill string
}

const (
	autofillDocument = "document"
	autofillBatch    = "batch"
	maxRetryAfter    = 60 * time.Second
)

// do sends sp and decodes the answer into out: a pointer to its type, a
// *File, or nil for none.
func (c *Client) do(ctx context.Context, sp spec, out any, opts []Option) error {
	cfg := c.config(opts)
	if cfg.apiKey == "" {
		return errors.New("sello: no API key: pass WithAPIKey or set SELLO_API_KEY (sello_test_… or sello_prod_…)")
	}
	if err := c.complete(ctx, &sp, opts); err != nil {
		return err
	}

	u, err := url.Parse(cfg.baseURL + sp.path)
	if err != nil {
		return fmt.Errorf("sello: %w", err)
	}
	if len(sp.query) > 0 {
		u.RawQuery = sp.query.Encode()
	}
	var payload []byte
	if sp.body != nil {
		if payload, err = json.Marshal(sp.body); err != nil {
			return fmt.Errorf("sello: encoding the body of %s %s: %w", sp.method, sp.path, err)
		}
	}

	header := http.Header{}
	header.Set("Authorization", "Bearer "+cfg.apiKey)
	header.Set("Accept", "application/json")
	if sp.accept != "" {
		header.Set("Accept", sp.accept)
	}
	header.Set("User-Agent", "sello-sdk-go/"+Version)
	if payload != nil {
		header.Set("Content-Type", "application/json")
	}
	if sp.idempotencyKey {
		key := cfg.idempotencyKey
		if key == "" {
			key = newUUID()
		}
		header.Set("Idempotency-Key", key)
	}
	if sp.prefer && cfg.wait != nil {
		header.Set("Prefer", "wait="+strconv.Itoa(int(math.Round(max(cfg.wait.Seconds(), 0)))))
	}
	if cfg.flowID != "" {
		header.Set("X-Flow-ID", cfg.flowID)
	}
	for k, v := range cfg.headers {
		header[k] = v
	}

	for attempt := 0; ; attempt++ {
		res, err := c.send(ctx, cfg, sp.method, u, header, payload)
		if err != nil {
			if ctx.Err() == nil && sp.retrySafe && attempt < cfg.maxRetries {
				if err := sleep(ctx, backoff(attempt)); err != nil {
					return err
				}
				continue
			}
			return err
		}
		if res.StatusCode >= 200 && res.StatusCode < 300 {
			return decode(res, out)
		}
		apiErr := newError(res)
		if attempt < cfg.maxRetries && retryable(res.StatusCode, sp.retrySafe) {
			wait, ok := retryAfter(res.Header)
			if !ok {
				wait = backoff(attempt)
			}
			if wait <= maxRetryAfter {
				if err := sleep(ctx, wait); err != nil {
					return err
				}
				continue
			}
		}
		return apiErr
	}
}

func (c *Client) send(ctx context.Context, cfg *config, method string, u *url.URL, header http.Header, payload []byte) (*http.Response, error) {
	ctx, cancel := context.WithTimeout(ctx, cfg.timeout)
	var body io.Reader
	if payload != nil {
		body = bytes.NewReader(payload)
	}
	req, err := http.NewRequestWithContext(ctx, method, u.String(), body)
	if err != nil {
		cancel()
		return nil, fmt.Errorf("sello: %w", err)
	}
	req.Header = header.Clone()
	res, err := cfg.httpClient.Do(req)
	if err != nil {
		cancel()
		return nil, fmt.Errorf("sello: %s %s: %w", method, u.Path, err)
	}
	// The body is read before the attempt's context ends.
	data, err := io.ReadAll(res.Body)
	res.Body.Close()
	cancel()
	if err != nil {
		return nil, fmt.Errorf("sello: %s %s: %w", method, u.Path, err)
	}
	res.Body = io.NopCloser(bytes.NewReader(data))
	return res, nil
}

func decode(res *http.Response, out any) error {
	defer res.Body.Close()
	switch o := out.(type) {
	case nil:
		return nil
	case *File:
		data, err := io.ReadAll(res.Body)
		if err != nil {
			return fmt.Errorf("sello: %w", err)
		}
		*o = File{Data: data, ContentType: res.Header.Get("Content-Type"), Filename: filenameOf(res.Header.Get("Content-Disposition"))}
		return nil
	}
	if res.StatusCode == http.StatusNoContent {
		return nil
	}
	if err := json.NewDecoder(res.Body).Decode(out); err != nil {
		return fmt.Errorf("sello: decoding %s %s: %w", res.Request.Method, res.Request.URL.Path, err)
	}
	return nil
}

// complete fills what the SDK completes from the key's issuer.
func (c *Client) complete(ctx context.Context, sp *spec, opts []Option) error {
	switch b := sp.body.(type) {
	case *CreateDocument:
		if b.Country != "" && b.IssuerID != "" {
			return nil
		}
		issuer, err := c.selfIssuer(ctx, opts)
		if err != nil {
			return err
		}
		filled := *b
		if filled.Country == "" {
			filled.Country = issuer.Country
		}
		if filled.IssuerID == "" {
			filled.IssuerID = issuer.ID
		}
		sp.body = &filled
	case *CreateDocumentBatch:
		filled := *b
		filled.Documents = append([]BatchDocument(nil), b.Documents...)
		needs := filled.Country == ""
		for _, d := range filled.Documents {
			needs = needs || d.IssuerID == ""
		}
		var issuer *Issuer
		if needs {
			var err error
			if issuer, err = c.selfIssuer(ctx, opts); err != nil {
				return err
			}
			if filled.Country == "" {
				filled.Country = issuer.Country
			}
		}
		for i := range filled.Documents {
			if filled.Documents[i].IssuerID == "" && issuer != nil {
				filled.Documents[i].IssuerID = issuer.ID
			}
			if filled.Documents[i].IdempotencyKey == "" {
				filled.Documents[i].IdempotencyKey = newUUID()
			}
		}
		sp.body = &filled
	}
	return nil
}

// retryable: 429 always —nothing was done—, the rest only for what's safe to
// send again.
func retryable(status int, safe bool) bool {
	if status == http.StatusTooManyRequests {
		return true
	}
	return safe && (status == http.StatusRequestTimeout || status >= 500)
}

// backoff is 0.5 s, 1 s, 2 s… up to 8 s, with jitter.
func backoff(attempt int) time.Duration {
	base := min(500*time.Millisecond<<attempt, 8*time.Second)
	return time.Duration(float64(base) * (0.75 + mrand.Float64()*0.25))
}

// retryAfter is Retry-After: seconds, or an HTTP date.
func retryAfter(h http.Header) (time.Duration, bool) {
	v := strings.TrimSpace(h.Get("Retry-After"))
	if v == "" {
		return 0, false
	}
	if s, err := strconv.Atoi(v); err == nil {
		return time.Duration(max(s, 0)) * time.Second, true
	}
	if t, err := http.ParseTime(v); err == nil {
		return max(time.Until(t), 0), true
	}
	return 0, false
}

func sleep(ctx context.Context, d time.Duration) error {
	t := time.NewTimer(d)
	defer t.Stop()
	select {
	case <-ctx.Done():
		return ctx.Err()
	case <-t.C:
		return nil
	}
}

// newUUID is a random (version 4) UUID.
func newUUID() string {
	var b [16]byte
	if _, err := rand.Read(b[:]); err != nil {
		panic(err)
	}
	b[6] = b[6]&0x0f | 0x40
	b[8] = b[8]&0x3f | 0x80
	return fmt.Sprintf("%x-%x-%x-%x-%x", b[0:4], b[4:6], b[6:8], b[8:10], b[10:])
}

func filenameOf(disposition string) string {
	_, params, err := mime.ParseMediaType(disposition)
	if err != nil {
		return ""
	}
	return params["filename"]
}

// The query's members, as the generated services set them.

func setString[T ~string](q url.Values, name string, v T) {
	if v != "" {
		q.Set(name, string(v))
	}
}

func setStrings[T ~string](q url.Values, name string, vs []T, comma bool) {
	if len(vs) == 0 {
		return
	}
	ss := make([]string, len(vs))
	for i, v := range vs {
		ss[i] = string(v)
	}
	if comma {
		q.Set(name, strings.Join(ss, ","))
		return
	}
	q[name] = ss
}

func setInt(q url.Values, name string, v int) {
	if v != 0 {
		q.Set(name, strconv.Itoa(v))
	}
}

func setBool(q url.Values, name string, v *bool) {
	if v != nil {
		q.Set(name, strconv.FormatBool(*v))
	}
}

func setTime(q url.Values, name string, v *time.Time) {
	if v != nil {
		q.Set(name, v.UTC().Format(time.RFC3339Nano))
	}
}

// waitFor reads a document with get until it isn't QUEUED.
func (c *Client) waitFor(ctx context.Context, get func(context.Context) (*Document, error), opts []Option) (*Document, error) {
	if _, ok := ctx.Deadline(); !ok {
		var cancel context.CancelFunc
		ctx, cancel = context.WithTimeout(ctx, c.config(opts).waitTimeout)
		defer cancel()
	}
	interval := time.Second
	var last *Document
	for {
		doc, err := get(ctx)
		if err != nil {
			if last != nil && ctx.Err() != nil {
				return nil, &WaitTimeoutError{Document: last}
			}
			return nil, err
		}
		if doc.Status != DocumentStatusQueued {
			return doc, nil
		}
		last = doc
		if deadline, _ := ctx.Deadline(); time.Until(deadline) < interval {
			return nil, &WaitTimeoutError{Document: doc}
		}
		if err := sleep(ctx, interval); err != nil {
			return nil, &WaitTimeoutError{Document: doc}
		}
		interval = min(interval*3/2, 10*time.Second)
	}
}
