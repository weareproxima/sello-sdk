# SDK de Sello

Los clientes de la plataforma de facturación electrónica de Sello
(`api.sello.tax`) en TypeScript, Go, Python, .NET y Rust. Con una clave de API
de una organización emiten, consultan, corrigen, cancelan y anulan documentos
tributarios electrónicos, reciben comprobantes de sus proveedores, siguen la
contingencia y verifican la firma de los webhooks.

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
  tributaria (`content`). Como la organización de la clave es de un país y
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

La referencia del API, con cada operación y cada campo, está en
<https://api.sello.tax/docs>.

Licencia MIT.
