use std::sync::Arc;

use corvus::{
    adapter::Adapter, blackbaud::session::FixtureUpstream, config::Config, services::router,
};
use lmspec::{
    academic::v1::{academic_service_client::AcademicServiceClient, *},
    assessment::v1::{assessment_service_client::AssessmentServiceClient, *},
    classroom::v1::{classroom_service_client::ClassroomServiceClient, *},
    common::v1::{PageRequest, content_block::Block},
    files::v1::{file_service_client::FileServiceClient, *},
    provider::v1::{provider_service_client::ProviderServiceClient, *},
};
use sha2::{Digest, Sha256};
use tokio::{net::TcpListener, sync::oneshot};
use tokio_stream::wrappers::TcpListenerStream;
use tonic::Code;

#[tokio::test]
async fn fixture_resources_round_trip_over_grpc() {
    let fixture = FixtureUpstream::from_json(include_str!("../fixtures/context.json")).unwrap();
    let adapter = Adapter::new(Config::fixture(), Arc::new(fixture)).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let (shutdown, stop) = oneshot::channel();
    let server = tokio::spawn(router(adapter).unwrap().serve_with_incoming_shutdown(
        TcpListenerStream::new(listener),
        async {
            let _ = stop.await;
        },
    ));

    let mut provider = ProviderServiceClient::connect(endpoint.clone())
        .await
        .unwrap();
    let mut academic = AcademicServiceClient::connect(endpoint.clone())
        .await
        .unwrap();
    let mut classroom = ClassroomServiceClient::connect(endpoint.clone())
        .await
        .unwrap();
    let mut assessment = AssessmentServiceClient::connect(endpoint.clone())
        .await
        .unwrap();
    let mut files = FileServiceClient::connect(endpoint).await.unwrap();

    let provider_info = provider
        .get_provider_info(GetProviderInfoRequest {})
        .await
        .unwrap()
        .into_inner();
    assert_eq!(provider_info.provider.unwrap().id, "blackbaud");
    let capabilities = provider
        .get_capabilities(GetCapabilitiesRequest::default())
        .await
        .unwrap()
        .into_inner()
        .capabilities
        .unwrap()
        .methods;
    let list = capabilities
        .iter()
        .find(|m| m.method.ends_with("/ListAssignments"))
        .unwrap();
    assert_eq!(list.support, SupportLevel::Partial as i32);
    assert_eq!(
        list.supported_filters.as_ref().unwrap().paths,
        ["section", "kinds"]
    );
    let write = capabilities
        .iter()
        .find(|m| m.method.ends_with("/CreateAssignment"))
        .unwrap();
    assert_eq!(write.support, SupportLevel::Unsupported as i32);

    let courses = academic
        .list_courses(ListCoursesRequest::default())
        .await
        .unwrap()
        .into_inner()
        .courses;
    let sections = academic
        .list_sections(ListSectionsRequest::default())
        .await
        .unwrap()
        .into_inner()
        .sections;
    let first = &sections[0];
    let section = first.metadata.as_ref().unwrap().r#ref.clone();
    assert!(
        courses
            .iter()
            .any(|course| first.course == course.metadata.as_ref().unwrap().r#ref)
    );
    assert_eq!(
        academic
            .get_course(GetCourseRequest {
                r#ref: first.course.clone()
            })
            .await
            .unwrap()
            .into_inner()
            .course
            .unwrap()
            .title,
        first.title
    );
    assert_eq!(
        academic
            .get_section(GetSectionRequest {
                r#ref: section.clone()
            })
            .await
            .unwrap()
            .into_inner()
            .section
            .unwrap()
            .title,
        first.title
    );
    let user = academic
        .get_current_user(GetCurrentUserRequest {})
        .await
        .unwrap()
        .into_inner()
        .user
        .unwrap();
    let student = user.metadata.unwrap().r#ref;
    assert_eq!(
        academic
            .get_user(GetUserRequest {
                r#ref: student.clone()
            })
            .await
            .unwrap()
            .into_inner()
            .user
            .unwrap()
            .display_name,
        user.display_name
    );
    let enrollments = academic
        .list_enrollments(ListEnrollmentsRequest {
            section: section.clone(),
            user: student.clone(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_inner()
        .enrollments;
    assert_eq!(enrollments.len(), 1);
    assert_eq!(
        academic
            .get_enrollment(GetEnrollmentRequest {
                r#ref: enrollments[0].metadata.as_ref().unwrap().r#ref.clone()
            })
            .await
            .unwrap()
            .into_inner()
            .enrollment
            .unwrap()
            .user,
        student
    );
    let terms = academic
        .list_terms(ListTermsRequest::default())
        .await
        .unwrap()
        .into_inner()
        .terms;
    assert_eq!(
        academic
            .get_term(GetTermRequest {
                r#ref: terms[0].metadata.as_ref().unwrap().r#ref.clone()
            })
            .await
            .unwrap()
            .into_inner()
            .term
            .unwrap()
            .kind,
        TermKind::GradingPeriod as i32
    );

    let assignments = classroom
        .list_assignments(ListAssignmentsRequest {
            section: section.clone(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_inner()
        .assignments;
    assert_eq!(assignments.len(), 2);
    let assignment = assignments[0].metadata.as_ref().unwrap().r#ref.clone();
    assert_eq!(
        classroom
            .get_assignment(GetAssignmentRequest {
                r#ref: assignment.clone()
            })
            .await
            .unwrap()
            .into_inner()
            .assignment
            .unwrap()
            .section,
        section
    );
    let states = classroom
        .list_student_assignments(ListStudentAssignmentsRequest {
            section: section.clone(),
            student: student.clone(),
            assignment: assignment.clone(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_inner()
        .student_assignments;
    assert_eq!(states.len(), 1);
    assert_eq!(states[0].assignment, assignment);
    let grades = assessment
        .list_grades(ListGradesRequest::default())
        .await
        .unwrap()
        .into_inner()
        .grades;
    assert_eq!(grades.len(), 3);
    let earned: Vec<_> = grades
        .into_iter()
        .filter_map(|grade| match grade.value?.value? {
            grade_value::Value::Points(points) => Some(points.earned),
            _ => None,
        })
        .collect();
    assert_eq!(earned, [12.0, 0.0]);
    let grade = assessment
        .get_grade(GetGradeRequest {
            r#ref: states[0].grade.clone(),
        })
        .await
        .unwrap()
        .into_inner()
        .grade
        .unwrap();
    assert_eq!(grade.student, student);
    assert_eq!(grade.section, section);
    assert_eq!(grade.assignment, assignment);

    let topics = classroom
        .list_topics(ListTopicsRequest {
            section: section.clone(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_inner()
        .topics;
    assert_eq!(topics[1].parent, topics[0].metadata.as_ref().unwrap().r#ref);
    let materials = classroom
        .list_materials(ListMaterialsRequest {
            topic: topics[1].metadata.as_ref().unwrap().r#ref.clone(),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_inner()
        .materials;
    let Some(Block::File(file_ref)) = &materials[0].content.as_ref().unwrap().blocks[0].block
    else {
        panic!("Missing file reference")
    };
    let file = files
        .get_file(GetFileRequest {
            r#ref: file_ref.r#ref.clone(),
        })
        .await
        .unwrap()
        .into_inner()
        .file
        .unwrap();
    assert_eq!(file.sha256, file_ref.sha256);
    assert_eq!(
        file.sha256,
        Some(Sha256::digest(b"Synthetic sequence worksheet.\n").to_vec())
    );
    let mut download = files
        .download_file(DownloadFileRequest {
            r#ref: file_ref.r#ref.clone(),
            offset: Some(10),
            length: Some(8),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_inner();
    assert!(matches!(
        download.message().await.unwrap().unwrap().payload,
        Some(download_file_response::Payload::File(_))
    ));
    let Some(download_file_response::Payload::Chunk(chunk)) =
        download.message().await.unwrap().unwrap().payload
    else {
        panic!("Missing file chunk")
    };
    assert_eq!(
        (chunk.offset, chunk.data.as_slice()),
        (10, &b"sequence"[..])
    );
    assert!(download.message().await.unwrap().is_none());
    let bad_range = files
        .download_file(DownloadFileRequest {
            r#ref: file_ref.r#ref.clone(),
            offset: Some(u64::MAX),
            length: Some(2),
            ..Default::default()
        })
        .await
        .unwrap_err();
    assert_eq!(bad_range.code(), Code::InvalidArgument);
    let announcements = classroom
        .list_announcements(ListAnnouncementsRequest {
            section,
            ..Default::default()
        })
        .await
        .unwrap()
        .into_inner()
        .announcements;
    assert_eq!(announcements[0].title.as_deref(), Some("Workshop"));
    assert_eq!(
        classroom
            .create_assignment(CreateAssignmentRequest::default())
            .await
            .unwrap_err()
            .code(),
        Code::Unimplemented
    );
    assert_eq!(
        assessment
            .list_rubrics(ListRubricsRequest::default())
            .await
            .unwrap_err()
            .code(),
        Code::Unimplemented
    );
    assert_eq!(
        classroom
            .list_assignments(ListAssignmentsRequest {
                publication_statuses: vec![PublicationStatus::Published as i32],
                ..Default::default()
            })
            .await
            .unwrap_err()
            .code(),
        Code::InvalidArgument
    );

    let first_page = classroom
        .list_assignments(ListAssignmentsRequest {
            page: Some(PageRequest {
                allow_partial_results: None,
                page_size: Some(2),
                page_token: None,
            }),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_inner();
    let next = first_page.page.unwrap().next_page_token;
    assert_eq!(first_page.assignments.len(), 2);
    assert!(next.is_some());
    let next_page = PageRequest {
        allow_partial_results: None,
        page_size: Some(2),
        page_token: next,
    };
    let second_page = classroom
        .list_assignments(ListAssignmentsRequest {
            page: Some(next_page.clone()),
            ..Default::default()
        })
        .await
        .unwrap()
        .into_inner();
    assert_eq!(second_page.assignments.len(), 2);
    assert!(second_page.page.unwrap().next_page_token.is_none());
    assert_eq!(
        classroom
            .list_assignments(ListAssignmentsRequest {
                page: Some(next_page.clone()),
                kinds: vec![AssignmentKind::Homework as i32],
                ..Default::default()
            })
            .await
            .unwrap_err()
            .code(),
        Code::InvalidArgument
    );
    assert_eq!(
        academic
            .list_sections(ListSectionsRequest {
                page: Some(next_page),
                ..Default::default()
            })
            .await
            .unwrap_err()
            .code(),
        Code::InvalidArgument
    );
    for page in [
        PageRequest {
            allow_partial_results: None,
            page_size: Some(0),
            page_token: None,
        },
        PageRequest {
            allow_partial_results: None,
            page_size: Some(1001),
            page_token: None,
        },
        PageRequest {
            allow_partial_results: None,
            page_size: None,
            page_token: Some("malformed".into()),
        },
    ] {
        assert_eq!(
            classroom
                .list_assignments(ListAssignmentsRequest {
                    page: Some(page),
                    ..Default::default()
                })
                .await
                .unwrap_err()
                .code(),
            Code::InvalidArgument
        );
    }
    let empty = classroom
        .list_assignments(ListAssignmentsRequest {
            kinds: vec![AssignmentKind::Quiz as i32],
            ..Default::default()
        })
        .await
        .unwrap()
        .into_inner();
    assert!(empty.assignments.is_empty());
    assert_eq!(empty.page.unwrap().total_size, Some(0));

    drop((provider, academic, classroom, assessment, files));
    shutdown.send(()).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(3), server)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn authenticated_router_rejects_missing_or_wrong_local_credentials() {
    let fixture = FixtureUpstream::from_json(include_str!("../fixtures/context.json")).unwrap();
    let adapter = Adapter::new(Config::fixture(), Arc::new(fixture)).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let (shutdown, stop) = oneshot::channel();
    let synthetic_token = uuid::Uuid::new_v4().simple().to_string();
    let router =
        corvus::services::authenticated_router(adapter, synthetic_token.clone().into()).unwrap();
    let server = tokio::spawn(router.serve_with_incoming_shutdown(
        TcpListenerStream::new(listener),
        async {
            let _ = stop.await;
        },
    ));
    let mut client = AcademicServiceClient::connect(endpoint).await.unwrap();
    assert_eq!(
        client
            .list_sections(ListSectionsRequest::default())
            .await
            .unwrap_err()
            .code(),
        Code::Unauthenticated
    );
    let mut request = tonic::Request::new(ListSectionsRequest::default());
    request
        .metadata_mut()
        .insert("authorization", "Bearer incorrect".parse().unwrap());
    assert_eq!(
        client.list_sections(request).await.unwrap_err().code(),
        Code::Unauthenticated
    );
    let mut request = tonic::Request::new(ListSectionsRequest::default());
    request.metadata_mut().insert(
        "authorization",
        format!("Bearer {synthetic_token}").parse().unwrap(),
    );
    assert!(
        !client
            .list_sections(request)
            .await
            .unwrap()
            .into_inner()
            .sections
            .is_empty()
    );
    drop(client);
    shutdown.send(()).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(3), server)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}
