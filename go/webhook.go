package sello

import (
	"crypto/hmac"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"strconv"
	"strings"
	"time"
)

// The headers of every webhook request.
const (
	// HeaderSignature is t=<unix>,v1=<hex>: what VerifyWebhook checks.
	HeaderSignature = "Sello-Signature"
	// HeaderEventID is the event's metadata.eid, the same in every retry:
	// deduplicate by it.
	HeaderEventID    = "Sello-Event-Id"
	HeaderEventType  = "Sello-Event-Type"
	HeaderDeliveryID = "Sello-Delivery-Id"
)

// WebhookEvent is a webhook's body: its metadata and, as Data, the resource
// as the API represents it; Document, Annulment… decode it.
type WebhookEvent struct {
	Metadata WebhookEventMetadata `json:"metadata"`
	Data     json.RawMessage      `json:"data"`
}

// WebhookError is a webhook whose signature doesn't verify: refuse the
// request. Reason is malformed, expired or mismatch.
type WebhookError struct {
	Reason  string
	Message string
}

func (e *WebhookError) Error() string { return "sello: webhook: " + e.Message }

// VerifyWebhook is WebhookVerifier's Verify with its defaults.
func VerifyWebhook(payload []byte, signature string, secrets ...string) (*WebhookEvent, error) {
	return WebhookVerifier{}.Verify(payload, signature, secrets...)
}

// WebhookVerifier checks the Sello-Signature of webhook requests.
type WebhookVerifier struct {
	// Tolerance is how far, either way, the signature's time may be from
	// now: 5 minutes by default.
	Tolerance time.Duration
	// Now is time.Now by default.
	Now func() time.Time
}

// Verify is the event of a webhook request, once its Sello-Signature
// verifies with one of secrets: the HMAC-SHA256 of "<t>.<raw body>", keyed
// by the webhook's secret, with t within Tolerance of now. Pass the body as
// it came —decoded and encoded again it won't verify—, and every secret
// that may sign it (for 24 hours after a rotation, both). A *WebhookError
// otherwise.
func (v WebhookVerifier) Verify(payload []byte, signature string, secrets ...string) (*WebhookEvent, error) {
	malformed := &WebhookError{Reason: "malformed", Message: "the signature isn't t=<unix>,v1=<hex>"}
	var ts string
	var sigs []string
	for _, part := range strings.Split(signature, ",") {
		k, val, ok := strings.Cut(strings.TrimSpace(part), "=")
		if !ok {
			return nil, malformed
		}
		switch k {
		case "t":
			ts = val
		case "v1":
			sigs = append(sigs, val)
		}
	}
	unix, err := strconv.ParseInt(ts, 10, 64)
	if err != nil || len(sigs) == 0 {
		return nil, malformed
	}
	tolerance, now := v.Tolerance, time.Now()
	if tolerance <= 0 {
		tolerance = 5 * time.Minute
	}
	if v.Now != nil {
		now = v.Now()
	}
	if d := now.Sub(time.Unix(unix, 0)); d > tolerance || d < -tolerance {
		return nil, &WebhookError{Reason: "expired", Message: "the signature's time is outside the tolerance"}
	}
	for _, secret := range secrets {
		mac := hmac.New(sha256.New, []byte(secret))
		mac.Write([]byte(ts + "."))
		mac.Write(payload)
		want := []byte(hex.EncodeToString(mac.Sum(nil)))
		for _, s := range sigs {
			if hmac.Equal([]byte(s), want) {
				var event WebhookEvent
				if err := json.Unmarshal(payload, &event); err != nil {
					return nil, fmt.Errorf("sello: webhook: %w", err)
				}
				return &event, nil
			}
		}
	}
	return nil, &WebhookError{Reason: "mismatch", Message: "no v1 signature matches the secret"}
}

// webhookData decodes e's data into out if its type starts with prefix and
// none of others.
func (e *WebhookEvent) webhookData(out any, prefix string, others ...string) error {
	t := string(e.Metadata.EventType)
	ok := strings.HasPrefix(t, prefix)
	for _, o := range others {
		ok = ok && !strings.HasPrefix(t, o)
	}
	if !ok {
		return fmt.Errorf("sello: a %s event doesn't carry that resource", t)
	}
	return json.Unmarshal(e.Data, out)
}
