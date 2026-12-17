# SDK de Sello

Los clientes de la plataforma de facturación electrónica de Sello
(`api.sello.tax`) en TypeScript, Go, Python, .NET y Rust. Con una clave de API
de una organización emiten, consultan, corrigen, cancelan y anulan documentos
tributarios electrónicos, reciben comprobantes de sus proveedores, siguen la
contingencia y verifican la firma de los webhooks. Traen también el cliente
de [Sello Chat](#sello-chat).

| Lenguaje   | Paquete                                | Carpeta                    |
| ---------- | -------------------------------------- | -------------------------- |
| TypeScript | `@sello/sdk` (npm)                     | [`typescript`](typescript) |
| Go         | `github.com/weareproxima/sello-sdk/go` | [`go`](go)                 |
| Python     | `sello-sdk` (PyPI)                     | [`python`](python)         |
| .NET (C#)  | `Sello` (NuGet)                        | [`dotnet`](dotnet)         |
| Rust       | `sello-sdk` (crates.io)                | [`rust`](rust)             |

Todavía no están publicados en sus registros.

## Lo mismo en cada lenguaje

- **Una clave, un ambiente.** La clave (`SELLO_API_KEY`) es de una
  organización y de un ambiente: `sello_test_…` es el de prueba y
  `sello_prod_…`, el de producción. El cliente dice cuál es.
- **Multipaís.** El API es el mismo para todos los países: un documento lleva
  su país (`country`) y su contenido tal como lo define su administración
  tributaria (`content`), con sus tipos donde los hay
  ([abajo](#el-contenido-de-cada-país)). Como la organización de la clave es de un país y
  tiene un emisor, el SDK completa `country` e `issuer_id` con
  `GET /issuers/self`, una sola vez por cliente, si no se los dan.
- **Idempotencia.** Cada emisión, corrección, anulación y declaración de
  contingencia lleva su `Idempotency-Key`; el SDK la genera si no se la dan y
  la repite en sus reintentos. Cada documento de un lote, su
  `idempotency_key`.
- **Reintentos.** Hasta 2 por defecto: un `429` siempre, y un `5xx` o una
  conexión caída solo donde enviarlo otra vez no hace una segunda cosa.
  Respeta `Retry-After` hasta 60 segundos. Un `409` nunca se reintenta.
- **Espera del veredicto.** `wait` manda `Prefer: wait=<segundos>`, y
  `waitFor` lee el documento hasta que deja de estar `QUEUED`.
- **Errores.** Un error del API trae su problema (RFC 9457): su `type`, que se
  compara con las constantes de los tipos de problema, sus miembros
  (`findings`, `document_id`…) y el `X-Flow-ID` de la petición.
- **Listas.** Una página, o todos los elementos de todas las páginas, pidiendo
  cada una con el cursor de la anterior.
- **Archivos.** El PDF de un documento, su archivo fiscal, la respuesta de la
  administración tributaria y el original de un comprobante recibido.
- **Webhooks.** La verificación de `Sello-Signature` (HMAC-SHA256 de
  `<t>.<cuerpo>`, con una tolerancia de 5 minutos y varios secretos durante
  una rotación), que devuelve el evento.

## El contenido de cada país

El contenido de un documento (`content`) es el de su administración
tributaria. Para El Salvador y Honduras, cada SDK trae sus tipos, uno por
documento, de los esquemas del MH y del provisional de Sello:

| Lenguaje   | El Salvador                     | Honduras                        |
| ---------- | ------------------------------- | ------------------------------- |
| TypeScript | `sv.Factura` (`@sello/sdk`)     | `hn.Factura`                    |
| Go         | `sello-sdk/go/sv`: `sv.Factura` | `sello-sdk/go/hn`: `hn.Factura` |
| Python     | `sello_sdk.sv.Factura`          | `sello_sdk.hn.Factura`          |
| .NET (C#)  | `Sello.SV.Factura`              | `Sello.HN.Factura`              |
| Rust       | `sello_sdk::sv::Factura`        | `sello_sdk::hn::Factura`        |

Un miembro que el esquema exige es obligatorio, y puede ser `null` donde el
esquema lo permite: la administración tributaria lo quiere escrito, nulo si no
hay nada. Lo que completa Sello (el emisor y los identificadores) es opcional.
Los códigos son textos o números, con sus valores en su documentación. Costa
Rica, cuyo contenido es el JSON de su XML, todavía va como JSON libre.

## Sello Chat

Cada paquete trae también el cliente de Sello Chat (`api.chat.sello.tax`),
que responde preguntas sobre facturación electrónica citando la documentación
oficial:

| Lenguaje   | Dónde                                                         |
| ---------- | ------------------------------------------------------------- |
| TypeScript | `@sello/sdk/chat`: `SelloChat`                                |
| Go         | `github.com/weareproxima/sello-sdk/go/chat`: `chat.NewClient` |
| Python     | `sello_sdk.chat`: `SelloChat` y `AsyncSelloChat`              |
| .NET (C#)  | `Sello.Chat`: `SelloChatClient`                               |
| Rust       | `sello_sdk::chat`: `Client`                                   |

- **La clave es opcional.** Es una clave personal de Sello Chat Pro o Equipo
  (`SELLO_CHAT_API_KEY`); sin ella, las preguntas son de un visitante, con su
  cupo.
- **La respuesta, entera o a medida que llega.** `ask` la devuelve completa:
  el texto en Markdown, que cita como `[F3]` o `[V1]`, los párrafos que puede
  citar, la revisión del documento que traía la pregunta, las métricas y el
  veredicto de cada cita. `stream` da cada evento según llega.
- **Reintentos.** Solo un `429` (el cupo) o un `503`, en los que no se
  respondió ni se cobró nada. Si la respuesta ya empezada falla, el error es
  propio y trae la frase del servidor, en español.
- **El tiempo de espera** acota la espera hasta que empieza la respuesta, no
  la respuesta entera (en Python, también un silencio igual de largo dentro de
  ella).
- **Además:** la configuración (los países, su documentación y sus preguntas
  de ejemplo), las preguntas que responde un documento (`@slug`) y la
  valoración de una respuesta.

La referencia del API, con cada operación y cada campo, está en
<https://api.sello.tax/docs>.

Licencia MIT.
