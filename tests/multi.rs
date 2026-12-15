use corvus::{config::Config, services::multi};
use lmspec::{
    academic::v1::{ListSectionsRequest, academic_service_client::AcademicServiceClient},
    authorization::encode,
    common::v1::{AuthorizationPackage, PageRequest, authorization_package::Credential},
};
use tokio_stream::wrappers::TcpListenerStream;
use tonic::{Code, Request};

#[tokio::test]
async fn interleaved_users_and_continuations() {
    let config = Config::fixture();
    let id = config.instance_id.clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        tonic::transport::Server::builder()
            .serve_with_incoming(
                multi::service(config, true),
                TcpListenerStream::new(listener),
            )
            .await
            .unwrap()
    });
    let client = AcademicServiceClient::connect(endpoint).await.unwrap();
    let call = |subject: &str, limit, page_token| {
        let mut client = client.clone();
        let header = encode(&AuthorizationPackage {
            instance_id: id.clone(),
            credential: Some(Credential::FixtureSubject(subject.into())),
        });
        let mut req = Request::new(ListSectionsRequest {
            page: Some(PageRequest {
                allow_partial_results: None,
                page_size: Some(limit),
                page_token,
            }),
            ..Default::default()
        });
        req.metadata_mut()
            .insert("authorization", header.parse().unwrap());
        async move { client.list_sections(req).await }
    };
    let (a, b) = tokio::join!(call("Alice", 100, None), call("Bob", 100, None));
    for (result, own, other) in [(a, "Alice", "Bob"), (b, "Bob", "Alice")] {
        let rows = result.unwrap().into_inner().sections;
        assert!(rows.iter().any(|s| s.title == own));
        assert!(!rows.iter().any(|s| s.title == other));
    }
    let token = call("Alice", 1, None)
        .await
        .unwrap()
        .into_inner()
        .page
        .unwrap()
        .next_page_token
        .unwrap();
    assert_eq!(
        call("Bob", 1, Some(token.clone()))
            .await
            .unwrap_err()
            .code(),
        Code::InvalidArgument
    );
    call("Alice", 1, Some(token)).await.unwrap();
    let mut bad = Request::new(ListSectionsRequest::default());
    bad.metadata_mut()
        .insert("authorization", "LMSpec invalid".parse().unwrap());
    assert_eq!(
        client.clone().list_sections(bad).await.unwrap_err().code(),
        Code::Unauthenticated
    );
    task.abort();
}

#[tokio::test]
async fn live_requests_require_an_unambiguous_school_credential() {
    let config = Config::fixture();
    let id = config.instance_id.clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        tonic::transport::Server::builder()
            .serve_with_incoming(
                multi::service(config, false),
                TcpListenerStream::new(listener),
            )
            .await
            .unwrap()
    });
    let mut client = AcademicServiceClient::connect(endpoint).await.unwrap();

    let fixture = encode(&AuthorizationPackage {
        instance_id: id.clone(),
        credential: Some(Credential::FixtureSubject("Alice".into())),
    });
    let wrong = encode(&AuthorizationPackage {
        instance_id: id,
        credential: Some(Credential::GoogleAccessToken("sample".into())),
    });
    for headers in [vec![], vec![&fixture], vec![&wrong], vec![&wrong, &fixture]] {
        let mut req = Request::new(ListSectionsRequest::default());
        for header in headers {
            req.metadata_mut()
                .append("authorization", header.parse().unwrap());
        }
        assert_eq!(
            client.list_sections(req).await.unwrap_err().code(),
            Code::Unauthenticated
        );
    }
    task.abort();
}
