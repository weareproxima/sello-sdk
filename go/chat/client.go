// Package chat is the client of Sello Chat (api.chat.sello.tax): answers
// about electronic invoicing, citing the official documentation.
//
//	client := chat.NewClient(chat.WithAPIKey(os.Getenv("SELLO_CHAT_API_KEY")))
//	answer, err := client.Ask(ctx, chat.Question{Question: "¿Cuándo vence un DTE en contingencia?", Jurisdiction: "SV"})
package chat

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"iter"
	"net/http"
	"net/url"
	"os"
	"strconv"
	"strings"
	"time"

	sello "github.com/weareproxima/sello-sdk/go"
)

// DefaultBaseURL is Sello Chat's.
const DefaultBaseURL = "https://api.chat.sello.tax"

// Client asks Sello Chat; it's safe to use from several goroutines.
type Client struct {
	apiKey     string
	baseURL    string
	http       *http.Client
	timeout    time.Duration
	maxRetries int
}

// An Option shapes the client.
type Option func(*Client)

// WithAPIKey is a personal API key of Sello Chat Pro or Equipo (sello_…).
// Without one —and without SELLO_CHAT_API_KEY— the requests are a
// visitor's, with a visitor's quota.
func WithAPIKey(key string) Option { return func(c *Client) { c.apiKey = key } }

// WithBaseURL is Sello Chat's URL: DefaultBaseURL by default.
func WithBaseURL(u string) Option { return func(c *Client) { c.baseURL = u } }

// WithHTTPClient is the http.Client requests go through.
func WithHTTPClient(h *http.Client) Option { return func(c *Client) { c.http = h } }

// WithTimeout bounds how long a request waits for its answer to start: 60
// seconds by default. A streamed answer then takes as long as it takes:
// the context bounds it.
func WithTimeout(d time.Duration) Option { return func(c *Client) { c.timeout = d } }

// WithMaxRetries is how many times a request refused for the quota (429) or
// unavailable (503) is tried again: 2 by default.
func WithMaxRetries(n int) Option { return func(c *Client) { c.maxRetries = n } }

// NewClient is a client with opts; without WithAPIKey it reads
// SELLO_CHAT_API_KEY, and without WithBaseURL, SELLO_CHAT_BASE_URL.
func NewClient(opts ...Option) *Client {
	c := &Client{apiKey: os.Getenv("SELLO_CHAT_API_KEY"), baseURL: DefaultBaseURL, http: http.DefaultClient, timeout: 60 * time.Second, maxRetries: 2}
	if u := os.Getenv("SELLO_CHAT_BASE_URL"); u != "" {
		c.baseURL = u
	}
	for _, o := range opts {
		o(c)
	}
	c.baseURL = strings.TrimRight(c.baseURL, "/")
	return c
}

// Event is one event of an answer, as the server streams it: Type says
// which member it fills.
type Event struct {
	// Type is question, validation, fragments, token, metrics, related,
	// citations or done; any other is the event's name, with Data.
	Type       string
	Question   *AskedQuestion
	Validation *Validation
	Fragments  map[string]Fragment
	// Text is a token's piece of the answer, in Markdown.
	Text      string
	Metrics   *Metrics
	Related   *Related
	Citations *Citations
	// Data is an event this version doesn't know, as it came.
	Data string
}

// Answer is a whole answer: what Ask collects of its events.
type Answer struct {
	// ID is the question's: what Rate takes.
	ID       string
	Question AskedQuestion
	// Text is the answer, in Markdown; it cites as [F3] or [V1], the keys of
	// Fragments.
	Text      string
	Fragments map[string]Fragment
	// Validation is only there when the question carried a document.
	Validation *Validation
	Metrics    *Metrics
	Related    *Related
	Citations  *Citations
}

// AnswerError is an answer that failed: Message is the server's sentence
// for the person, in Spanish.
type AnswerError struct{ Message string }

func (e *AnswerError) Error() string { return "sello chat: " + e.Message }

// Stream is the answer's events as the server streams them, until done; a
// fail event is an *AnswerError.
func (c *Client) Stream(ctx context.Context, q Question) iter.Seq2[Event, error] {
	return func(yield func(Event, error) bool) {
		res, err := c.send(ctx, http.MethodPost, "/questions", q, "text/event-stream")
		if err != nil {
			yield(Event{}, err)
			return
		}
		defer res.Body.Close()
		sc := bufio.NewScanner(res.Body)
		sc.Buffer(make([]byte, 64*1024), 16*1024*1024)
		name, data := "", []string(nil)
		dispatch := func() (Event, bool, error) {
			if name == "" && data == nil {
				return Event{}, false, nil
			}
			n, d := name, strings.Join(data, "\n")
			name, data = "", nil
			if n == "" {
				n = "message"
			}
			e := Event{Type: n}
			var err error
			switch n {
			case "question":
				e.Question = new(AskedQuestion)
				err = json.Unmarshal([]byte(d), e.Question)
			case "validation":
				e.Validation = new(Validation)
				err = json.Unmarshal([]byte(d), e.Validation)
			case "fragments":
				err = json.Unmarshal([]byte(d), &e.Fragments)
			case "metrics":
				e.Metrics = new(Metrics)
				err = json.Unmarshal([]byte(d), e.Metrics)
			case "related":
				e.Related = new(Related)
				err = json.Unmarshal([]byte(d), e.Related)
			case "citations":
				e.Citations = new(Citations)
				err = json.Unmarshal([]byte(d), e.Citations)
			case "token":
				e.Text = d
			case "done":
			case "fail":
				return Event{}, true, &AnswerError{Message: d}
			default:
				e.Data = d
			}
			if err != nil {
				return Event{}, true, fmt.Errorf("sello chat: the %s event: %w", n, err)
			}
			return e, true, nil
		}
		for sc.Scan() {
			line := sc.Text()
			switch {
			case line == "":
				e, ok, err := dispatch()
				if err != nil {
					yield(Event{}, err)
					return
				}
				if ok && (!yield(e, nil) || e.Type == "done") {
					return
				}
			case strings.HasPrefix(line, ":"):
			case strings.HasPrefix(line, "event:"):
				name = strings.TrimLeft(line[len("event:"):], " ")
			case strings.HasPrefix(line, "data:"):
				data = append(data, strings.TrimPrefix(line[len("data:"):], " "))
			}
		}
		if err := sc.Err(); err != nil {
			yield(Event{}, fmt.Errorf("sello chat: %w", err))
			return
		}
		if e, ok, err := dispatch(); err != nil {
			yield(Event{}, err)
		} else if ok {
			yield(e, nil)
		}
	}
}

// Ask is the whole answer to q, once it's done.
func (c *Client) Ask(ctx context.Context, q Question) (*Answer, error) {
	a := &Answer{Fragments: map[string]Fragment{}}
	var text strings.Builder
	seen := false
	for e, err := range c.Stream(ctx, q) {
		if err != nil {
			return nil, err
		}
		switch e.Type {
		case "question":
			a.Question, a.ID, seen = *e.Question, e.Question.ID, true
		case "token":
			text.WriteString(e.Text)
		case "fragments":
			for k, f := range e.Fragments {
				a.Fragments[k] = f
			}
		case "validation":
			a.Validation = e.Validation
		case "metrics":
			a.Metrics = e.Metrics
		case "related":
			a.Related = e.Related
		case "citations":
			a.Citations = e.Citations
		}
	}
	if !seen {
		return nil, errors.New("sello chat: the answer ended before its question")
	}
	a.Text = text.String()
	return a, nil
}

// Configuration is what the server answers about: the countries, their
// documentation, versions and example questions.
func (c *Client) Configuration(ctx context.Context) (*Configuration, error) {
	out := new(Configuration)
	return out, c.json(ctx, http.MethodGet, "/configuration", nil, out)
}

// Suggestions are questions a document of the documentation answers, for
// whoever names it (@slug) without asking anything.
func (c *Client) Suggestions(ctx context.Context, slug string) (*DocumentSuggestions, error) {
	out := new(DocumentSuggestions)
	return out, c.json(ctx, http.MethodGet, "/documents/"+url.PathEscape(slug)+"/suggestions", nil, out)
}

// Rate rates an answer: r.ID is the question's, as Ask returns it.
func (c *Client) Rate(ctx context.Context, r Rating) error {
	return c.json(ctx, http.MethodPost, "/ratings", r, nil)
}

func (c *Client) json(ctx context.Context, method, path string, body, out any) error {
	res, err := c.send(ctx, method, path, body, "application/json")
	if err != nil {
		return err
	}
	defer res.Body.Close()
	if out == nil || res.StatusCode == http.StatusNoContent {
		return nil
	}
	if err := json.NewDecoder(res.Body).Decode(out); err != nil {
		return fmt.Errorf("sello chat: decoding %s %s: %w", method, path, err)
	}
	return nil
}

// send makes the request, trying again a 429 or a 503 —nothing was answered
// nor charged— after Retry-After; the answer's body is the caller's.
func (c *Client) send(ctx context.Context, method, path string, body any, accept string) (*http.Response, error) {
	var payload []byte
	if body != nil {
		var err error
		if payload, err = json.Marshal(body); err != nil {
			return nil, fmt.Errorf("sello chat: %w", err)
		}
	}
	for attempt := 0; ; attempt++ {
		req, err := http.NewRequestWithContext(ctx, method, c.baseURL+path, bytes.NewReader(payload))
		if err != nil {
			return nil, fmt.Errorf("sello chat: %w", err)
		}
		req.Header.Set("Accept", accept)
		req.Header.Set("User-Agent", "sello-sdk-go/"+sello.Version)
		if c.apiKey != "" {
			req.Header.Set("Authorization", "Bearer "+c.apiKey)
		}
		if payload != nil {
			req.Header.Set("Content-Type", "application/json")
		}
		// The timeout bounds the wait for the answer to start, not the stream.
		ctxTimeout, cancel := context.WithCancel(ctx)
		timer := time.AfterFunc(c.timeout, cancel)
		res, err := c.http.Do(req.WithContext(ctxTimeout))
		timer.Stop()
		if err != nil {
			cancel()
			return nil, fmt.Errorf("sello chat: %s %s: %w", method, path, err)
		}
		res.Body = cancelOnClose{res.Body, cancel}
		if res.StatusCode >= 200 && res.StatusCode < 300 {
			return res, nil
		}
		data, _ := io.ReadAll(res.Body)
		res.Body.Close()
		if (res.StatusCode == http.StatusTooManyRequests || res.StatusCode == http.StatusServiceUnavailable) && attempt < c.maxRetries {
			wait := time.Duration(500<<attempt) * time.Millisecond
			if s, err := strconv.Atoi(strings.TrimSpace(res.Header.Get("Retry-After"))); err == nil {
				wait = time.Duration(s) * time.Second
			}
			if wait <= time.Minute {
				select {
				case <-ctx.Done():
					return nil, ctx.Err()
				case <-time.After(wait):
				}
				continue
			}
		}
		e := &sello.Error{StatusCode: res.StatusCode, Header: res.Header, FlowID: res.Header.Get("X-Flow-ID")}
		if json.Unmarshal(data, &e.Problem) != nil || e.Problem.Title == "" && e.Problem.Type == "" {
			e.Problem = sello.ProblemDetails{Type: "about:blank", Title: http.StatusText(res.StatusCode), Status: res.StatusCode}
		}
		if e.Problem.Type == "" {
			e.Problem.Type = "about:blank"
		}
		return nil, e
	}
}

// cancelOnClose ends the request's context once its body is read.
type cancelOnClose struct {
	io.ReadCloser
	cancel context.CancelFunc
}

func (c cancelOnClose) Close() error {
	err := c.ReadCloser.Close()
	c.cancel()
	return err
}
