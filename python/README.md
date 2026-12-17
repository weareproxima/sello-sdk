# sello-sdk

El cliente de Python de la plataforma de facturación electrónica de Sello
(`api.sello.tax`): emite, consulta, corrige, cancela y anula documentos
tributarios electrónicos con una clave de API. Es el mismo para todos los
países: el país lo dice la organización de la clave.

```sh
pip install sello-sdk
```

Pide Python 3.11 o posterior.

## Uso

```python
from sello_sdk import Sello

sello = Sello()  # lee SELLO_API_KEY: sello_test_… o sello_prod_…

doc = sello.documents.create(content=dte)  # el país y el emisor salen de la clave
if doc["status"] == "QUEUED":
    doc = sello.documents.wait_for(doc["id"])

for d in sello.documents.list(status=["REJECTED"]):
    print(d["id"], d["acknowledgment"])

pdf = sello.documents.retrieve_pdf(doc["id"])
open(pdf.filename or "documento.pdf", "wb").write(pdf.data)
```

`AsyncSello` hace lo mismo con `await`, y `async for` recorre las listas.

- **Idempotencia:** cada emisión lleva su `Idempotency-Key`, que el SDK
  genera si no se da (`idempotency_key=`) y repite en sus reintentos.
- **Reintentos:** un `429` siempre; un `5xx` o una conexión caída, solo
  donde enviarlo otra vez no hace un segundo documento. Respeta
  `Retry-After`.
- **Errores:** `APIError` y sus subclases (`BadRequestError`,
  `ConflictError`…), con el problema del API en `problem` y su tipo en
  `type`, que se compara con `ProblemType`:

  ```python
  try:
      sello.documents.create(content=dte)
  except BadRequestError as e:
      if e.is_problem(ProblemType.INVALID_DOCUMENT):
          for f in e.problem["findings"]:
              print(f["field"], f["message"])
  ```

- **Webhooks:** `verify_webhook(cuerpo, cabecera_Sello_Signature, secreto)`
  comprueba la firma y devuelve el evento.

La referencia del API, con cada operación y cada campo, está en
<https://api.sello.tax/docs>.

Licencia MIT.
