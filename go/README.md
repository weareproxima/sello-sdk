# sello-sdk/go

El cliente de Go de la plataforma de facturación electrónica de Sello
(`api.sello.tax`): emite, consulta, corrige, cancela y anula documentos
tributarios electrónicos con una clave de API. Es el mismo para todos los
países: el país lo dice la organización de la clave.

```sh
go get github.com/weareproxima/sello-sdk/go
```

Pide Go 1.24 o posterior y no tiene dependencias.

## Uso

```go
import sello "github.com/weareproxima/sello-sdk/go"

client := sello.NewClient() // lee SELLO_API_KEY: sello_test_… o sello_prod_…

// El país y el emisor salen de la clave.
doc, err := client.Documents.Create(ctx, sello.CreateDocument{Content: dte}, sello.WithWait(8*time.Second))
if err == nil && doc.Status == sello.DocumentStatusQueued {
	doc, err = client.Documents.WaitFor(ctx, doc.ID)
}

for d, err := range client.Documents.ListAutoPaging(ctx, &sello.DocumentsListParams{
	Status: []sello.DocumentStatus{sello.DocumentStatusRejected},
}) {
	if err != nil {
		return err
	}
	fmt.Println(d.ID, d.Acknowledgment)
}

pdf, err := client.Documents.RetrievePDF(ctx, doc.ID)
```

- **Opciones:** `NewClient` y cada operación toman las mismas `Option`:
  `WithAPIKey`, `WithBaseURL`, `WithHTTPClient`, `WithMaxRetries`,
  `WithIdempotencyKey`, `WithWait`, `WithFlowID`…
- **Idempotencia:** cada emisión lleva su `Idempotency-Key`, que el SDK
  genera si no se da y repite en sus reintentos.
- **Reintentos:** un `429` siempre; un `5xx` o una conexión caída, solo
  donde enviarlo otra vez no hace un segundo documento. Respeta
  `Retry-After`.
- **Errores:** un `*sello.Error`, con el problema del API en `Problem`:

  ```go
  var e *sello.Error
  if errors.As(err, &e) && e.Problem.Type == sello.ProblemInvalidDocument {
  	for _, f := range e.Problem.Findings {
  		fmt.Println(f.Field, f.Message)
  	}
  }
  ```

- **Merge patch:** un miembro que se puede borrar es un `sello.Nullable`:
  `sello.Null[string]()` lo manda como `null`, `sello.Value("x")` con valor, y
  su valor cero no lo manda.
- **Webhooks:** `sello.VerifyWebhook(cuerpo, cabeceraSelloSignature,
secreto)` comprueba la firma y devuelve el evento, cuyo `Document()` lee el
  documento que trae.

## El contenido de cada país

`github.com/weareproxima/sello-sdk/go/sv` y `…/go/hn` tienen un tipo por
documento, que va tal cual en `Content`:

```go
f := sv.Factura{Identificacion: sv.Identificacion{Version: 2, TipoDte: "01" /* … */}}
doc, err := client.Documents.Create(ctx, sello.CreateDocument{Content: f})
```

Un puntero nulo se escribe `null` donde el MH lo quiere escrito, y no se
escribe donde es opcional, como el emisor y los identificadores, que completa
Sello.

## Sello Chat

```go
import "github.com/weareproxima/sello-sdk/go/chat"

c := chat.NewClient() // SELLO_CHAT_API_KEY, o la de un visitante
a, err := c.Ask(ctx, chat.Question{Question: "¿Cuándo vence un DTE en contingencia?", Jurisdiction: "SV"})

for e, err := range c.Stream(ctx, chat.Question{Question: "¿Qué es el CAEE?"}) {
	if err != nil {
		return err
	}
	if e.Type == "token" {
		fmt.Print(e.Text)
	}
}
```

Una respuesta que falla ya empezada es un `*chat.AnswerError`, con la frase
del servidor.

La referencia del API, con cada operación y cada campo, está en
<https://api.sello.tax/docs>.

Licencia MIT.
