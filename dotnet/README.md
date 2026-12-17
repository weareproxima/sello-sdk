# Sello

El cliente de .NET (C#) de la plataforma de facturación electrónica de Sello
(`api.sello.tax`): emite, consulta, corrige, cancela y anula documentos
tributarios electrónicos con una clave de API. Es el mismo para todos los
países: el país lo dice la organización de la clave.

```sh
dotnet add package Sello
```

Pide .NET 8 o posterior y no tiene dependencias.

## Uso

```csharp
using Sello;

using var sello = new SelloClient(); // lee SELLO_API_KEY: sello_test_… o sello_prod_…

// El país y el emisor salen de la clave.
var doc = await sello.Documents.CreateAsync(new CreateDocument { Content = dte },
    new RequestOptions { Wait = TimeSpan.FromSeconds(8) });
if (doc.Status == DocumentStatus.Queued) doc = await sello.Documents.WaitForAsync(doc.Id);

await foreach (var d in sello.Documents.ListAutoPagingAsync(new DocumentsListParams { Status = new[] { DocumentStatus.Rejected } }))
    Console.WriteLine(d.Id);

var pdf = await sello.Documents.RetrievePdfAsync(doc.Id);
```

- **Idempotencia:** cada emisión lleva su `Idempotency-Key`, que el SDK
  genera si no se da (`RequestOptions.IdempotencyKey`) y repite en sus
  reintentos.
- **Reintentos:** un `429` siempre; un `5xx` o una conexión caída, solo
  donde enviarlo otra vez no hace un segundo documento. Respeta
  `Retry-After`.
- **Errores:** `SelloApiException`, con el problema del API en `Problem`:

  ```csharp
  catch (SelloApiException e) when (e.IsProblem(ProblemTypes.InvalidDocument))
  {
      foreach (var f in e.Problem.Findings ?? new()) Console.WriteLine($"{f.Field}: {f.Message}");
  }
  ```

- **Enums:** son estructuras (`DocumentStatus.Accepted`…) que guardan
  también un valor que esta versión no conoce.
- **Merge patch:** un miembro que se puede borrar es un `Optional<T>`:
  `Optional<string>.Null` lo manda como `null`, y su valor por defecto no lo
  manda.
- **Webhooks:** `Webhooks.Verify(cuerpo, cabeceraSelloSignature, secreto)`
  comprueba la firma y devuelve el evento, cuyo `AsDocument()` lee el
  documento que trae.
- **Nombres:** el ambiente es `SelloEnvironment` y el problema, `ApiProblem`,
  para no chocar con `System.Environment` ni con el `ProblemDetails` de
  ASP.NET.

La referencia del API, con cada operación y cada campo, está en
<https://api.sello.tax/docs>.

Licencia MIT.
