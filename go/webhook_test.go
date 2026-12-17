package sello

import (
	"encoding/json"
	"errors"
	"os"
	"testing"
	"time"
)

func TestTheNotifiersSignatures(t *testing.T) {
	data, err := os.ReadFile("../testdata/webhooks.json")
	if err != nil {
		t.Fatal(err)
	}
	var file struct {
		Vectors []struct {
			Name, Body, Header, Error string
			Secrets                   []string
			Now, Tolerance            int64
		}
	}
	if err := json.Unmarshal(data, &file); err != nil {
		t.Fatal(err)
	}
	for _, v := range file.Vectors {
		t.Run(v.Name, func(t *testing.T) {
			verifier := WebhookVerifier{Tolerance: time.Duration(v.Tolerance) * time.Second, Now: func() time.Time { return time.Unix(v.Now, 0) }}
			event, err := verifier.Verify([]byte(v.Body), v.Header, v.Secrets...)
			if v.Error == "" {
				if err != nil {
					t.Fatal(err)
				}
				doc, err := event.Document()
				if err != nil || doc.ID != "01M4ZPXYG0ZWK89QT1070320GF" || event.Metadata.EventType != WebhookEventTypeDocumentAccepted {
					t.Errorf("event %+v %v", event, err)
				}
				if _, err := event.DocumentBatch(); err == nil {
					t.Error("a document event read as a batch")
				}
				return
			}
			var we *WebhookError
			if !errors.As(err, &we) || we.Reason != v.Error {
				t.Errorf("want %s, got %v", v.Error, err)
			}
		})
	}
}
