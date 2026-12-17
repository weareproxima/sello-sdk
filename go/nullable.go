package sello

import (
	"bytes"
	"encoding/json"
)

// Nullable is a member a merge patch may leave out, set to null —to clear
// it— or set to a value. Its zero value is left out.
type Nullable[T any] struct {
	value T
	state uint8 // 0 left out, 1 null, 2 a value
}

// Value is a Nullable set to v.
func Value[T any](v T) Nullable[T] { return Nullable[T]{value: v, state: 2} }

// Null is a Nullable set to null.
func Null[T any]() Nullable[T] { return Nullable[T]{state: 1} }

// IsZero says it's left out; encoding/json's omitzero reads it.
func (n Nullable[T]) IsZero() bool { return n.state == 0 }

// IsNull says it's set to null.
func (n Nullable[T]) IsNull() bool { return n.state == 1 }

// Get is its value, and whether it has one.
func (n Nullable[T]) Get() (T, bool) { return n.value, n.state == 2 }

func (n Nullable[T]) MarshalJSON() ([]byte, error) {
	if n.state != 2 {
		return []byte("null"), nil
	}
	return json.Marshal(n.value)
}

func (n *Nullable[T]) UnmarshalJSON(data []byte) error {
	if bytes.Equal(bytes.TrimSpace(data), []byte("null")) {
		*n = Null[T]()
		return nil
	}
	var v T
	if err := json.Unmarshal(data, &v); err != nil {
		return err
	}
	*n = Value(v)
	return nil
}
