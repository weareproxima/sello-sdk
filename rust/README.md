# sello-sdk

El cliente de Rust de la plataforma de facturación electrónica de Sello
(`api.sello.tax`): emite, consulta, corrige, cancela y anula documentos
tributarios electrónicos con una clave de API. Es el mismo para todos los
países: el país lo dice la organización de la clave.

```sh
cargo add sello-sdk
```

Es asíncrono, sobre Tokio y `reqwest` (con rustls).

## Uso

```rust
use std::time::Duration;

use futures_util::TryStreamExt;
use sello_sdk::{Client, CreateDocument, DocumentStatus, DocumentsListParams};

let client = Client::new()?; // lee SELLO_API_KEY: sello_test_… o sello_prod_…

// El país y el emisor salen de la clave.
let body = CreateDocument { content: dte, ..Default::default() };
let mut doc = client.documents().create(&body).wait(Duration::from_secs(8)).await?;
if doc.status == DocumentStatus::Queued {
    doc = client.documents().wait_for(&doc.id, Duration::from_secs(60)).await?;
}

let params = DocumentsListParams { status: Some(vec![DocumentStatus::Rejected]), ..Default::default() };
let rejected: Vec<_> = client.documents().list(params).into_stream().try_collect().await?;

let pdf = client.documents().retrieve_pdf(&doc.id).await?;
```

- **Opciones:** cada operación se puede `.await` directamente, o antes
  encadenar `.idempotency_key(…)`, `.wait(…)`, `.flow_id(…)`,
  `.max_retries(…)`…
- **Idempotencia:** cada emisión lleva su `Idempotency-Key`, que el SDK
  genera si no se da y repite en sus reintentos.
- **Reintentos:** un `429` siempre; un `5xx` o una conexión caída, solo
  donde enviarlo otra vez no hace un segundo documento. Respeta
  `Retry-After`.
- **Errores:** `sello_sdk::Error`; el del API es `Error::Api`, con su problema:

  ```rust
  if let Err(e) = client.documents().create(&body).await {
      if e.is_problem(sello_sdk::problem_types::INVALID_DOCUMENT) {
          for f in e.api().unwrap().problem.findings.iter().flatten() {
              println!("{}: {}", f.field, f.message);
          }
      }
  }
  ```

- **Enums:** los extensibles tienen `Other(String)`, para un valor que esta
  versión no conoce.
- **Merge patch:** un miembro que se puede borrar es un
  `Option<Option<T>>`: `Some(None)` lo manda como `null`, y `None` no lo
  manda.
- **Webhooks:** `sello_sdk::webhooks::verify(cuerpo, cabecera, &[secreto],
Default::default())` comprueba la firma y devuelve el evento, cuyo
  `as_document()` lee el documento que trae.

## El contenido de cada país

`sello_sdk::sv` (El Salvador) y `sello_sdk::hn` (Honduras) tienen un tipo por
documento, que pasa a `content` con `.into()`:

```rust
let factura = sello_sdk::sv::Factura {
    identificacion: sello_sdk::sv::Identificacion { version: 2, tipo_dte: "01".into(), ..Default::default() },
    ..Default::default()
};
let body = sello_sdk::CreateDocument { content: factura.into(), ..Default::default() };
```

Un `Option` en `None` se escribe `null` donde el MH lo quiere escrito, y no se
escribe donde es opcional, como el emisor y los identificadores, que completa
Sello.

## Sello Chat

```rust
use futures_util::StreamExt;
use sello_sdk::chat::{Client, Event, Question};

let chat = Client::new(); // SELLO_CHAT_API_KEY, o la de un visitante
let question = Question {
    question: "¿Cuándo vence un DTE en contingencia?".into(),
    jurisdiction: Some("SV".into()),
    ..Default::default()
};
let answer = chat.ask(&question).await?;

let mut events = chat.stream(&question).await?;
while let Some(e) = events.next().await {
    if let Event::Token(t) = e? {
        print!("{t}");
    }
}
```

Una respuesta que falla ya empezada es `Error::ChatAnswer`, con la frase del
servidor.

La referencia del API, con cada operación y cada campo, está en
<https://api.sello.tax/docs>.

Licencia MIT.
