# @sello/sdk

El cliente de TypeScript de la plataforma de facturación electrónica de Sello
(`api.sello.tax`): emite, consulta, corrige, cancela y anula documentos
tributarios electrónicos con una clave de API. Es el mismo para todos los
países: el país lo dice la organización de la clave.

```sh
npm install @sello/sdk
```

Funciona en Node 20.3 o posterior, Bun, Deno y los Workers, con su `fetch`, y
no tiene dependencias.

## Uso

```ts
import { Sello } from '@sello/sdk'

const sello = new Sello() // lee SELLO_API_KEY: sello_test_… o sello_prod_…

// El país y el emisor salen de la clave.
let doc = await sello.documents.create({ content: dte }, { wait: 8 })
if (doc.status === 'QUEUED') doc = await sello.documents.waitFor(doc.id)

for await (const d of sello.documents.list({ status: ['REJECTED'] })) {
	console.log(d.id, d.acknowledgment)
}

const pdf = await sello.documents.retrievePdf(doc.id)
```

- **Idempotencia:** cada emisión lleva su `Idempotency-Key`, que el SDK
  genera si no se da (`{ idempotencyKey }`) y repite en sus reintentos.
- **Reintentos:** un `429` siempre; un `5xx` o una conexión caída, solo
  donde enviarlo otra vez no hace un segundo documento. Respeta
  `Retry-After`.
- **Errores:** `APIError` y sus subclases (`BadRequestError`,
  `ConflictError`…), con el problema del API en `problem` y su tipo en `type`:

  ```ts
  try {
  	await sello.documents.create({ content: dte })
  } catch (e) {
  	if (e instanceof APIError && e.is(ProblemTypes.InvalidDocument))
  		for (const f of e.problem.findings ?? []) console.log(f.field, f.message)
  }
  ```

- **Webhooks:** `await verifyWebhook(cuerpo, cabeceraSelloSignature, secreto)`
  comprueba la firma y devuelve el evento; `isDocumentWebhookEvent(evento)`
  dice si trae un documento.

## El contenido de cada país

```ts
import { Sello, type sv } from '@sello/sdk'

const content: sv.Factura = {
	identificacion: { version: 2, ambiente: '00', tipoDte: '01' /* … */ },
	receptor: null, // lo que el MH quiere escrito, nulo si no hay nada
	// …sin el emisor ni los identificadores, que completa Sello
}
await new Sello().documents.create({ content })
```

Están `sv` (El Salvador) y `hn` (Honduras), con un tipo por documento.

## Sello Chat

```ts
import { SelloChat } from '@sello/sdk/chat'

const chat = new SelloChat() // SELLO_CHAT_API_KEY, o la de un visitante
const answer = await chat.ask({
	question: '¿Cuándo vence un DTE en contingencia?',
	jurisdiction: 'SV',
})
console.log(answer.text, Object.keys(answer.fragments))

for await (const e of chat.stream({ question: '¿Qué es el CAEE?' }))
	if (e.type === 'token') process.stdout.write(e.text)
```

Una respuesta que falla ya empezada es `ChatAnswerError`, con la frase del
servidor.

La referencia del API, con cada operación y cada campo, está en
<https://api.sello.tax/docs>.

Licencia MIT.
