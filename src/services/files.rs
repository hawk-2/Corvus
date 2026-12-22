use std::pin::Pin;

use futures::Stream;
use lmspec::{
    common::v1::{ResourceKind, ResourceRef},
    files::v1::{download_file_response::Payload, file_service_server::FileService, *},
};
use tonic::{Request, Response, Status, Streaming};

use super::required;
use crate::{adapter::Adapter, blackbaud::models::extras::FileRow, mapping::files};

#[derive(Clone)]
pub struct FileRpc {
    adapter: Adapter,
}

impl FileRpc {
    pub fn new(adapter: Adapter) -> Self {
        Self { adapter }
    }

    async fn row(&self, reference: Option<&ResourceRef>) -> Result<FileRow, Status> {
        required(&self.adapter, reference, ResourceKind::File)?;
        let id = reference.map(|r| r.resource_id.as_str());
        self.adapter
            .upstream
            .files()
            .await?
            .into_iter()
            .find(|row| Some(row.download_id.to_string().as_str()) == id)
            .ok_or_else(|| Status::not_found("File not found"))
    }
}

#[tonic::async_trait]
impl FileService for FileRpc {
    async fn get_file(
        &self,
        request: Request<GetFileRequest>,
    ) -> Result<Response<GetFileResponse>, Status> {
        let row = self.row(request.into_inner().r#ref.as_ref()).await?;
        Ok(Response::new(GetFileResponse {
            file: Some(files::file(&self.adapter.identity, &row)),
        }))
    }

    type DownloadFileStream =
        Pin<Box<dyn Stream<Item = Result<DownloadFileResponse, Status>> + Send>>;

    async fn download_file(
        &self,
        request: Request<DownloadFileRequest>,
    ) -> Result<Response<Self::DownloadFileStream>, Status> {
        const CHUNK_SIZE: usize = 64 * 1024;
        let request = request.into_inner();
        let reference = request
            .r#ref
            .as_ref()
            .ok_or_else(|| Status::invalid_argument("Missing file reference"))?;
        required(&self.adapter, Some(reference), ResourceKind::File)?;
        let id = &reference.resource_id;
        let download = self.adapter.upstream.download(id).await?;
        let metadata = files::downloaded(&self.adapter.identity, id, &download);
        let bytes = download.bytes;
        if request.expected_etag.is_some()
            && request.expected_etag.as_deref()
                != metadata.metadata.as_ref().and_then(|m| m.etag.as_deref())
        {
            return Err(Status::aborted("File version changed"));
        }
        let offset = request.offset.unwrap_or_default();
        let size = bytes.len() as u64;
        let end = if let Some(length) = request.length {
            offset.checked_add(length)
        } else {
            Some(size)
        };
        let end = end
            .filter(|end| offset <= *end && *end <= size)
            .ok_or_else(|| Status::invalid_argument("Invalid file range"))?;
        let chunks = (offset as usize..end as usize)
            .step_by(CHUNK_SIZE)
            .map(move |start| {
                let stop = (start + CHUNK_SIZE).min(end as usize);
                Ok(DownloadFileResponse {
                    payload: Some(Payload::Chunk(FileChunk {
                        offset: start as u64,
                        data: bytes[start..stop].to_vec(),
                    })),
                })
            });
        let header = Ok(DownloadFileResponse {
            payload: Some(Payload::File(metadata)),
        });
        Ok(Response::new(Box::pin(futures::stream::iter(
            std::iter::once(header).chain(chunks),
        ))))
    }

    async fn upload_file(
        &self,
        _: Request<Streaming<UploadFileRequest>>,
    ) -> Result<Response<UploadFileResponse>, Status> {
        Err(Status::unimplemented("UploadFile"))
    }
}
