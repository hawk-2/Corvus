use chrono_tz::Tz;
use lmspec::{
    classroom::v1::*,
    common::v1::{
        ContentBlock, FileReference, LinkContent, ResourceKind as Kind, content_block::Block,
    },
};

use crate::{
    blackbaud::models::classroom::*,
    error::{Error, Result},
    identity::{Identity, composite},
    mapping::{html, time::timestamp},
};

pub fn assignment(identity: &Identity, row: AssignmentDetail, tz: Tz) -> Result<Assignment> {
    if row.short_description.trim().is_empty() {
        return Err(Error::InvalidResponse("Empty assignment title".into()));
    }

    let kind = match row
        .assignment_type
        .as_deref()
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("homework") => AssignmentKind::Homework,
        Some("quiz") => AssignmentKind::Quiz,
        Some("exam" | "test") => AssignmentKind::Exam,
        Some("project") => AssignmentKind::Project,
        Some("reading") => AssignmentKind::Reading,
        Some("discussion") => AssignmentKind::Discussion,
        Some("lab") => AssignmentKind::Lab,
        Some(_) => AssignmentKind::Other,
        None => AssignmentKind::Unspecified,
    };
    let mut instructions = html(row.long_description.as_deref());
    for download in row.download_items {
        let id = match download.place {
            Some(place) => format!("{}:{place}", row.assignment_index_id),
            None => download.download_id.to_string(),
        };
        instructions
            .get_or_insert_default()
            .blocks
            .push(ContentBlock {
                block: Some(Block::File(FileReference {
                    r#ref: Some(identity.reference(Kind::File, id)),
                    filename: download.friendly_file_name,
                    ..Default::default()
                })),
            });
    }
    let maximum_points = row.max_points.filter(|p| *p >= 0.0);
    Ok(Assignment {
        metadata: Some(identity.metadata(Kind::Assignment, row.assignment_index_id)),
        section: Some(identity.reference(Kind::Section, row.section_id)),
        title: row.short_description,
        instructions,
        kind: kind as i32,
        provider_kind: row.assignment_type,
        assigned_at: timestamp(row.assignment_date.as_deref(), tz),
        due_at: timestamp(row.due_date.as_deref(), tz),
        submission_policy: (row.dropbox_ind == Some(true)).then(|| SubmissionPolicy {
            methods: vec![SubmissionMethod::File as i32],
            ..Default::default()
        }),
        grading_policy: (maximum_points.is_some() || row.major.is_some()).then(|| GradingPolicy {
            maximum_points,
            major: row.major,
            ..Default::default()
        }),
        ..Default::default()
    })
}

pub fn student_assignment(
    identity: &Identity,
    row: &StudentDetail,
    shared_due: Option<&str>,
    has_visible_grade: bool,
    tz: Tz,
) -> StudentAssignment {
    let detail = row.assignment_grade.as_ref();
    let status = detail.and_then(|d| d.assignment_status_type).or({
        // Bromine observes stale statuses in these center buckets. Completed is the exception:
        // only the student sets it, so it counts unless the teacher marked the work missing.
        match row.center_bucket.as_deref() {
            Some("DueToday" | "Overdue") => row
                .center_status
                .filter(|status| *status == 1 && detail.and_then(|d| d.missing_ind) != Some(true)),
            Some("Missing") => None,
            _ => row.center_status,
        }
    });
    let progress = match status {
        Some(-1) => ProgressStatus::NotStarted,
        Some(0) => ProgressStatus::InProgress,
        Some(1) => ProgressStatus::Completed,
        _ => ProgressStatus::Unspecified,
    };
    let latest = row
        .submission_results
        .iter()
        .filter_map(|result| {
            timestamp(result.last_submit_date.as_deref(), tz)
                .map(|time| ((time.seconds, time.nanos), result.submission_id))
        })
        .max();
    // A tie does not establish which submission came last.
    let latest = latest.filter(|(time, _)| {
        row.submission_results
            .iter()
            .filter(|result| {
                timestamp(result.last_submit_date.as_deref(), tz)
                    .is_some_and(|t| (t.seconds, t.nanos) == *time)
            })
            .count()
            == 1
    });
    StudentAssignment {
        metadata: Some(identity.metadata(
            Kind::StudentAssignment,
            composite(row.assignment_index_id, row.student_user_id),
        )),
        assignment: Some(identity.reference(Kind::Assignment, row.assignment_index_id)),
        student: Some(identity.reference(Kind::User, row.student_user_id)),
        progress: progress as i32,
        effective_due_at: timestamp(row.date_due.as_deref().or(shared_due), tz),
        exempt: detail.and_then(|d| d.exempt_ind),
        missing: detail.and_then(|d| d.missing_ind),
        late: detail.and_then(|d| d.late_ind),
        incomplete: detail.and_then(|d| d.incomplete_ind),
        latest_submission: latest.map(|(_, id)| identity.reference(Kind::Submission, id)),
        grade: has_visible_grade.then(|| {
            identity.reference(
                Kind::Grade,
                composite(row.assignment_index_id, row.student_user_id),
            )
        }),
        ..Default::default()
    }
}

pub fn submission(
    identity: &Identity,
    row: &StudentDetail,
    result: &SubmissionResult,
    tz: Tz,
) -> Submission {
    let submitted_at = timestamp(result.last_submit_date.as_deref(), tz);
    Submission {
        metadata: Some(identity.metadata(Kind::Submission, result.submission_id)),
        assignment: Some(identity.reference(Kind::Assignment, row.assignment_index_id)),
        author: Some(identity.reference(Kind::User, row.student_user_id)),
        status: if submitted_at.is_some() {
            SubmissionStatus::Submitted
        } else {
            SubmissionStatus::Unspecified
        } as i32,
        submitted_at,
        content: html(result.detail.as_deref()),
        late: result.late_ind,
        ..Default::default()
    }
}

pub fn topic(identity: &Identity, row: TopicRow) -> Result<Topic> {
    if row.name.trim().is_empty() {
        return Err(Error::InvalidResponse("Empty topic title".into()));
    }
    Ok(Topic {
        metadata: Some(identity.metadata(Kind::Topic, row.topic_index_id)),
        section: Some(identity.reference(Kind::Section, row.section_id)),
        title: row.name,
        parent: row
            .parent_topic_index_id
            .filter(|id| *id > 0)
            .map(|id| identity.reference(Kind::Topic, id)),
        ..Default::default()
    })
}

pub fn material(
    identity: &Identity,
    row: TopicItem,
    file: Option<&crate::blackbaud::models::extras::FileRow>,
) -> Material {
    let mut content = html(row.long_description.as_deref());
    let mut kind = MaterialKind::Unspecified;
    let title = row.short_description.or(row.headline);
    // Only explicitly fixture-hosted links are eligible until an authorized upstream
    // can distinguish public content links from session-bearing URLs.
    if let Some(url) = row
        .url
        .and_then(|url| url::Url::parse(&url).ok())
        .filter(|url| {
            url.scheme() == "https"
                && url.host_str() == Some("example.invalid")
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none()
        })
    {
        kind = MaterialKind::Link;
        content.get_or_insert_default().blocks.push(ContentBlock {
            block: Some(Block::Link(LinkContent {
                url: url.into(),
                title: title.clone(),
                description: None,
            })),
        });
    }
    if let Some(row) = file {
        kind = MaterialKind::Document;
        content.get_or_insert_default().blocks.push(ContentBlock {
            block: Some(Block::File(crate::mapping::files::reference(identity, row))),
        });
    }
    Material {
        metadata: Some(identity.metadata(
            Kind::Material,
            if row.topic_scoped_identity {
                composite(row.topic_index_id, row.content_id)
            } else {
                row.content_id.to_string()
            },
        )),
        section: Some(identity.reference(Kind::Section, row.section_id)),
        title: title.unwrap_or_default(),
        topic: Some(identity.reference(Kind::Topic, row.topic_index_id)),
        content,
        kind: kind as i32,
        ..Default::default()
    }
}

pub fn announcement(identity: &Identity, row: AnnouncementRow, tz: Tz) -> Announcement {
    Announcement {
        metadata: Some(identity.metadata(Kind::Announcement, row.announcement_id)),
        section: Some(identity.reference(Kind::Section, row.section_id)),
        title: Some(row.name),
        content: html(row.description.as_deref()),
        author: row
            .author_id
            .filter(|id| *id > 0)
            .map(|id| identity.reference(Kind::User, id)),
        published_at: timestamp(row.publish_date.as_deref(), tz),
        ..Default::default()
    }
}
