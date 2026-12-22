use std::sync::Arc;

use corvus::{
    adapter::Adapter, blackbaud::session::FixtureUpstream, config::Config,
    services::classroom::ClassroomRpc,
};
use lmspec::{
    classroom::v1::{
        GetStudentAssignmentRequest, GetSubmissionRequest, ListStudentAssignmentsRequest,
        ListSubmissionsRequest, ProgressStatus, SubmissionStatus,
        classroom_service_server::ClassroomService,
    },
    common::v1::ResourceKind,
};
use tonic::{Code, Request};

#[tokio::test]
async fn detail_progress_overrides_center_and_resolves_submission() {
    let upstream = FixtureUpstream::from_json(include_str!("../fixtures/context.json")).unwrap();
    let adapter = Adapter::new(Config::fixture(), Arc::new(upstream)).unwrap();
    let assignment = adapter.identity.reference(ResourceKind::Assignment, 501);
    let rpc = ClassroomRpc::new(adapter.clone());
    let state = rpc
        .get_student_assignment(Request::new(GetStudentAssignmentRequest {
            assignment: Some(assignment.clone()),
            student: None,
        }))
        .await
        .unwrap()
        .into_inner()
        .student_assignment
        .unwrap();
    assert_eq!(
        state.student,
        Some(adapter.identity.reference(ResourceKind::User, 7))
    );
    assert_eq!(state.progress, ProgressStatus::Completed as i32);
    assert_eq!(state.missing, Some(false));
    assert_eq!(state.late, Some(true));
    assert!(state.completed_at.is_none());

    let submission = rpc
        .get_submission(Request::new(GetSubmissionRequest {
            r#ref: state.latest_submission,
        }))
        .await
        .unwrap()
        .into_inner()
        .submission
        .unwrap();
    assert_eq!(submission.assignment, Some(assignment.clone()));
    assert_eq!(submission.author, state.student);
    assert_eq!(submission.status, SubmissionStatus::Submitted as i32);
    assert!(submission.attempt.is_none());
    let submissions = rpc
        .list_submissions(Request::new(ListSubmissionsRequest {
            assignment: Some(assignment.clone()),
            statuses: vec![SubmissionStatus::Submitted as i32],
            ..Default::default()
        }))
        .await
        .unwrap()
        .into_inner()
        .submissions;
    assert_eq!(submissions.len(), 1);

    let missing = rpc
        .list_student_assignments(Request::new(ListStudentAssignmentsRequest {
            assignment: Some(assignment),
            missing: Some(true),
            ..Default::default()
        }))
        .await
        .unwrap()
        .into_inner()
        .student_assignments;
    assert_eq!(missing.len(), 1);
    assert_eq!(
        missing[0].student,
        Some(adapter.identity.reference(ResourceKind::User, 8))
    );
    assert_eq!(missing[0].progress, ProgressStatus::Unspecified as i32);
}

#[tokio::test]
async fn stale_missing_and_graded_only_status_do_not_supply_progress() {
    let upstream = FixtureUpstream::from_json(include_str!("../fixtures/context.json")).unwrap();
    let adapter = Adapter::new(Config::fixture(), Arc::new(upstream)).unwrap();
    let rpc = ClassroomRpc::new(adapter.clone());
    for id in [503, 504] {
        let state = rpc
            .get_student_assignment(Request::new(GetStudentAssignmentRequest {
                assignment: Some(adapter.identity.reference(ResourceKind::Assignment, id)),
                student: None,
            }))
            .await
            .unwrap()
            .into_inner()
            .student_assignment
            .unwrap();
        assert_eq!(state.progress, ProgressStatus::Unspecified as i32);
        assert_eq!(state.missing, None);
        assert!(state.latest_submission.is_none());
    }
    let mut foreign = adapter.identity.reference(ResourceKind::Assignment, 501);
    foreign.instance_id = "another-instance".into();
    let error = rpc
        .get_student_assignment(Request::new(GetStudentAssignmentRequest {
            assignment: Some(foreign),
            student: None,
        }))
        .await
        .unwrap_err();
    assert_eq!(error.code(), Code::InvalidArgument);
}

#[test]
fn work_the_student_marked_complete_counts_when_due_today_or_overdue() {
    let adapter = Adapter::new(
        Config::fixture(),
        Arc::new(FixtureUpstream::from_json(include_str!("../fixtures/context.json")).unwrap()),
    )
    .unwrap();
    let progress = |bucket: &str, status: i64, missing: bool| {
        let row = serde_json::from_value(serde_json::json!({
            "StudentUserId": 7,
            "AssignmentIndexId": 501,
            "AssignmentGrade": {"MissingInd": missing},
            "CenterStatus": status,
            "CenterBucket": bucket,
        }))
        .unwrap();
        corvus::mapping::classroom::student_assignment(
            &adapter.identity,
            &row,
            None,
            false,
            chrono_tz::America::New_York,
        )
        .progress
    };
    let completed = ProgressStatus::Completed as i32;
    let unspecified = ProgressStatus::Unspecified as i32;
    for bucket in ["DueToday", "Overdue", "DueTomorrow"] {
        assert_eq!(progress(bucket, 1, false), completed, "{bucket}");
    }
    // Stale values, and anything the teacher flagged, still say nothing.
    assert_eq!(progress("DueToday", 0, false), unspecified);
    assert_eq!(progress("Overdue", -1, false), unspecified);
    assert_eq!(progress("Overdue", 1, true), unspecified);
    assert_eq!(progress("Missing", 1, false), unspecified);
}
