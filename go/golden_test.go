package sello

import (
	"bytes"
	"encoding/json"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
)

// The platform's recorded exchanges, in the monorepo next to this SDK: every
// JSON answer of an operation the SDK has decodes into its generated type
// without a member the type lacks, and every problem into ProblemDetails.
// Skipped where the monorepo isn't (the SDK's public copy).
func TestTheGeneratedTypesDecodeThePlatformsAnswers(t *testing.T) {
	files, _ := filepath.Glob("../../apps/api/cmd/api/bootstrap/testdata/golden/*.golden")
	if len(files) == 0 {
		t.Skip("the platform's goldens aren't here")
	}
	type route struct {
		method string
		re     *regexp.Regexp
		answer func() any
	}
	var routes []route
	for _, o := range operationAnswers {
		re := regexp.MustCompile("^" + regexp.MustCompile(`\\\{\w+\\\}`).ReplaceAllString(regexp.QuoteMeta(o.path), `[^/]+`) + "$")
		routes = append(routes, route{o.method, re, o.answer})
	}
	strict := func(body json.RawMessage, into any) error {
		d := json.NewDecoder(bytes.NewReader(body))
		d.DisallowUnknownFields()
		return d.Decode(into)
	}
	decoded, problems := 0, 0
	for _, file := range files {
		data, err := os.ReadFile(file)
		if err != nil {
			t.Fatal(err)
		}
		var g struct {
			Exchanges []struct {
				Request string            `json:"request"`
				Status  int               `json:"status"`
				Headers map[string]string `json:"headers"`
				Body    json.RawMessage   `json:"body"`
			} `json:"exchanges"`
		}
		if err := json.Unmarshal(data, &g); err != nil {
			t.Fatalf("%s: %v", file, err)
		}
		for _, x := range g.Exchanges {
			if len(x.Body) == 0 || x.Body[0] != '{' {
				continue
			}
			method, rest, _ := strings.Cut(x.Request, " ")
			path, _, _ := strings.Cut(rest, " ")
			path, _, _ = strings.Cut(path, "?")
			ct := x.Headers["Content-Type"]
			name := filepath.Base(file) + ": " + method + " " + path
			var match *route
			for i, r := range routes {
				if r.method == method && r.re.MatchString(path) {
					match = &routes[i]
					break
				}
			}
			switch {
			case match == nil:
				// A route the SDK doesn't have: the web's, the team's.
			case x.Status >= 400 && strings.HasPrefix(ct, "application/problem+json"):
				if err := strict(x.Body, new(ProblemDetails)); err != nil {
					t.Errorf("%s %d: %v", name, x.Status, err)
				}
				problems++
			case x.Status >= 200 && x.Status < 300 && strings.HasPrefix(ct, "application/json"):
				if err := strict(x.Body, match.answer()); err != nil {
					t.Errorf("%s: %v", name, err)
				}
				decoded++
			}
		}
	}
	if decoded < 50 || problems < 20 {
		t.Errorf("only %d answers and %d problems decoded", decoded, problems)
	}
	t.Logf("%d answers and %d problems decoded", decoded, problems)
}
