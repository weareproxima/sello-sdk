package sello

import (
	"context"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"net/http/httptest"
	"regexp"
	"strings"
	"sync"
	"testing"
	"time"
)

const testKey = "sello_test_0123456789abcdefghijklmnopqrstuvwxyzABCDEFG"

var uuidRe = regexp.MustCompile(`^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$`)

type received struct {
	method, path string
	query        map[string][]string
	header       http.Header
	body         string
}

type answer struct {
	status  int
	json    any
	body    string
	headers map[string]string
}

// fakePlatform answers each route with its answers, in order; the last one
// repeats.
type fakePlatform struct {
	*httptest.Server
	mu       sync.Mutex
	received []received
	routes   map[string][]answer
}

func newPlatform(t *testing.T) (*fakePlatform, *Client) {
	p := &fakePlatform{routes: map[string][]answer{}}
	p.Server = httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		body, _ := io.ReadAll(r.Body)
		p.mu.Lock()
		p.received = append(p.received, received{r.Method, r.URL.EscapedPath(), r.URL.Query(), r.Header.Clone(), string(body)})
		key := r.Method + " " + r.URL.EscapedPath()
		answers := p.routes[key]
		var a answer
		switch {
		case len(answers) == 0:
			a = answer{status: 404, json: map[string]any{"type": "about:blank", "title": "Not Found", "status": 404}}
		case len(answers) == 1:
			a = answers[0]
		default:
			a, p.routes[key] = answers[0], answers[1:]
		}
		p.mu.Unlock()
		for k, v := range a.headers {
			w.Header().Set(k, v)
		}
		status := a.status
		if status == 0 {
			status = 200
		}
		if a.json != nil {
			ct := "application/json"
			if status >= 400 {
				ct = "application/problem+json"
			}
			w.Header().Set("Content-Type", ct)
			w.WriteHeader(status)
			json.NewEncoder(w).Encode(a.json)
			return
		}
		w.WriteHeader(status)
		io.WriteString(w, a.body)
	}))
	t.Cleanup(p.Close)
	return p, NewClient(WithAPIKey(testKey), WithBaseURL(p.URL))
}

func (p *fakePlatform) on(method, path string, answers ...answer) {
	p.mu.Lock()
	defer p.mu.Unlock()
	p.routes[method+" "+path] = answers
}

func (p *fakePlatform) all() []received {
	p.mu.Lock()
	defer p.mu.Unlock()
	return append([]received(nil), p.received...)
}

var testIssuer = map[string]any{
	"id": "01M4ZPXYG01S1D9JQ8GS4GHR5R", "country": "SV", "tax_id": "06140101001234", "name": "Ejemplo",
	"establishments": []any{}, "credentials": map[string]any{}, "state": "TESTING", "environments": []any{},
	"logo_supported": true, "created_at": "2026-12-01T00:00:00.000Z", "modified_at": "2026-12-01T00:00:00.000Z",
}

func testDoc(id, status string) map[string]any {
	return map[string]any{
		"id": id, "country": "SV", "environment": "TEST", "issuer_id": "01M4ZPXYG01S1D9JQ8GS4GHR5R", "type": "01",
		"status": status, "identifiers": []any{}, "warnings": []any{}, "artifact_sha256": "35eb",
		"created_at": "2026-12-17T15:04:05.000Z", "modified_at": "2026-12-17T15:04:05.000Z",
	}
}

func problem(status int, typ string) map[string]any {
	return map[string]any{"type": typ, "title": http.StatusText(status), "status": status}
}

func TestTheClientSendsTheKeyAndSaysItsEnvironment(t *testing.T) {
	p, c := newPlatform(t)
	p.on("GET", "/issuers/self", answer{json: testIssuer})
	if _, err := c.Organization.RetrieveIssuer(context.Background(), WithFlowID("flow-1")); err != nil {
		t.Fatal(err)
	}
	r := p.all()[0]
	if r.header.Get("Authorization") != "Bearer "+testKey || !strings.HasPrefix(r.header.Get("User-Agent"), "sello-sdk-go/") || r.header.Get("X-Flow-ID") != "flow-1" {
		t.Errorf("headers: %v", r.header)
	}
	if c.Environment() != EnvironmentTest || EnvironmentOf("sello_prod_x") != EnvironmentProduction {
		t.Errorf("environment %q", c.Environment())
	}
	t.Setenv("SELLO_API_KEY", "")
	if _, err := NewClient(WithBaseURL(p.URL)).Organization.RetrieveIssuer(context.Background()); err == nil || !strings.Contains(err.Error(), "no API key") {
		t.Errorf("without a key: %v", err)
	}
}

func TestEmittingCompletesTheIssuerOnce(t *testing.T) {
	p, c := newPlatform(t)
	p.on("GET", "/issuers/self", answer{json: testIssuer})
	p.on("POST", "/documents", answer{status: 201, json: testDoc("D", "ACCEPTED")})
	ctx := context.Background()
	body := CreateDocument{Content: map[string]any{"a": 1}}
	if _, err := c.Documents.Create(ctx, body, WithWait(5*time.Second)); err != nil {
		t.Fatal(err)
	}
	if _, err := c.Documents.Create(ctx, body); err != nil {
		t.Fatal(err)
	}
	if body.Country != "" {
		t.Error("the caller's body changed")
	}
	var posts []received
	selfs := 0
	for _, r := range p.all() {
		if r.method == "POST" {
			posts = append(posts, r)
		}
		if r.path == "/issuers/self" {
			selfs++
		}
	}
	if selfs != 1 {
		t.Errorf("GET /issuers/self %d times", selfs)
	}
	var sent map[string]any
	json.Unmarshal([]byte(posts[0].body), &sent)
	if sent["country"] != "SV" || sent["issuer_id"] != "01M4ZPXYG01S1D9JQ8GS4GHR5R" {
		t.Errorf("sent %v", sent)
	}
	if posts[0].header.Get("Prefer") != "wait=5" || posts[1].header.Get("Prefer") != "" {
		t.Errorf("Prefer %q, %q", posts[0].header.Get("Prefer"), posts[1].header.Get("Prefer"))
	}
	k0, k1 := posts[0].header.Get("Idempotency-Key"), posts[1].header.Get("Idempotency-Key")
	if !uuidRe.MatchString(k0) || k0 == k1 {
		t.Errorf("idempotency keys %q, %q", k0, k1)
	}
}

func TestA503IsRetriedWithTheSameIdempotencyKey(t *testing.T) {
	p, c := newPlatform(t)
	p.on("POST", "/documents",
		answer{status: 503, json: problem(503, "about:blank"), headers: map[string]string{"Retry-After": "0"}},
		answer{status: 201, json: testDoc("D", "ACCEPTED")})
	d, err := c.Documents.Create(context.Background(), CreateDocument{Country: "SV", IssuerID: "X", Content: map[string]any{}}, WithIdempotencyKey("mine"))
	if err != nil || d.Status != DocumentStatusAccepted {
		t.Fatal(d, err)
	}
	r := p.all()
	if len(r) != 2 || r[0].header.Get("Idempotency-Key") != "mine" || r[1].header.Get("Idempotency-Key") != "mine" {
		t.Errorf("attempts %d", len(r))
	}
}

func TestABatchIsCompleted(t *testing.T) {
	p, c := newPlatform(t)
	p.on("GET", "/issuers/self", answer{json: testIssuer})
	p.on("POST", "/document-batches", answer{status: 207, json: map[string]any{"id": "B", "items": []any{}}})
	if _, err := c.DocumentBatches.Create(context.Background(), CreateDocumentBatch{Documents: []BatchDocument{{Content: map[string]any{}}, {Content: map[string]any{}, IdempotencyKey: "k2"}}}); err != nil {
		t.Fatal(err)
	}
	r := p.all()
	var sent CreateDocumentBatch
	json.Unmarshal([]byte(r[len(r)-1].body), &sent)
	if sent.Country != "SV" || sent.Documents[0].IssuerID == "" || !uuidRe.MatchString(sent.Documents[0].IdempotencyKey) || sent.Documents[1].IdempotencyKey != "k2" {
		t.Errorf("sent %+v", sent)
	}
}

func TestWaitFor(t *testing.T) {
	p, c := newPlatform(t)
	p.on("GET", "/documents/D", answer{json: testDoc("D", "QUEUED")}, answer{json: testDoc("D", "ACCEPTED")})
	d, err := c.Documents.WaitFor(context.Background(), "D")
	if err != nil || d.Status != DocumentStatusAccepted {
		t.Fatal(d, err)
	}
	p.on("GET", "/documents/Q", answer{json: testDoc("Q", "QUEUED")})
	_, err = c.Documents.WaitFor(context.Background(), "Q", WithWaitTimeout(50*time.Millisecond))
	var wt *WaitTimeoutError
	if !errors.As(err, &wt) || wt.Document.ID != "Q" {
		t.Errorf("got %v", err)
	}
}

func TestAProblem(t *testing.T) {
	p, c := newPlatform(t)
	pr := problem(400, ProblemInvalidDocument)
	pr["detail"] = "El documento tiene errores."
	pr["findings"] = []any{map[string]any{"field": "resumen", "severity": "ERROR", "message": "Falta.", "source": "SCHEMA"}}
	p.on("POST", "/documents", answer{status: 400, json: pr, headers: map[string]string{"X-Flow-ID": "flow-9"}})
	_, err := c.Documents.Create(context.Background(), CreateDocument{Country: "SV", IssuerID: "X"})
	var e *Error
	if !errors.As(err, &e) || e.StatusCode != 400 || e.FlowID != "flow-9" || e.Problem.Findings[0].Field != "resumen" {
		t.Fatalf("got %#v", err)
	}
	if !IsProblem(err, ProblemInvalidDocument) || len(p.all()) != 1 {
		t.Error("not invalid-document, or retried")
	}
}

func TestWhatIsntRetried(t *testing.T) {
	p, c := newPlatform(t)
	ctx := context.Background()
	p.on("POST", "/documents/D/cancellations", answer{status: 409, json: problem(409, ProblemDocumentNotCancellable)})
	if _, err := c.Documents.Cancel(ctx, "D", CancelDocument{Reason: "x"}); !IsProblem(err, ProblemDocumentNotCancellable) {
		t.Errorf("409: %v", err)
	}
	p.on("POST", "/integrations", answer{status: 500, json: problem(500, "about:blank")})
	if _, err := c.Integrations.Create(ctx, CreateIntegration{Type: IntegrationTypeWebhook}); err == nil {
		t.Error("500 without an error")
	}
	if n := len(p.all()); n != 2 {
		t.Errorf("%d requests: a 409 or an unsafe 500 was retried", n)
	}
	p.on("GET", "/integrations/I", answer{status: 500, json: problem(500, "about:blank")})
	c.Integrations.Retrieve(ctx, "I", WithMaxRetries(1))
	if n := len(p.all()); n != 4 {
		t.Errorf("%d requests: a safe 500 wasn't retried once", n)
	}
	p.on("POST", "/integrations", answer{status: 429, json: problem(429, "about:blank"), headers: map[string]string{"Retry-After": "3600"}})
	if _, err := c.Integrations.Create(ctx, CreateIntegration{Type: IntegrationTypeWebhook}); err == nil || len(p.all()) != 5 {
		t.Error("a 429 with a long Retry-After was retried")
	}
	p.on("GET", "/issuers/self", answer{status: 502, body: "<html>bad gateway</html>"})
	_, err := c.Organization.RetrieveIssuer(ctx, WithMaxRetries(0))
	var e *Error
	if !errors.As(err, &e) || e.StatusCode != 502 || e.Problem.Type != "about:blank" {
		t.Errorf("502: %#v", err)
	}
}

func TestPagesAndFiles(t *testing.T) {
	p, c := newPlatform(t)
	ctx := context.Background()
	p.on("GET", "/documents",
		answer{json: map[string]any{"items": []any{testDoc("A", "ACCEPTED"), testDoc("B", "ACCEPTED")}, "next": "c2"}},
		answer{json: map[string]any{"items": []any{testDoc("C", "REJECTED")}}})
	var ids []string
	for d, err := range c.Documents.ListAutoPaging(ctx, &DocumentsListParams{Status: []DocumentStatus{DocumentStatusAccepted, DocumentStatusRejected}, Limit: 2}) {
		if err != nil {
			t.Fatal(err)
		}
		ids = append(ids, d.ID)
	}
	r := p.all()
	if strings.Join(ids, ",") != "A,B,C" || r[0].query["status"][0] != "ACCEPTED,REJECTED" || r[1].query["cursor"][0] != "c2" || r[1].query["limit"][0] != "2" {
		t.Errorf("ids %v, queries %v %v", ids, r[0].query, r[1].query)
	}

	p.on("GET", "/documents/D", answer{body: "%PDF", headers: map[string]string{"Content-Type": "application/pdf", "Content-Disposition": `attachment; filename="DTE-01.pdf"`}})
	f, err := c.Documents.RetrievePDF(ctx, "D")
	if err != nil || string(f.Data) != "%PDF" || f.Filename != "DTE-01.pdf" || f.ContentType != "application/pdf" {
		t.Errorf("pdf %+v %v", f, err)
	}
	if a := p.all()[2].header.Get("Accept"); a != "application/pdf" {
		t.Errorf("Accept %q", a)
	}
	p.on("GET", "/documents/a%2Fb/fiscal-file", answer{json: map[string]any{"firmaElectronica": "x"}})
	f, err = c.Documents.RetrieveFiscalFile(ctx, "a/b")
	var v map[string]any
	if err != nil || f.JSON(&v) != nil || v["firmaElectronica"] != "x" {
		t.Errorf("fiscal file %v %v", v, err)
	}
	p.on("DELETE", "/integrations/I", answer{status: 204})
	if err := c.Integrations.Delete(ctx, "I"); err != nil {
		t.Error(err)
	}
}

func TestNullableMembers(t *testing.T) {
	b, _ := json.Marshal(UpdateIntegration{Storage: &UpdateIntegrationStorage{Prefix: Null[string](), Bucket: "b"}})
	if string(b) != `{"storage":{"bucket":"b","prefix":null}}` {
		t.Errorf("null: %s", b)
	}
	b, _ = json.Marshal(UpdateIntegrationStorage{Prefix: Value("x/")})
	if string(b) != `{"prefix":"x/"}` {
		t.Errorf("value: %s", b)
	}
	b, _ = json.Marshal(UpdateIntegrationStorage{})
	if string(b) != `{}` {
		t.Errorf("left out: %s", b)
	}
}
