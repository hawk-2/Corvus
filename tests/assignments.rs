use chrono::{DateTime, Utc};
use chrono_tz::{America::New_York, Asia::Tokyo};
use corvus::{
    blackbaud::models::classroom::AssignmentDetail,
    identity::Identity,
    mapping::{classroom::assignment, time::timestamp},
};
use lmspec::{
    classroom::v1::{AssignmentKind, SubmissionMethod},
    common::v1::{ResourceKind, TextFormat, content_block::Block},
};
use serde_json::json;

fn utc_seconds(value: &str) -> i64 {
    value.parse::<DateTime<Utc>>().unwrap().timestamp()
}

#[test]
fn timestamps_distinguish_local_time_offsets_and_dst_boundaries() {
    let local = Some("11/2/2026 9:00 AM");
    assert_eq!(
        timestamp(local, New_York).unwrap().seconds,
        utc_seconds("2026-11-02T14:00:00Z"),
    );
    assert_eq!(
        timestamp(local, Tokyo).unwrap().seconds,
        utc_seconds("2026-11-02T00:00:00Z"),
    );
    assert_eq!(
        timestamp(Some("2026-11-01T01:30:00-04:00"), Tokyo)
            .unwrap()
            .seconds,
        utc_seconds("2026-11-01T05:30:00Z"),
    );
    for value in [
        None,
        Some("11/1/2026 1:30 AM"),
        Some("3/8/2026 2:30 AM"),
        Some("11/2/2026"),
        Some("2026-11-02"),
        Some("invalid"),
    ] {
        assert_eq!(timestamp(value, New_York), None, "{value:?}");
    }
}

#[test]
fn assignment_uses_index_identity_and_preserves_rich_text_and_zero_points() {
    let identity = Identity::new("corvus-fixture").unwrap();
    let row: AssignmentDetail = serde_json::from_value(json!({
        "AssignmentIndexId": "501",
        "AssignmentId": 901,
        "SectionId": "101",
        "ShortDescription": "Patterns",
        "LongDescription": "<p>Identify the <strong>pattern</strong>.</p>",
        "AssignmentType": "Homework",
        "DueDate": "11/2/2026 9:00 AM",
        "MaxPoints": "0",
        "Major": 0,
        "DropboxInd": 1,
        "DownloadItems": [{"DownloadId": "801", "FriendlyFileName": "patterns.txt"}]
    }))
    .unwrap();
    let mapped = assignment(&identity, row, New_York).unwrap();
    assert_eq!(
        mapped.metadata.unwrap().r#ref,
        Some(identity.reference(ResourceKind::Assignment, 501))
    );
    assert_eq!(
        mapped.section,
        Some(identity.reference(ResourceKind::Section, 101))
    );
    assert_eq!(mapped.kind, AssignmentKind::Homework as i32);
    assert_eq!(mapped.provider_kind.as_deref(), Some("Homework"));
    assert_eq!(
        mapped.due_at.unwrap().seconds,
        utc_seconds("2026-11-02T14:00:00Z")
    );
    let grading = mapped.grading_policy.unwrap();
    assert_eq!(grading.maximum_points, Some(0.0));
    assert_eq!(grading.major, Some(false));
    let submission = mapped.submission_policy.unwrap();
    assert_eq!(submission.required, None);
    assert_eq!(submission.methods, vec![SubmissionMethod::File as i32]);

    let instructions = mapped.instructions.unwrap();
    assert!(matches!(
        &instructions.blocks[0].block,
        Some(Block::Text(text))
            if text.format == TextFormat::Html as i32
                && text.body == "<p>Identify the <strong>pattern</strong>.</p>"
    ));
    assert!(matches!(
        &instructions.blocks[1].block,
        Some(Block::File(file)) if file.r#ref == Some(identity.reference(ResourceKind::File, 801))
    ));
}

#[test]
fn assignment_preserves_absence_and_rejects_malformed_identifiers() {
    assert!(
        serde_json::from_str::<AssignmentDetail>(include_str!(
            "../fixtures/negative/assignment-invalid-id.json"
        ))
        .is_err()
    );
    let identity = Identity::new("corvus-fixture").unwrap();
    let mut resource_refs = Vec::new();
    for id in [501, 502] {
        let row = serde_json::from_value(json!({
            "AssignmentIndexId": id,
            "AssignmentId": 901,
            "SectionId": 101,
            "ShortDescription": "Patterns",
            "MaxPoints": "-2147483648",
            "DueDate": "11/2/2026"
        }))
        .unwrap();
        let mapped = assignment(&identity, row, New_York).unwrap();
        assert!(mapped.due_at.is_none());
        assert!(mapped.grading_policy.is_none());
        assert!(mapped.submission_policy.is_none());
        resource_refs.push(mapped.metadata.unwrap().r#ref.unwrap());
    }
    assert_ne!(resource_refs[0], resource_refs[1]);
}
