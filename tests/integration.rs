use std::sync::Arc;

use corvus::{
    adapter::Adapter,
    blackbaud::session::FixtureUpstream,
    config::Config,
    services::{academic::AcademicRpc, provider::ProviderRpc},
};

use lmspec::{
    academic::v1::{ListSectionsRequest, academic_service_server::AcademicService},
    provider::v1::{GetProviderInfoRequest, provider_service_server::ProviderService},
};

use tonic::Request;

fn adapter() -> Adapter {
    let config = Config::new("test-school", "https://example.invalid", "America/New_York").unwrap();

    let upstream = FixtureUpstream::from_json(include_str!("../fixtures/context.json")).unwrap();

    Adapter::new(config, Arc::new(upstream)).unwrap()
}

#[tokio::test]
async fn provider_discovery() {
    let service = ProviderRpc::new(adapter());

    let response = service
        .get_provider_info(Request::new(GetProviderInfoRequest {}))
        .await
        .unwrap()
        .into_inner();

    assert_eq!(response.provider.unwrap().id, "blackbaud",);

    assert_eq!(response.adapter.unwrap().name, "Corvus",);
}

#[tokio::test]
async fn list_academic_sections() {
    let service = AcademicRpc::new(adapter());

    let response = service
        .list_sections(Request::new(ListSectionsRequest::default()))
        .await
        .unwrap()
        .into_inner();

    assert_eq!(response.sections.len(), 3);

    assert_eq!(response.page.unwrap().total_size, Some(3),);

    assert!(
        response
            .sections
            .iter()
            .all(|section| section.course.is_some())
    );
}

#[tokio::test]
async fn rejects_unsupported_filters() {
    let service = AcademicRpc::new(adapter());

    let request = ListSectionsRequest {
        archived: Some(true),
        ..Default::default()
    };

    let error = service
        .list_sections(Request::new(request))
        .await
        .unwrap_err();

    assert_eq!(error.code(), tonic::Code::InvalidArgument,);
}
