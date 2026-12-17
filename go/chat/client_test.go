package chat

import (
	"context"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"slices"
	"sort"
	"sync"
	"testing"

	sello "github.com/weareproxima/sello-sdk/go"
)

type fixtures struct {
	Answer          string   `json:"answer"`
	Fail            string   `json:"fail"`
	AnswerText      string   `json:"answer_text"`
	AnswerFragments []string `json:"answer_fragments"`
	FailMessage     string   `json:"fail_message"`
}

func load(t *testing.T) fixtures {
	data, err := os.ReadFile("../../testdata/chat.json")
	if err != nil {
		t.Fatal(err)
	}
	var f fixtures
	if err := json.Unmarshal(data, &f); err != nil {
		t.Fatal(err)
	}
	return f
}

type reply struct {
	status  int
	body    string
	headers map[string]string
}

// server answers each request with the next reply; the last one repeats.
func server(t *testing.T, replies ...reply) (*httptest.Server, *[]*http.Request, *[]string) {
	var mu sync.Mutex
	var reqs []*http.Request
	var bodies []string
	s := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		b, _ := io.ReadAll(r.Body)
		mu.Lock()
		reqs, bodies = append(reqs, r), append(bodies, string(b))
		rep := replies[0]
		if len(replies) > 1 {
			replies = replies[1:]
		}
		mu.Unlock()
		for k, v := range rep.headers {
			w.Header().Set(k, v)
		}
		if rep.status == 0 {
			rep.status = 200
		}
		w.WriteHeader(rep.status)
		io.WriteString(w, rep.body)
	}))
	t.Cleanup(s.Close)
	return s, &reqs, &bodies
}

var sse = map[string]string{"Content-Type": "text/event-stream"}

func TestAnAnswerWhole(t *testing.T) {
	f := load(t)
	s, reqs, bodies := server(t, reply{body: f.Answer, headers: sse})
	c := NewClient(WithAPIKey("sello_key"), WithBaseURL(s.URL))
	a, err := c.Ask(context.Background(), Question{Question: "¿Por qué me rechazaron este e-CF?", Jurisdiction: "DO"})
	if err != nil {
		t.Fatal(err)
	}
	keys := make([]string, 0, len(a.Fragments))
	for k := range a.Fragments {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	if a.Text != f.AnswerText || !slices.Equal(keys, f.AnswerFragments) || a.Validation == nil || a.Citations == nil || a.Metrics == nil {
		t.Errorf("answer %+v", a)
	}
	r := (*reqs)[0]
	if r.Header.Get("Accept") != "text/event-stream" || r.Header.Get("Authorization") != "Bearer sello_key" {
		t.Errorf("headers %v", r.Header)
	}
	var sent map[string]any
	json.Unmarshal([]byte((*bodies)[0]), &sent)
	if sent["question"] != "¿Por qué me rechazaron este e-CF?" || sent["jurisdiction"] != "DO" {
		t.Errorf("sent %v", sent)
	}
}

func TestItsEventsAsTheyCome(t *testing.T) {
	f := load(t)
	s, _, _ := server(t, reply{body: f.Answer, headers: sse})
	var types []string
	for e, err := range NewClient(WithBaseURL(s.URL)).Stream(context.Background(), Question{Question: "x"}) {
		if err != nil {
			t.Fatal(err)
		}
		types = append(types, e.Type)
	}
	if want := []string{"question", "validation", "fragments", "token", "metrics", "citations", "done"}; !slices.Equal(types, want) {
		t.Errorf("events %v", types)
	}
}

func TestAnAnswerThatFails(t *testing.T) {
	f := load(t)
	s, _, _ := server(t, reply{body: f.Fail, headers: sse})
	_, err := NewClient(WithBaseURL(s.URL)).Ask(context.Background(), Question{Question: "x"})
	var ae *AnswerError
	if !errors.As(err, &ae) || ae.Message != f.FailMessage {
		t.Errorf("got %v", err)
	}
}

func TestTheQuotaRetriedThenRefused(t *testing.T) {
	f := load(t)
	quota := reply{status: 429, body: `{"type":"https://sello.tax/problems/quota-exceeded","title":"Too Many Requests","status":429}`, headers: map[string]string{"Retry-After": "0", "Content-Type": "application/problem+json"}}
	s, _, _ := server(t, quota, reply{body: f.Answer, headers: sse})
	if a, err := NewClient(WithBaseURL(s.URL)).Ask(context.Background(), Question{Question: "x"}); err != nil || a.Text != f.AnswerText {
		t.Fatal(a, err)
	}
	s2, reqs, _ := server(t, quota)
	_, err := NewClient(WithBaseURL(s2.URL), WithMaxRetries(1)).Ask(context.Background(), Question{Question: "x"})
	var e *sello.Error
	if !errors.As(err, &e) || e.StatusCode != 429 || e.Problem.Type != "https://sello.tax/problems/quota-exceeded" || len(*reqs) != 2 {
		t.Errorf("got %v after %d requests", err, len(*reqs))
	}
}

func TestAVisitorTheConfigurationSuggestionsAndARating(t *testing.T) {
	s, reqs, bodies := server(t, reply{body: `{"jurisdictions":[]}`}, reply{body: `{"slug":"sv-mh/x","title":"X","questions":["¿De qué trata este documento?"]}`}, reply{status: 204})
	t.Setenv("SELLO_CHAT_API_KEY", "")
	c := NewClient(WithBaseURL(s.URL))
	if _, err := c.Configuration(context.Background()); err != nil {
		t.Fatal(err)
	}
	sg, err := c.Suggestions(context.Background(), "sv-mh/x")
	if err != nil || len(sg.Questions) != 1 {
		t.Fatal(sg, err)
	}
	if err := c.Rate(context.Background(), Rating{ID: "Q1", Question: "x", Helpful: true}); err != nil {
		t.Fatal(err)
	}
	if (*reqs)[0].Header.Get("Authorization") != "" || (*reqs)[1].URL.EscapedPath() != "/documents/sv-mh%2Fx/suggestions" {
		t.Errorf("requests %v %v", (*reqs)[0].Header, (*reqs)[1].URL)
	}
	if (*bodies)[2] != `{"id":"Q1","question":"x","helpful":true}` {
		t.Errorf("rating %s", (*bodies)[2])
	}
}
