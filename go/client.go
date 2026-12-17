package sello

import (
	"context"
	"net/http"
	"os"
	"strings"
	"sync"
	"time"
)

// Version is this SDK's.
const Version = "0.1.0"

// DefaultBaseURL is the platform's.
const DefaultBaseURL = "https://api.sello.tax"

// Client calls the platform. Its fields are the platform's resources; it's
// safe to use from several goroutines.
type Client struct {
	resources
	opts []Option

	issuerMu sync.Mutex
	issuer   *Issuer
}

// NewClient is a client with opts, which every request takes before its
// own. Without WithAPIKey it reads SELLO_API_KEY, and without WithBaseURL,
// SELLO_BASE_URL or DefaultBaseURL.
func NewClient(opts ...Option) *Client {
	c := &Client{}
	if k := os.Getenv("SELLO_API_KEY"); k != "" {
		c.opts = append(c.opts, WithAPIKey(k))
	}
	if u := os.Getenv("SELLO_BASE_URL"); u != "" {
		c.opts = append(c.opts, WithBaseURL(u))
	}
	c.opts = append(c.opts, opts...)
	c.resources.init(c)
	return c
}

// Environment is the environment of the client's key, by its prefix:
// EnvironmentTest or EnvironmentProduction; empty for a key of another
// form.
func (c *Client) Environment() Environment {
	return EnvironmentOf(c.config(nil).apiKey)
}

// EnvironmentOf is the environment of an API key, by its prefix.
func EnvironmentOf(apiKey string) Environment {
	switch {
	case strings.HasPrefix(apiKey, "sello_test_"):
		return EnvironmentTest
	case strings.HasPrefix(apiKey, "sello_prod_"):
		return EnvironmentProduction
	}
	return ""
}

// An Option shapes the client, or one request.
type Option func(*config)

type config struct {
	apiKey         string
	baseURL        string
	httpClient     *http.Client
	timeout        time.Duration
	maxRetries     int
	headers        http.Header
	idempotencyKey string
	wait           *time.Duration
	flowID         string
	waitTimeout    time.Duration
}

func (c *Client) config(opts []Option) *config {
	cfg := &config{
		baseURL:     DefaultBaseURL,
		httpClient:  http.DefaultClient,
		timeout:     60 * time.Second,
		maxRetries:  2,
		headers:     http.Header{},
		waitTimeout: 60 * time.Second,
	}
	for _, o := range c.opts {
		o(cfg)
	}
	for _, o := range opts {
		o(cfg)
	}
	cfg.baseURL = strings.TrimRight(cfg.baseURL, "/")
	return cfg
}

// WithAPIKey is the platform's API key: sello_test_… or sello_prod_….
func WithAPIKey(key string) Option { return func(c *config) { c.apiKey = key } }

// WithBaseURL is the platform's URL: DefaultBaseURL by default.
func WithBaseURL(url string) Option { return func(c *config) { c.baseURL = url } }

// WithHTTPClient is the http.Client requests go through.
func WithHTTPClient(h *http.Client) Option { return func(c *config) { c.httpClient = h } }

// WithTimeout bounds each attempt of a request: 60 seconds by default.
func WithTimeout(d time.Duration) Option { return func(c *config) { c.timeout = d } }

// WithMaxRetries is how many times a failed request is tried again: 2 by
// default. A 429 always is; a 5xx and a lost connection, only where sending
// it again can't make a second thing.
func WithMaxRetries(n int) Option { return func(c *config) { c.maxRetries = n } }

// WithHeader adds a header to the requests.
func WithHeader(key, value string) Option {
	return func(c *config) { c.headers.Set(key, value) }
}

// WithIdempotencyKey is the request's Idempotency-Key, where the operation
// takes one: the same key and body again answer with what the first one
// made. The SDK makes one when it's left out, and sends the same one in its
// retries.
func WithIdempotencyKey(key string) Option { return func(c *config) { c.idempotencyKey = key } }

// WithWait is how long to wait for the tax authority's verdict before
// answering, from 0 to 10 seconds (Prefer: wait), where the operation
// takes it: the platform's 8 seconds by default.
func WithWait(d time.Duration) Option { return func(c *config) { c.wait = &d } }

// WithFlowID is the request's X-Flow-ID, to correlate it; the platform makes
// one otherwise.
func WithFlowID(id string) Option { return func(c *config) { c.flowID = id } }

// WithWaitTimeout bounds DocumentsService.WaitFor when its context has no
// deadline: 60 seconds by default.
func WithWaitTimeout(d time.Duration) Option { return func(c *config) { c.waitTimeout = d } }

// selfIssuer is the key's issuer (GET /issuers/self), asked for once.
func (c *Client) selfIssuer(ctx context.Context, opts []Option) (*Issuer, error) {
	c.issuerMu.Lock()
	defer c.issuerMu.Unlock()
	if c.issuer != nil {
		return c.issuer, nil
	}
	issuer, err := c.Organization.RetrieveIssuer(ctx, opts...)
	if err != nil {
		return nil, err
	}
	c.issuer = issuer
	return issuer, nil
}

// String is a pointer to v, for the optional members that take one.
func String(v string) *string { return &v }

// Int is a pointer to v.
func Int(v int) *int { return &v }

// Bool is a pointer to v.
func Bool(v bool) *bool { return &v }

// Time is a pointer to v.
func Time(v time.Time) *time.Time { return &v }
