package sello_test

import (
	"bytes"
	"encoding/json"
	"os"
	"path/filepath"
	"reflect"
	"testing"

	"github.com/weareproxima/sello-sdk/go/hn"
	"github.com/weareproxima/sello-sdk/go/sv"
)

// The web's forms write each document as the platform takes it; their
// examples (apps/api's testdata/forms) are the content the types must carry:
// decoded without a member the types don't have, and written again the same,
// with each null and each member left out where it was. They're beside the
// SDK only in the monorepo: without them, the test skips.
func TestTheWebsFormsFitTheCountriesTypes(t *testing.T) {
	const forms = "../../apps/api/internal/emission/infrastructure/adapters/"
	countries := []struct {
		dir  string
		code func(map[string]any) string
		new  map[string]func() any
	}{
		{
			dir: forms + "testdata/forms",
			code: func(d map[string]any) string {
				id, _ := d["identificacion"].(map[string]any)
				code, _ := id["tipoDte"].(string)
				return code
			},
			new: map[string]func() any{
				"01": func() any { return new(sv.Factura) },
				"03": func() any { return new(sv.CreditoFiscal) },
				"04": func() any { return new(sv.NotaRemision) },
				"05": func() any { return new(sv.NotaCredito) },
				"06": func() any { return new(sv.NotaDebito) },
				"07": func() any { return new(sv.Retencion) },
				"08": func() any { return new(sv.Liquidacion) },
				"09": func() any { return new(sv.ContableLiquidacion) },
				"11": func() any { return new(sv.FacturaExportacion) },
				"14": func() any { return new(sv.SujetoExcluido) },
				"15": func() any { return new(sv.Donacion) },
			},
		},
		{
			dir: forms + "hn/testdata/forms",
			code: func(d map[string]any) string {
				code, _ := d["tipoDocumento"].(string)
				return code
			},
			new: map[string]func() any{
				"01": func() any { return new(hn.Factura) },
				"06": func() any { return new(hn.NotaCredito) },
				"07": func() any { return new(hn.NotaDebito) },
			},
		},
	}
	for _, c := range countries {
		files, _ := filepath.Glob(filepath.Join(c.dir, "*.json"))
		if len(files) == 0 {
			t.Skipf("no forms in %s", c.dir)
		}
		for _, f := range files {
			t.Run(filepath.Base(f), func(t *testing.T) {
				data, err := os.ReadFile(f)
				if err != nil {
					t.Fatal(err)
				}
				var want map[string]any
				if err := json.Unmarshal(data, &want); err != nil {
					t.Fatal(err)
				}
				make, ok := c.new[c.code(want)]
				if !ok {
					t.Fatalf("no type for %q", c.code(want))
				}
				v := make()
				dec := json.NewDecoder(bytes.NewReader(data))
				dec.DisallowUnknownFields()
				if err := dec.Decode(v); err != nil {
					t.Fatal(err)
				}
				out, err := json.Marshal(v)
				if err != nil {
					t.Fatal(err)
				}
				var got map[string]any
				if err := json.Unmarshal(out, &got); err != nil {
					t.Fatal(err)
				}
				if !reflect.DeepEqual(got, want) {
					t.Errorf("written again, it isn't the same:\n got %s\nwant %s", out, data)
				}
			})
		}
	}
}
