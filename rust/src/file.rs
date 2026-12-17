/// A file the platform answered with: a document's PDF, its fiscal file, the
/// authority's answer, a received document's original.
#[derive(Debug, Clone)]
pub struct File {
    /// Its bytes, as they came.
    pub data: Vec<u8>,
    /// `application/pdf`, `application/json`, `application/xml`…
    pub content_type: String,
    /// The name the platform gives it (`Content-Disposition`).
    pub filename: Option<String>,
}

impl File {
    /// Its bytes as text: the JSON or the XML of a fiscal file.
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.data).into_owned()
    }

    /// Its JSON, for the files that are JSON.
    pub fn json<T: serde::de::DeserializeOwned>(&self) -> crate::Result<T> {
        serde_json::from_slice(&self.data).map_err(crate::Error::Decode)
    }
}

pub(crate) fn filename_of(disposition: &str) -> Option<String> {
    for part in disposition.split(';') {
        let part = part.trim();
        if let Some(v) = part.strip_prefix("filename*=UTF-8''") {
            return percent_encoding::percent_decode_str(v)
                .decode_utf8()
                .ok()
                .map(|s| s.into_owned());
        }
    }
    for part in disposition.split(';') {
        if let Some(v) = part.trim().strip_prefix("filename=") {
            return Some(v.trim_matches('"').to_string());
        }
    }
    None
}
