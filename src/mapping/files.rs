use lmspec::{
    common::v1::{FileReference, ResourceKind},
    files::v1::File,
};
use sha2::{Digest, Sha256};

use crate::{
    blackbaud::{models::extras::FileRow, session::Download},
    identity::Identity,
};

pub fn file(identity: &Identity, row: &FileRow) -> File {
    let digest = row
        .fixture_text
        .as_ref()
        .map(|text| Sha256::digest(text.as_bytes()));
    let mut metadata = identity.metadata(ResourceKind::File, row.download_id);
    metadata.etag = digest.as_ref().map(|digest| format!("{digest:x}"));
    File {
        metadata: Some(metadata),
        filename: row.friendly_file_name.clone(),
        media_type: row.media_type.clone(),
        size_bytes: row
            .size_bytes
            .or_else(|| row.fixture_text.as_ref().map(|text| text.len() as u64)),
        sha256: digest.map(|digest| digest.to_vec()),
    }
}

/// The record sent ahead of a file's bytes.
pub fn downloaded(identity: &Identity, id: &str, download: &Download) -> File {
    let digest = Sha256::digest(&download.bytes);
    let mut metadata = identity.metadata(ResourceKind::File, id);
    metadata.etag = Some(format!("{digest:x}"));
    File {
        metadata: Some(metadata),
        filename: download.name.clone(),
        media_type: download.media_type.clone(),
        size_bytes: Some(download.bytes.len() as u64),
        sha256: Some(digest.to_vec()),
    }
}

pub fn reference(identity: &Identity, row: &FileRow) -> FileReference {
    let file = file(identity, row);
    FileReference {
        r#ref: file.metadata.and_then(|m| m.r#ref),
        filename: file.filename,
        media_type: file.media_type,
        size_bytes: file.size_bytes,
        sha256: file.sha256,
    }
}
