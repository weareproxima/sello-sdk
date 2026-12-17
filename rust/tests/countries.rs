use std::path::Path;

use sello_sdk::{hn, sv, CreateDocument};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

// The same JSON: numbers as numbers (an f64 writes 3 as 3.0).
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
        }
        _ => a == b,
    }
}

fn again<T: DeserializeOwned + Serialize>(want: &Value) -> Value {
    let v: T = serde_json::from_value(want.clone()).unwrap();
    serde_json::to_value(v).unwrap()
}

// The web's forms (apps/api's testdata/forms), read and written again the
// same: beside the SDK only in the monorepo; without them, nothing to do.
#[test]
fn the_webs_forms_fit_the_types() {
    let forms = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../apps/api/internal/emission/infrastructure/adapters");
    for (dir, country) in [("testdata/forms", "sv"), ("hn/testdata/forms", "hn")] {
        let Ok(files) = std::fs::read_dir(forms.join(dir)) else {
            return;
        };
        for f in files {
            let path = f.unwrap().path();
            let want: Value =
                serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            let got = match country {
                "sv" => match want["identificacion"]["tipoDte"].as_str().unwrap() {
                    "01" => again::<sv::Factura>(&want),
                    "03" => again::<sv::CreditoFiscal>(&want),
                    "04" => again::<sv::NotaRemision>(&want),
                    "05" => again::<sv::NotaCredito>(&want),
                    "06" => again::<sv::NotaDebito>(&want),
                    "07" => again::<sv::Retencion>(&want),
                    "08" => again::<sv::Liquidacion>(&want),
                    "09" => again::<sv::ContableLiquidacion>(&want),
                    "11" => again::<sv::FacturaExportacion>(&want),
                    "14" => again::<sv::SujetoExcluido>(&want),
                    "15" => again::<sv::Donacion>(&want),
                    other => panic!("no type for {other}"),
                },
                _ => match want["tipoDocumento"].as_str().unwrap() {
                    "01" => again::<hn::Factura>(&want),
                    "06" => again::<hn::NotaCredito>(&want),
                    "07" => again::<hn::NotaDebito>(&want),
                    other => panic!("no type for {other}"),
                },
            };
            assert!(same(&got, &want), "{}: {got}", path.display());
        }
    }
}

#[test]
fn a_countrys_content_goes_as_a_documents_content() {
    let factura = sv::Factura {
        identificacion: sv::Identificacion {
            version: 2,
            tipo_dte: "01".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let body = CreateDocument {
        content: factura.into(),
        ..Default::default()
    };
    let content = &serde_json::to_value(&body).unwrap()["content"];
    // What the authority wants written goes as null; what Sello completes, not at all.
    assert!(content["receptor"].is_null() && content.as_object().unwrap().contains_key("receptor"));
    assert!(!content.as_object().unwrap().contains_key("emisor"));
    assert!(!content["identificacion"]
        .as_object()
        .unwrap()
        .contains_key("codigoGeneracion"));
}
