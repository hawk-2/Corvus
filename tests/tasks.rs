use std::sync::Arc;

use corvus::{
    adapter::Adapter, blackbaud::session::FixtureUpstream, config::Config, services::router,
};
use lmspec::{
    classroom::v1::{
        ProgressStatus, UpdateStudentProgressRequest,
        classroom_service_client::ClassroomServiceClient,
    },
    common::v1::{PageRequest, ResourceKind},
    provider::v1::{
        GetCapabilitiesRequest, SupportLevel, provider_service_client::ProviderServiceClient,
    },
    tasks::v1::{task_service_client::TaskServiceClient, *},
};
use tokio::{net::TcpListener, sync::oneshot};
use tokio_stream::wrappers::TcpListenerStream;
use tonic::Code;

#[tokio::test]
async fn fixture_task_lifecycle_and_student_progress_over_grpc() {
    let upstream = FixtureUpstream::from_json(include_str!("../fixtures/context.json")).unwrap();
    let adapter = Adapter::new(Config::fixture(), Arc::new(upstream)).unwrap();
    let identity = adapter.identity.clone();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let (shutdown, stop) = oneshot::channel();
    let server = tokio::spawn(router(adapter).unwrap().serve_with_incoming_shutdown(
        TcpListenerStream::new(listener),
        async {
            let _ = stop.await;
        },
    ));
    let mut tasks = TaskServiceClient::connect(endpoint.clone()).await.unwrap();
    let mut classroom = ClassroomServiceClient::connect(endpoint.clone())
        .await
        .unwrap();
    let mut provider = ProviderServiceClient::connect(endpoint).await.unwrap();

    let caps = provider
        .get_capabilities(GetCapabilitiesRequest::default())
        .await
        .unwrap()
        .into_inner()
        .capabilities
        .unwrap()
        .methods;
    let create = caps
        .iter()
        .find(|method| method.method.ends_with("/CreatePersonalTask"))
        .unwrap();
    assert_eq!(create.support, SupportLevel::Partial as i32);
    assert_eq!(create.supports_idempotency, Some(false));
    assert!(
        create
            .writable_fields
            .as_ref()
            .unwrap()
            .paths
            .contains(&"title".into())
    );

    let mut created = Vec::new();
    for title in ["Read chapter", "Review notes"] {
        let task = tasks
            .create_personal_task(CreatePersonalTaskRequest {
                personal_task: Some(PersonalTask {
                    title: title.into(),
                    ..Default::default()
                }),
                request_id: None,
            })
            .await
            .unwrap()
            .into_inner()
            .personal_task
            .unwrap();
        assert_eq!(task.owner, Some(identity.reference(ResourceKind::User, 7)));
        created.push(task);
    }
    let request = |page_token| ListPersonalTasksRequest {
        page: Some(PageRequest {
            allow_partial_results: None,
            page_size: Some(1),
            page_token,
        }),
        ..Default::default()
    };
    let first = tasks
        .list_personal_tasks(request(None))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(first.personal_tasks.len(), 1);
    let token = first.page.unwrap().next_page_token;
    assert!(token.is_some());
    let second = tasks
        .list_personal_tasks(request(token))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(second.personal_tasks[0].title, "Review notes");

    let mut task = created.remove(0);
    let reference = task.metadata.as_ref().unwrap().r#ref.clone();
    task.title = "Read chapter 2".into();
    task.progress = ProgressStatus::Completed as i32;
    let task = tasks
        .update_personal_task(UpdatePersonalTaskRequest {
            personal_task: Some(task),
            update_mask: Some(prost_types::FieldMask {
                paths: vec!["title".into(), "progress".into()],
            }),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_inner()
        .personal_task
        .unwrap();
    assert_eq!(task.title, "Read chapter 2");
    assert_eq!(task.progress, ProgressStatus::Completed as i32);
    let found = tasks
        .get_personal_task(GetPersonalTaskRequest {
            r#ref: reference.clone(),
        })
        .await
        .unwrap()
        .into_inner()
        .personal_task
        .unwrap();
    assert_eq!(found.title, task.title);
    let mut wrong = reference.clone().unwrap();
    wrong.instance_id = "elsewhere".into();
    assert_eq!(
        tasks
            .get_personal_task(GetPersonalTaskRequest { r#ref: Some(wrong) })
            .await
            .unwrap_err()
            .code(),
        Code::InvalidArgument
    );
    assert_eq!(
        tasks
            .delete_personal_task(DeletePersonalTaskRequest {
                r#ref: reference.clone(),
                expected_etag: Some("stale".into()),
                ..Default::default()
            })
            .await
            .unwrap_err()
            .code(),
        Code::Unimplemented
    );
    tasks
        .delete_personal_task(DeletePersonalTaskRequest {
            r#ref: reference.clone(),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(
        tasks
            .get_personal_task(GetPersonalTaskRequest { r#ref: reference })
            .await
            .unwrap_err()
            .code(),
        Code::NotFound
    );

    let update = |id| UpdateStudentProgressRequest {
        r#ref: Some(identity.reference(ResourceKind::StudentAssignment, id)),
        progress: ProgressStatus::InProgress as i32,
        ..Default::default()
    };
    assert_eq!(
        classroom
            .update_student_progress(update("501:8"))
            .await
            .unwrap_err()
            .code(),
        Code::PermissionDenied
    );
    let updated = classroom
        .update_student_progress(update("501:7"))
        .await
        .unwrap()
        .into_inner()
        .student_assignment
        .unwrap();
    assert_eq!(updated.progress, ProgressStatus::InProgress as i32);
    let retrieved = classroom
        .get_student_assignment(lmspec::classroom::v1::GetStudentAssignmentRequest {
            assignment: updated.assignment,
            student: updated.student,
        })
        .await
        .unwrap()
        .into_inner()
        .student_assignment
        .unwrap();
    assert_eq!(retrieved.progress, ProgressStatus::InProgress as i32);

    drop((tasks, classroom, provider));
    shutdown.send(()).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(3), server)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}
