pub mod academic;
pub mod assessment;
pub mod classroom;
pub mod files;
pub mod provider;
pub mod sync;
pub mod tasks;

use lmspec::common::v1::{ResourceKind, ResourceMetadata, ResourceRef};
use tonic::Status;

use crate::adapter::Adapter;

fn validate(
    adapter: &Adapter,
    reference: Option<&ResourceRef>,
    kind: ResourceKind,
) -> Result<(), Status> {
    if let Some(reference) = reference {
        adapter.identity.validate(reference, kind)?;
    }
    Ok(())
}

fn required(
    adapter: &Adapter,
    reference: Option<&ResourceRef>,
    kind: ResourceKind,
) -> Result<(), Status> {
    validate(
        adapter,
        Some(reference.ok_or_else(|| Status::invalid_argument("Missing resource reference"))?),
        kind,
    )
}

fn matches_ref(filter: Option<&ResourceRef>, value: Option<&ResourceRef>) -> bool {
    filter.is_none() || filter == value
}

fn matches_enum(filters: &[i32], value: i32) -> bool {
    filters.is_empty() || filters.contains(&value)
}

fn validate_enums<E: TryFrom<i32>>(filters: &[i32]) -> Result<(), Status> {
    if filters.iter().any(|value| E::try_from(*value).is_err()) {
        return Err(Status::invalid_argument("Unrecognized enum filter"));
    }
    Ok(())
}

fn reference(metadata: &Option<ResourceMetadata>) -> Option<&ResourceRef> {
    metadata.as_ref()?.r#ref.as_ref()
}

macro_rules! list_page {
    ($adapter:expr, $method:literal, $query:ident, $items:expr) => {{
        let page = $query.page.take();
        let items = $items
            .into_iter()
            .map(|item| {
                let id = super::reference(&item.metadata)
                    .ok_or_else(|| tonic::Status::internal("Missing mapped resource identity"))?
                    .resource_id
                    .clone();
                Ok((id, item))
            })
            .collect::<Result<Vec<_>, tonic::Status>>()?;
        crate::pagination::page($adapter, $method, &$query, page, items)?
    }};
}
use list_page;

macro_rules! unsupported {
    ($method:literal) => {
        Err(tonic::Status::unimplemented($method))
    };
}
use unsupported;

pub fn router(adapter: Adapter) -> anyhow::Result<tonic::transport::server::Router> {
    anyhow::ensure!(
        adapter.upstream.fixture(),
        "An institutional upstream requires gRPC authentication"
    );
    Ok(build_router(adapter, |_| Ok(()))?)
}

pub fn authenticated_router(
    adapter: Adapter,
    token: secrecy::SecretString,
) -> anyhow::Result<tonic::transport::server::Router> {
    use secrecy::ExposeSecret;
    use sha2::{Digest, Sha256};

    let token = token.expose_secret();
    anyhow::ensure!(
        token.len() >= 32 && token.bytes().all(|c| c.is_ascii_graphic()),
        "Invalid local gRPC credential"
    );
    let expected = Sha256::digest(token.as_bytes());
    Ok(build_router(adapter, move |metadata| {
        let bearer = metadata
            .get("authorization")
            .and_then(|header| header.as_bytes().strip_prefix(b"Bearer "));
        let permitted = bearer.is_some_and(|provided| {
            Sha256::digest(provided)
                .iter()
                .zip(expected.iter())
                .fold(0, |difference, (a, b)| difference | (a ^ b))
                == 0
        });
        if !permitted {
            return Err(Status::unauthenticated("Local gRPC authorization required"));
        }
        Ok(())
    })?)
}

fn build_router(
    adapter: Adapter,
    authorization: impl Fn(&tonic::metadata::MetadataMap) -> Result<(), Status>
    + Clone
    + Send
    + Sync
    + 'static,
) -> Result<tonic::transport::server::Router, tonic_reflection::server::Error> {
    Ok(tonic::transport::Server::builder().add_routes(build_routes(adapter, authorization)?))
}

fn build_routes(
    adapter: Adapter,
    authorization: impl Fn(&tonic::metadata::MetadataMap) -> Result<(), Status>
    + Clone
    + Send
    + Sync
    + 'static,
) -> Result<tonic::service::Routes, tonic_reflection::server::Error> {
    use lmspec::{
        academic::v1::academic_service_server::AcademicServiceServer,
        assessment::v1::assessment_service_server::AssessmentServiceServer,
        classroom::v1::classroom_service_server::ClassroomServiceServer,
        files::v1::file_service_server::FileServiceServer,
        provider::v1::provider_service_server::ProviderServiceServer,
        tasks::v1::task_service_server::TaskServiceServer,
    };

    let mut reflection = tonic_reflection::server::Builder::configure()
        .register_encoded_file_descriptor_set(lmspec::FILE_DESCRIPTOR_SET);
    for service in provider::service_names() {
        reflection = reflection.with_service_name(service);
    }
    let interceptor = move |request: tonic::Request<()>| {
        authorization(request.metadata())?;
        Ok(request)
    };
    Ok(tonic::service::Routes::new(reflection.build_v1()?)
        .add_service(ProviderServiceServer::with_interceptor(
            provider::ProviderRpc::new(adapter.clone()),
            interceptor.clone(),
        ))
        .add_service(AcademicServiceServer::with_interceptor(
            academic::AcademicRpc::new(adapter.clone()),
            interceptor.clone(),
        ))
        .add_service(ClassroomServiceServer::with_interceptor(
            classroom::ClassroomRpc::new(adapter.clone()),
            interceptor.clone(),
        ))
        .add_service(AssessmentServiceServer::with_interceptor(
            assessment::AssessmentRpc::new(adapter.clone()),
            interceptor.clone(),
        ))
        .add_service(FileServiceServer::with_interceptor(
            files::FileRpc::new(adapter.clone()),
            interceptor.clone(),
        ))
        .add_service(TaskServiceServer::with_interceptor(
            tasks::TaskRpc::new(adapter),
            interceptor,
        )))
}

pub mod multi;
