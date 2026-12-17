package sello

import "encoding/json"

// File is a file the platform answered with: a document's PDF, its fiscal
// file, the authority's answer, a received document's original.
type File struct {
	// Data are its bytes, as they came.
	Data []byte
	// ContentType is its media type: application/pdf, application/json…
	ContentType string
	// Filename is the name the platform gives it (Content-Disposition).
	Filename string
}

// JSON decodes the file, for the ones that are JSON.
func (f *File) JSON(v any) error { return json.Unmarshal(f.Data, v) }
