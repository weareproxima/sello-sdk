use std::time::{Duration, UNIX_EPOCH};

use sello_sdk::webhooks::{verify, VerifyOptions};
use sello_sdk::{Error, WebhookEventType};
use serde::Deserialize;

#[derive(Deserialize)]
struct File {
    vectors: Vec<Vector>,
}

#[derive(Deserialize)]
struct Vector {
    name: String,
    body: String,
    header: String,
    secrets: Vec<String>,
    now: u64,
    tolerance: u64,
    #[serde(default)]
    error: Option<String>,
}

#[test]
fn the_notifiers_signatures() {
    let file: File = serde_json::from_str(include_str!("../../testdata/webhooks.json")).unwrap();
    for v in file.vectors {
        let secrets: Vec<&str> = v.secrets.iter().map(String::as_str).collect();
        let options = VerifyOptions {
            tolerance: Duration::from_secs(v.tolerance),
            now: Some(UNIX_EPOCH + Duration::from_secs(v.now)),
        };
        let result = verify(v.body.as_bytes(), &v.header, &secrets, options);
        match (&v.error, result) {
            (None, Ok(event)) => {
                assert_eq!(
                    event.metadata.event_type,
                    WebhookEventType::DocumentAccepted,
                    "{}",
                    v.name
                );
                assert_eq!(
                    event.as_document().unwrap().unwrap().id,
                    "01M4ZPXYG0ZWK89QT1070320GF",
                    "{}",
                    v.name
                );
                assert!(event.as_document_batch().is_none(), "{}", v.name);
            }
            (Some(want), Err(Error::WebhookVerification { reason, .. })) => {
                assert_eq!(want, reason, "{}", v.name)
            }
            (want, got) => panic!("{}: want {want:?}, got {got:?}", v.name),
        }
    }
}
