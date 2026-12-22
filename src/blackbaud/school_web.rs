use super::tasks::{CenterTaskRow, NewTask, TaskPatch, TaskRow};
use chrono::{DateTime, Timelike, Utc};
use futures::{StreamExt, TryStreamExt, stream};
use reqwest::Method;
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeSet;

use crate::{
    blackbaud::{
        client::BlackbaudClient,
        models::{
            Context,
            classroom::{
                AnnouncementRow, AssignmentCenter, AssignmentDetail, AssignmentGrade, DownloadItem,
                SchoolAnnouncement, SchoolAssignmentDetail, SchoolTopicItem, SchoolTopicRow,
                SectionAssignmentRow, StudentDetail, TopicItem, TopicRow,
            },
            extras::{
                GradeRow, GradebookAssignment, GradebookPeriod, MarkingPeriod, SchoolSectionInfo,
                SectionInfo,
            },
        },
        session::{Download, Upstream},
    },
    error::{Error, Result},
};

/// How many requests one list sends to Blackbaud at a time.
const AT_ONCE: usize = 4;

/// Runs requests side by side and keeps their results in the order given.
async fn side_by_side<T>(
    requests: impl IntoIterator<Item: Future<Output = Result<T>>>,
) -> Result<Vec<T>> {
    let requests: Vec<_> = requests.into_iter().collect();
    stream::iter(requests).buffered(AT_ONCE).try_collect().await
}

/// Read-only school web routes for an externally authorized transport.
pub struct SchoolWebUpstream {
    client: BlackbaudClient,
    task_writes: tokio::sync::Mutex<()>,
}

impl SchoolWebUpstream {
    pub fn new(client: BlackbaudClient) -> Self {
        Self {
            client,
            task_writes: tokio::sync::Mutex::new(()),
        }
    }
}

#[tonic::async_trait]
impl Upstream for SchoolWebUpstream {
    fn school_web(&self) -> bool {
        true
    }

    async fn context(&self) -> Result<Context> {
        let context: Context = self.client.get("/api/webapp/context", &[]).await?;
        if !context
            .user_info
            .as_ref()
            .and_then(|user| user.user_id)
            .is_some_and(|id| id > 0)
        {
            return Err(Error::Unauthenticated);
        }
        Ok(context)
    }

    async fn personal_tasks(&self) -> Result<Vec<TaskRow>> {
        let owner_id = self.owner().await?;
        self.task_rows(owner_id).await
    }

    async fn create_task(&self, task: NewTask) -> Result<TaskRow> {
        if task.section_id.is_some() || task.status != -1 {
            return Err(Error::Unsupported(
                "Hunter task creation supports a title and due date".into(),
            ));
        }
        let owner_id = self.owner().await?;
        let due_at = task
            .due_at
            .as_deref()
            .ok_or(Error::FailedPrecondition)
            .and_then(school_due)?;
        let assigned = Utc::now()
            .with_timezone(&chrono_tz::America::New_York)
            .format("%m/%d/%Y %I:%M %p")
            .to_string();
        let reply = self
            .client
            .school_write(
                Method::POST,
                "/api/UserTask/Edit/",
                &json!({
                    "ShortDescription": task.title,
                    "DueDate": due_at,
                    "AssignedDate": assigned,
                    "TaskStatus": -1,
                    "UserId": owner_id,
                }),
            )
            .await?;
        let id: i64 = serde_json::from_slice(&reply)?;
        if id <= 0 {
            return Err(Error::InvalidResponse("Invalid created task ID".into()));
        }
        Ok(TaskRow {
            id,
            owner_id,
            title: task.title,
            section_id: None,
            due_at: task.due_at,
            status: Some(-1),
            assigned_at: Some(assigned),
            linked_assignment_id: None,
        })
    }

    async fn update_task(&self, id: i64, mut patch: TaskPatch) -> Result<TaskRow> {
        let _write = self.task_writes.lock().await;
        let context = self.context().await?;
        let owner_id = context
            .user_info
            .as_ref()
            .and_then(|user| user.user_id)
            .ok_or(Error::Unauthenticated)?;
        let mut row = self
            .task_rows(owner_id)
            .await?
            .into_iter()
            .find(|row| row.id == id)
            .ok_or(Error::NotFound)?;
        if let Some(Some(section)) = patch.section_id
            && !Self::lead_sections(&context).contains(&section)
            && !context
                .groups
                .iter()
                .any(|group| group.section_id == Some(section))
        {
            return Err(Error::NotFound);
        }
        if let Some(due_at) = patch.due_at.as_mut() {
            *due_at = Some(school_due(
                due_at.as_deref().ok_or(Error::FailedPrecondition)?,
            )?);
        }
        patch.apply(&mut row);
        let mut body = json!({
            "UserTaskId": id,
            "UserId": owner_id,
            "ShortDescription": row.title,
            "TaskStatus": row.status.ok_or(Error::FailedPrecondition)?,
            "DueDate": row.due_at.as_deref().unwrap_or_default(),
            "AssignedDate": row.assigned_at.as_deref().unwrap_or_default(),
        });
        if let Some(section) = row.section_id {
            body["SectionId"] = json!(section);
        }
        if let Some(assignment) = row.linked_assignment_id {
            body["AssignmentId"] = json!(assignment);
        }
        self.client
            .school_write(
                Method::PUT,
                "/api/UserTask/Edit/",
                &json!({"userTask": body}),
            )
            .await?;
        Ok(row)
    }

    async fn delete_task(&self, id: i64) -> Result<()> {
        let _write = self.task_writes.lock().await;
        let owner_id = self.owner().await?;
        if !self
            .task_rows(owner_id)
            .await?
            .iter()
            .any(|row| row.id == id)
        {
            return Err(Error::NotFound);
        }
        self.client
            .school_write(Method::DELETE, "/api/UserTask/Edit", &json!({"id": id}))
            .await?;
        Ok(())
    }

    async fn update_student_progress(
        &self,
        assignment: i64,
        student: i64,
        status: i64,
    ) -> Result<()> {
        if self.owner().await? != student {
            return Err(Error::PermissionDenied);
        }
        if !self
            .student_assignments()
            .await?
            .1
            .iter()
            .any(|row| row.assignment_index_id == assignment && row.student_user_id == student)
        {
            return Err(Error::NotFound);
        }
        if status == 1 {
            #[derive(Deserialize)]
            #[serde(rename_all = "PascalCase")]
            struct CompletionCheck {
                #[serde(default, deserialize_with = "super::models::provider_flag")]
                dropbox_ind: Option<bool>,
                #[serde(default)]
                submission_results: Vec<SubmissionMarker>,
            }
            #[derive(Deserialize)]
            #[serde(rename_all = "PascalCase")]
            struct SubmissionMarker {
                last_submit_date: Option<String>,
            }
            let detail: CompletionCheck = self
                .client
                .get(
                    "/api/assignment2/UserAssignmentDetailsGetAllStudentData",
                    &[
                        ("assignmentIndexId", &assignment.to_string()),
                        ("studentUserId", &student.to_string()),
                        ("personaId", "2"),
                    ],
                )
                .await?;
            let submitted = detail.submission_results.iter().any(|row| {
                crate::mapping::time::timestamp(
                    row.last_submit_date.as_deref(),
                    chrono_tz::America::New_York,
                )
                .is_some()
            });
            if detail.dropbox_ind != Some(false) && !submitted {
                return Err(Error::FailedPrecondition);
            }
        }
        self.client
            .school_write(
                Method::POST,
                "/api/assignment2/assignmentstatusupdate",
                &json!({
                    "assignmentIndexId": assignment, "assignmentStatus": status,
                }),
            )
            .await?;
        Ok(())
    }

    async fn section_info(&self) -> Result<Vec<SectionInfo>> {
        let context = self.context().await?;
        let details = side_by_side(Self::lead_sections(&context).into_iter().map(
            async |section_id| {
                let rows: Vec<SchoolSectionInfo> = self
                    .client
                    .get(
                        "/api/datadirect/SectionInfoView/",
                        &[
                            ("format", "json"),
                            ("sectionId", &section_id.to_string()),
                            ("associationId", "1"),
                        ],
                    )
                    .await?;
                Ok(rows.into_iter().next().map(|row| SectionInfo {
                    section_id,
                    identifier: row.identifier.map(|value| safe_title(&value)),
                    room: row.room.map(|value| safe_title(&value)),
                    description: None,
                }))
            },
        ))
        .await?;
        Ok(details.into_iter().flatten().collect())
    }

    async fn terms(&self) -> Result<Vec<MarkingPeriod>> {
        let context = self.context().await?;
        let mut terms = Vec::new();
        for (section, periods) in self.periods(Self::lead_sections(&context)).await? {
            for period in periods {
                if let Some(name) = period
                    .marking_period_description
                    .filter(|name| !name.trim().is_empty())
                {
                    terms.push(MarkingPeriod {
                        marking_period_id: period.marking_period_id,
                        section_id: section,
                        marking_period_description: name,
                    });
                }
            }
        }
        Ok(terms)
    }

    async fn section_grades(&self, section_id: Option<&str>) -> Result<Vec<GradeRow>> {
        let context = self.context().await?;
        let student_id = context
            .user_info
            .as_ref()
            .and_then(|user| user.user_id)
            .ok_or(Error::Unauthenticated)?;
        let student = student_id.to_string();
        let mut grades = Vec::new();
        let mut seen = BTreeSet::new();
        let mut accessed = false;
        let mut denied = false;
        let sections = Self::lead_sections(&context)
            .into_iter()
            .filter(|section| section_id.is_none_or(|id| id == section.to_string()));
        let periods = self.periods(sections).await?;
        let gradebooks: Vec<_> = periods
            .iter()
            .flat_map(|(section, periods)| periods.iter().map(|p| (*section, p.marking_period_id)))
            .collect();
        let student = &student;
        let results = side_by_side(gradebooks.into_iter().map(async |(section, period)| {
            let response: Result<Vec<GradebookAssignment>> = self
                .client
                .get(
                    "/api/gradebook/AssignmentPerformanceStudent",
                    &[
                        ("sectionId", &section.to_string()),
                        ("markingPeriodId", &period.to_string()),
                        ("studentId", student),
                    ],
                )
                .await;
            match response {
                Ok(rows) => Ok((section, Some(rows))),
                Err(Error::PermissionDenied) => Ok((section, None)),
                Err(error) => Err(error),
            }
        }))
        .await?;
        for (section, rows) in results {
            let Some(rows) = rows else {
                denied = true;
                continue;
            };
            accessed = true;
            for row in rows {
                if !seen.insert(row.assignment_index_id) {
                    return Err(Error::InvalidResponse(
                        "Duplicate gradebook assignment index".into(),
                    ));
                }
                let mut grade = row.with_context(student_id, section);
                grade.comment = grade.comment.map(|comment| safe_html(&comment));
                grades.push(grade);
            }
        }
        if denied && !accessed {
            return Err(Error::PermissionDenied);
        }
        Ok(grades)
    }

    async fn topics(&self) -> Result<Vec<TopicRow>> {
        let context = self.context().await?;
        let topics = side_by_side(Self::lead_sections(&context).into_iter().map(
            async |section_id| {
                let rows = self.section_topics(section_id).await?;
                Ok(rows.into_iter().map(move |row| TopicRow {
                    topic_id: row.topic_id,
                    topic_index_id: row.topic_index_id,
                    section_id,
                    name: safe_title(&row.name),
                    publish_date: row.publish_date,
                    parent_topic_index_id: None,
                }))
            },
        ))
        .await?;
        Ok(topics.into_iter().flatten().collect())
    }

    async fn topic_items(&self) -> Result<Vec<TopicItem>> {
        let items = side_by_side(self.topics().await?.into_iter().map(async |topic| {
            let index = topic.topic_index_id.to_string();
            let rows: Vec<SchoolTopicItem> = self
                .client
                .get(
                    &format!("/api/datadirect/topiccontentget/{}/", topic.topic_id),
                    &[("format", "json"), ("index_id", &index), ("id", &index)],
                )
                .await?;
            Ok(rows.into_iter().filter_map(move |row| {
                let content_id = row.content_index_id.filter(|id| *id > 0)?;
                Some(TopicItem {
                    content_id,
                    topic_scoped_identity: true,
                    section_id: topic.section_id,
                    topic_index_id: topic.topic_index_id,
                    short_description: row.short_description.map(|value| safe_title(&value)),
                    headline: row.headline.map(|value| safe_title(&value)),
                    long_description: row.long_description.map(|value| safe_html(&value)),
                    url: None,
                    download_id: None,
                })
            }))
        }))
        .await?;
        Ok(items.into_iter().flatten().collect())
    }

    async fn announcements(&self) -> Result<Vec<AnnouncementRow>> {
        let context = self.context().await?;
        let announcements = side_by_side(Self::lead_sections(&context).into_iter().map(
            async |section_id| {
                let rows: Vec<SchoolAnnouncement> = self
                    .client
                    .get(
                        &format!("/api/announcement/forsection/{section_id}/"),
                        &[
                            ("format", "json"),
                            ("editMode", "false"),
                            ("active", "true"),
                            ("future", "false"),
                            ("expired", "false"),
                            ("contextLabelId", "2"),
                        ],
                    )
                    .await?;
                Ok(rows.into_iter().map(move |row| AnnouncementRow {
                    announcement_id: row.id,
                    section_id,
                    name: safe_title(&row.name),
                    description: row.description.map(|value| safe_html(&value)),
                    publish_date: row.publish_date,
                    author_id: None,
                }))
            },
        ))
        .await?;
        Ok(announcements.into_iter().flatten().collect())
    }

    async fn assignments(&self) -> Result<Vec<AssignmentDetail>> {
        self.section_assignments(self.context().await?).await
    }

    async fn assignment(&self, id: &str) -> Result<AssignmentDetail> {
        let context = self.context().await?;
        let student = context
            .user_info
            .as_ref()
            .and_then(|user| user.user_id)
            .ok_or(Error::Unauthenticated)?;
        let mut row = self
            .section_assignments(context)
            .await?
            .into_iter()
            .find(|row| row.assignment_index_id.to_string() == id)
            .ok_or(Error::NotFound)?;
        let detail = self.detail(id, student).await?;
        if detail.assignment_index_id != row.assignment_index_id {
            return Err(Error::InvalidResponse(
                "Assignment detail ID differs from list".into(),
            ));
        }
        row.assignment_id = detail.assignment_id;
        if let Some(title) = detail
            .short_description
            .as_deref()
            .map(safe_title)
            .filter(|title| !title.is_empty())
        {
            row.short_description = title;
        }
        row.long_description = detail.long_description.as_deref().map(safe_html);
        row.assignment_date = detail.assignment_date;
        row.max_points = detail.max_points;
        row.dropbox_ind = detail.dropbox_ind;
        row.download_items = detail
            .download_items
            .iter()
            .enumerate()
            .map(|(place, file)| DownloadItem {
                download_id: 0,
                friendly_file_name: file.name(),
                place: Some(place),
            })
            .collect();
        Ok(row)
    }

    /// A file is named by its assignment and its place in that assignment's list, because
    /// Blackbaud's address for it can change.
    async fn download(&self, id: &str) -> Result<Download> {
        let (assignment, position) = id
            .split_once(':')
            .and_then(|(a, p)| Some((a.parse::<u32>().ok()?, p.parse::<usize>().ok()?)))
            .ok_or(Error::NotFound)?;
        let student = self.owner().await?;
        let file = self
            .detail(&assignment.to_string(), student)
            .await?
            .download_items
            .into_iter()
            .nth(position)
            .ok_or(Error::NotFound)?;
        let address = file.download_url.as_deref().ok_or(Error::NotFound)?;
        let (media_type, bytes) = self.client.file(address).await?;
        Ok(Download {
            name: file.name(),
            media_type,
            bytes,
        })
    }

    async fn student_assignments(&self) -> Result<(Vec<AssignmentDetail>, Vec<StudentDetail>)> {
        let context = self.context().await?;
        let student_user_id = context
            .user_info
            .as_ref()
            .and_then(|user| user.user_id)
            .ok_or(Error::Unauthenticated)?;
        let center = self.client.get::<AssignmentCenter>(
            "/api/assignment2/StudentAssignmentCenterGet",
            &[("displayByDueDate", "true")],
        );
        let (assignments, center) = futures::try_join!(self.section_assignments(context), center)?;
        let visible: BTreeSet<_> = assignments
            .iter()
            .map(|row| row.assignment_index_id)
            .collect();
        let mut seen = BTreeSet::new();
        let mut students = Vec::new();
        for (bucket, rows) in center.buckets() {
            for row in rows {
                if row.user_task_ind == Some(true) {
                    continue;
                }
                let assignment_index_id =
                    row.assignment_index_id
                        .filter(|id| *id > 0)
                        .ok_or_else(|| {
                            Error::InvalidResponse("Missing assignment center index".into())
                        })?;
                if !visible.contains(&assignment_index_id) || !seen.insert(assignment_index_id) {
                    continue;
                }
                students.push(StudentDetail {
                    student_user_id,
                    assignment_index_id,
                    assignment_grade: Some(AssignmentGrade {
                        assignment_status_type: None,
                        late_ind: row.late_ind,
                        missing_ind: row.missing_ind,
                        exempt_ind: row.exempt_ind,
                        incomplete_ind: row.incomplete_ind,
                    }),
                    center_status: row.assignment_status_type,
                    center_bucket: Some(bucket.into()),
                    date_due: row.date_due,
                    submission_results: Vec::new(),
                });
            }
        }
        Ok((assignments, students))
    }
}

impl SchoolWebUpstream {
    async fn owner(&self) -> Result<i64> {
        self.context()
            .await?
            .user_info
            .and_then(|user| user.user_id)
            .ok_or(Error::Unauthenticated)
    }

    async fn detail(&self, id: &str, student: i64) -> Result<SchoolAssignmentDetail> {
        self.client
            .get(
                "/api/assignment2/UserAssignmentDetailsGetAllStudentData",
                &[
                    ("assignmentIndexId", id),
                    ("studentUserId", &student.to_string()),
                    ("personaId", "2"),
                ],
            )
            .await
    }

    async fn task_rows(&self, owner_id: i64) -> Result<Vec<TaskRow>> {
        let center: AssignmentCenter<CenterTaskRow> = self
            .client
            .get(
                "/api/assignment2/StudentAssignmentCenterGet",
                &[("displayByDueDate", "true")],
            )
            .await?;
        let mut seen = BTreeSet::new();
        let mut tasks = Vec::new();
        for row in center.buckets().into_iter().flat_map(|(_, rows)| rows) {
            if row.user_task_ind != Some(true) {
                continue;
            }
            let id = row
                .user_task_id
                .filter(|id| *id > 0)
                .ok_or_else(|| Error::InvalidResponse("Missing personal task ID".into()))?;
            if !seen.insert(id) {
                continue;
            }
            let title = row
                .short_description
                .filter(|title| !title.trim().is_empty())
                .ok_or_else(|| Error::InvalidResponse("Missing personal task title".into()))?;
            tasks.push(TaskRow {
                id,
                owner_id,
                title,
                section_id: row.section_id.filter(|id| *id > 0),
                due_at: row.date_due,
                status: row.task_status,
                assigned_at: row.date_assigned,
                linked_assignment_id: row.assignment_id.filter(|id| *id > 0),
            });
        }
        Ok(tasks)
    }

    async fn section_topics(&self, section: i64) -> Result<Vec<SchoolTopicRow>> {
        self.client
            .get(
                &format!("/api/datadirect/sectiontopicsget/{section}/"),
                &[
                    ("format", "json"),
                    ("active", "true"),
                    ("future", "false"),
                    ("expired", "false"),
                    ("sharedTopics", "false"),
                ],
            )
            .await
    }

    async fn periods(
        &self,
        sections: impl IntoIterator<Item = i64>,
    ) -> Result<Vec<(i64, Vec<GradebookPeriod>)>> {
        side_by_side(
            sections
                .into_iter()
                .map(async |section| Ok((section, self.marking_periods(section).await?))),
        )
        .await
    }

    async fn marking_periods(&self, section: i64) -> Result<Vec<GradebookPeriod>> {
        self.client
            .get(
                "/api/datadirect/GradeBookMarkingPeriodList",
                &[("sectionId", &section.to_string())],
            )
            .await
    }

    fn lead_sections(context: &Context) -> BTreeSet<i64> {
        context
            .groups
            .iter()
            .filter(|group| {
                !matches!(
                    group.category.as_deref().map(str::trim),
                    None | Some(
                        "" | "External Program"
                            | "Academic Department Groups"
                            | "School Wide"
                            | "Faculty & Staff"
                    )
                )
            })
            .filter_map(|group| group.lead_section_id.filter(|id| *id > 0))
            .collect()
    }

    async fn section_assignments(&self, context: Context) -> Result<Vec<AssignmentDetail>> {
        let sections = Self::lead_sections(&context);
        let mut assignments = Vec::new();
        let mut seen = BTreeSet::new();
        let rows = side_by_side(sections.into_iter().map(async |section| {
            let rows: Vec<SectionAssignmentRow> = self
                .client
                .get(
                    &format!("/api/assignment/forsection/{section}/"),
                    &[("format", "json"), ("dateSort", "1"), ("personaId", "2")],
                )
                .await?;
            Ok((section, rows))
        }))
        .await?;
        for (section, rows) in rows {
            for row in rows {
                if !seen.insert(row.assignment_index_id) {
                    return Err(Error::InvalidResponse("Duplicate assignment index".into()));
                }
                let mut assignment = row.into_detail(section);
                assignment.short_description = safe_title(&assignment.short_description);
                assignments.push(assignment);
            }
        }
        Ok(assignments)
    }
}

fn school_due(value: &str) -> Result<String> {
    let instant = DateTime::parse_from_rfc3339(value)
        .map_err(|_| Error::InvalidRequest("Invalid task deadline".into()))?;
    let local = instant.with_timezone(&chrono_tz::America::New_York);
    if local.second() != 0
        || local.nanosecond() != 0
        || local
            .naive_local()
            .and_local_timezone(chrono_tz::America::New_York)
            .single()
            .is_none()
    {
        return Err(Error::InvalidRequest(
            "Hunter task deadlines require an unambiguous local minute".into(),
        ));
    }
    Ok(local.format("%m/%d/%Y %I:%M %p").to_string())
}

fn safe_title(value: &str) -> String {
    let serialized = ammonia::Builder::empty()
        .clean_content_tags(["script", "style"].into_iter().collect())
        .clean(value)
        .to_string();

    // The HTML parser already decoded the source. Undo only the escapes
    // emitted by its text serializer, decoding ampersands last.
    serialized
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn safe_html(value: &str) -> String {
    ammonia::Builder::empty()
        .tags(
            [
                "p",
                "div",
                "br",
                "h1",
                "h2",
                "h3",
                "strong",
                "b",
                "em",
                "i",
                "ul",
                "ol",
                "li",
                "blockquote",
                "pre",
                "code",
                "table",
                "tr",
                "th",
                "td",
            ]
            .into_iter()
            .collect(),
        )
        .clean_content_tags(["script", "style"].into_iter().collect())
        .clean(value)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blackbaud::client::MAX_FILE_BYTES;
    use crate::{adapter::Adapter, config::Config, services::classroom::ClassroomRpc};
    use lmspec::classroom::v1::{
        ListAssignmentsRequest, classroom_service_server::ClassroomService,
    };
    use serde_json::json;
    use std::sync::Arc;
    use tonic::Request;
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{method, path, query_param},
    };

    /// A school with eight classes whose every answer takes a moment.
    async fn slow_school(delay: std::time::Duration) -> (MockServer, SchoolWebUpstream) {
        use wiremock::matchers::path_regex;
        let server = MockServer::start().await;
        let groups: Vec<_> = (101..109)
            .map(|id| json!({"GroupName": "Class", "SectionId": id, "LeadSectionId": id, "Category": "Classes"}))
            .collect();
        let slow = |body| {
            ResponseTemplate::new(200)
                .set_delay(delay)
                .set_body_json(body)
        };
        let context = json!({"UserInfo": {"UserId": 7}, "Groups": groups});
        for (route, body) in [
            ("^/api/webapp/context$", context),
            ("^/api/assignment2/StudentAssignmentCenterGet$", json!({})),
        ] {
            Mock::given(method("GET"))
                .and(path_regex(route))
                .respond_with(slow(body))
                .mount(&server)
                .await;
        }
        Mock::given(method("GET"))
            .and(path_regex("^/api/assignment/forsection/"))
            .respond_with(move |request: &wiremock::Request| {
                let section = request.url.path().split('/').nth(4).unwrap();
                ResponseTemplate::new(200)
                    .set_delay(delay)
                    .set_body_json(json!([
                        {"AssignmentIndexId": section, "AssignmentDescription": "Read", "Major": 0}
                    ]))
            })
            .mount(&server)
            .await;
        let client = BlackbaudClient::local_mock(server.uri().parse().unwrap());
        (server, SchoolWebUpstream::new(client))
    }

    #[tokio::test]
    async fn classes_are_read_side_by_side_and_stay_in_order() {
        let (_server, upstream) = slow_school(std::time::Duration::from_millis(100)).await;
        let started = std::time::Instant::now();
        let rows = upstream.assignments().await.unwrap();
        // One at a time, nine requests would take at least 900 ms.
        assert!(started.elapsed().as_millis() < 700);
        let ids: Vec<_> = rows.iter().map(|row| row.assignment_index_id).collect();
        assert_eq!(ids, (101..109).collect::<Vec<_>>());
    }

    #[tokio::test]
    async fn lists_assignments_via_school_web_routes_and_maps_lmspec_refs() {
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path("/api/webapp/context"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "UserInfo": {"UserId": 7},
                "Groups": [
                    {"GroupName": "Math", "SectionId": 101, "LeadSectionId": 101, "Category": "Mathematics"},
                    {"GroupName": "Math", "SectionId": 102, "LeadSectionId": 101, "Category": "Mathematics"},
                    {"GroupName": "School", "SectionId": 999, "LeadSectionId": 999, "Category": "School Wide"}
                ]
            }))).expect(3).mount(&server).await;
        Mock::given(method("GET")).and(path("/api/assignment/forsection/101/"))
            .and(query_param("format", "json")).and(query_param("dateSort", "1")).and(query_param("personaId", "2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {"AssignmentIndexId": "501", "AssignmentDescription": "Read&nbsp;&amp; review", "DateDue": "11/2/2026 9:00 AM", "Major": 0}
            ]))).expect(3).mount(&server).await;
        Mock::given(method("GET"))
            .and(path("/api/assignment2/StudentAssignmentCenterGet"))
            .and(query_param("displayByDueDate", "true"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "Missing": [{"AssignmentIndexId": 501, "AssignmentStatusType": 1, "MissingInd": 1}],
                "DueToday": [{"UserTaskInd": 1}],
                "DueTomorrow": [{"AssignmentIndexId": 501, "AssignmentStatusType": 0}]
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(
                "/api/assignment2/UserAssignmentDetailsGetAllStudentData",
            ))
            .and(query_param("assignmentIndexId", "501"))
            .and(query_param("studentUserId", "7"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "AssignmentIndexId": 501,
                "ShortDescription": "Read&nbsp;&amp; review",
                "LongDescription": "<p>Read <strong>chapter three</strong>.</p>",
                "SubmissionResults": [{"Detail":"synthetic private answer"}]
            })))
            .expect(1)
            .mount(&server)
            .await;
        let upstream =
            SchoolWebUpstream::new(BlackbaudClient::local_mock(server.uri().parse().unwrap()));
        let config = Config::new(
            "school-web-test",
            "https://example.invalid",
            "America/New_York",
        )
        .unwrap();
        let rpc = ClassroomRpc::new(Adapter::new(config, Arc::new(upstream)).unwrap());
        let result = rpc
            .list_assignments(Request::new(ListAssignmentsRequest::default()))
            .await
            .unwrap()
            .into_inner();
        assert_eq!(result.assignments.len(), 1);
        let assignment = &result.assignments[0];
        assert_eq!(
            assignment
                .metadata
                .as_ref()
                .unwrap()
                .r#ref
                .as_ref()
                .unwrap()
                .resource_id,
            "501"
        );
        assert_eq!(assignment.title, "Read & review");
        assert_eq!(assignment.section.as_ref().unwrap().resource_id, "101");
        assert!(assignment.due_at.is_some());
        assert_eq!(
            assignment.grading_policy.as_ref().unwrap().major,
            Some(false)
        );
        let states = rpc
            .list_student_assignments(Request::new(Default::default()))
            .await
            .unwrap()
            .into_inner()
            .student_assignments;
        assert_eq!(states.len(), 1);
        assert_eq!(
            states[0].assignment,
            assignment.metadata.as_ref().unwrap().r#ref
        );
        assert_eq!(states[0].missing, Some(true));
        assert_eq!(
            states[0].progress,
            lmspec::classroom::v1::ProgressStatus::Unspecified as i32
        );
        assert!(states[0].latest_submission.is_none());
        let detail = rpc
            .get_assignment(Request::new(lmspec::classroom::v1::GetAssignmentRequest {
                r#ref: assignment.metadata.as_ref().unwrap().r#ref.clone(),
            }))
            .await
            .unwrap()
            .into_inner()
            .assignment
            .unwrap();
        assert_eq!(detail.title, "Read & review");
        assert_eq!(detail.due_at, assignment.due_at);
        let body = detail.instructions.unwrap().blocks.remove(0).block.unwrap();
        assert!(
            matches!(body, lmspec::common::v1::content_block::Block::Text(text)
            if text.body == "<p>Read <strong>chapter three</strong>.</p>")
        );
        assert_eq!(server.received_requests().await.unwrap().len(), 8);
    }

    /// One class with one assignment that has these files attached.
    async fn school_with_files(files: serde_json::Value) -> (MockServer, SchoolWebUpstream) {
        let server = MockServer::start().await;
        for (route, body) in [
            (
                "/api/webapp/context",
                json!({"UserInfo": {"UserId": 7}, "Groups": [
                    {"GroupName": "Math", "SectionId": 101, "LeadSectionId": 101, "Category": "Mathematics"}
                ]}),
            ),
            (
                "/api/assignment/forsection/101/",
                json!([{"AssignmentIndexId": 501, "AssignmentDescription": "Worksheet", "Major": 0}]),
            ),
            (
                "/api/assignment2/UserAssignmentDetailsGetAllStudentData",
                json!({"AssignmentIndexId": 501, "ShortDescription": "Worksheet", "DownloadItems": files}),
            ),
        ] {
            Mock::given(method("GET"))
                .and(path(route))
                .respond_with(ResponseTemplate::new(200).set_body_json(body))
                .mount(&server)
                .await;
        }
        let client = BlackbaudClient::local_mock(server.uri().parse().unwrap());
        (server, SchoolWebUpstream::new(client))
    }

    #[tokio::test]
    async fn attached_files_are_listed_and_downloaded_from_the_school() {
        use crate::services::files::FileRpc;
        use futures::StreamExt;
        use lmspec::{
            common::v1::content_block::Block,
            files::v1::{
                DownloadFileRequest, download_file_response::Payload,
                file_service_server::FileService,
            },
        };
        let (server, upstream) = school_with_files(json!([
            {"FriendlyFileName": "Gone.pdf", "DownloadUrl": null},
            {"FriendlyFileName": "Limits.pdf", "DownloadUrl": "/ftpimages/602/download/download_1.pdf"}
        ]))
        .await;
        let bytes = vec![7_u8; 100_000];
        Mock::given(method("GET"))
            .and(path("/ftpimages/602/download/download_1.pdf"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(bytes.clone(), "application/pdf"))
            .expect(1)
            .mount(&server)
            .await;
        let config = Config::new("files-test", "https://example.invalid", "America/New_York");
        let adapter = Adapter::new(config.unwrap(), Arc::new(upstream)).unwrap();
        let assignment = ClassroomRpc::new(adapter.clone())
            .get_assignment(Request::new(lmspec::classroom::v1::GetAssignmentRequest {
                r#ref: Some(
                    adapter
                        .identity
                        .reference(lmspec::common::v1::ResourceKind::Assignment, 501),
                ),
            }))
            .await
            .unwrap()
            .into_inner()
            .assignment
            .unwrap();
        let files: Vec<_> = assignment
            .instructions
            .unwrap()
            .blocks
            .into_iter()
            .filter_map(|block| match block.block {
                Some(Block::File(file)) => Some(file),
                _ => None,
            })
            .collect();
        let names: Vec<_> = files.iter().map(|file| file.filename.as_str()).collect();
        assert_eq!(names, ["Gone.pdf", "Limits.pdf"]);
        let download = |file: &lmspec::common::v1::FileReference| {
            Request::new(DownloadFileRequest {
                r#ref: file.r#ref.clone(),
                ..Default::default()
            })
        };
        let rpc = FileRpc::new(adapter);
        assert!(rpc.download_file(download(&files[0])).await.is_err());
        let mut stream = rpc
            .download_file(download(&files[1]))
            .await
            .unwrap()
            .into_inner();
        let mut received = Vec::new();
        while let Some(message) = stream.next().await {
            if let Some(Payload::Chunk(chunk)) = message.unwrap().payload {
                received.extend(chunk.data);
            }
        }
        assert_eq!(received, bytes);
    }

    #[tokio::test]
    async fn files_outside_the_schools_file_folders_are_refused() {
        let elsewhere = MockServer::start().await;
        let (server, upstream) = school_with_files(json!([
            {"FriendlyFileName": "a", "DownloadUrl": format!("{}/ftpimages/1/a.pdf", elsewhere.uri())},
            {"FriendlyFileName": "b", "DownloadUrl": "/api/webapp/context"},
            {"FriendlyFileName": "c", "DownloadUrl": "/ftpimages/../api/webapp/context"},
            {"FriendlyFileName": "d", "DownloadUrl": "/ftpimages/moved.pdf"},
            {"FriendlyFileName": "e", "DownloadUrl": "/ftpimages/huge.pdf"}
        ]))
        .await;
        Mock::given(path("/ftpimages/moved.pdf"))
            .respond_with(
                ResponseTemplate::new(302)
                    .insert_header("location", format!("{}/a.pdf", elsewhere.uri()).as_str()),
            )
            .mount(&server)
            .await;
        Mock::given(path("/ftpimages/huge.pdf"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![0; MAX_FILE_BYTES + 1]))
            .mount(&server)
            .await;
        for position in 0..5 {
            assert!(
                upstream.download(&format!("501:{position}")).await.is_err(),
                "{position}"
            );
        }
        for id in ["501:9", "501", "x:1", "501:-1"] {
            assert!(matches!(upstream.download(id).await, Err(Error::NotFound)));
        }
        assert!(elsewhere.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn gradebook_reads_the_context_student_and_preserves_provider_denial() {
        let server = MockServer::start().await;
        Mock::given(path("/api/webapp/context"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "UserInfo": {"UserId": 7},
                "Groups": [
                    {"GroupName": "Math", "LeadSectionId": 101, "Category": "Mathematics"},
                    {"GroupName": "Science", "LeadSectionId": 102, "Category": "Science"}
                ]
            })))
            .expect(4)
            .mount(&server)
            .await;
        Mock::given(path("/api/datadirect/GradeBookMarkingPeriodList"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {"MarkingPeriodId": 501, "MarkingPeriodDescription": "Term one"}
            ])))
            .expect(6)
            .mount(&server)
            .await;
        Mock::given(path("/api/gradebook/AssignmentPerformanceStudent"))
            .and(query_param("studentId", "7"))
            .and(query_param("sectionId", "101"))
            .and(query_param("markingPeriodId", "501"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {"AssignmentIndexId": 701, "Points": 0, "MaxPoints": 100}
            ])))
            .expect(2)
            .mount(&server)
            .await;
        Mock::given(path("/api/gradebook/AssignmentPerformanceStudent"))
            .and(query_param("studentId", "7"))
            .and(query_param("sectionId", "102"))
            .and(query_param("markingPeriodId", "501"))
            .respond_with(ResponseTemplate::new(403))
            .expect(2)
            .mount(&server)
            .await;
        let upstream =
            SchoolWebUpstream::new(BlackbaudClient::local_mock(server.uri().parse().unwrap()));
        let terms = upstream.terms().await.unwrap();
        assert_eq!(terms.len(), 2);
        assert_eq!(terms[0].section_id, 101);
        let grades = upstream.section_grades(Some("101")).await.unwrap();
        assert_eq!(grades.len(), 1);
        assert_eq!(grades[0].student_id, 7);
        assert_eq!(grades[0].points, Some(0.0));
        assert!(matches!(
            upstream.section_grades(Some("102")).await,
            Err(Error::PermissionDenied)
        ));
        let visible = upstream.section_grades(None).await.unwrap();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].section_id, 101);
        assert_eq!(visible[0].points, Some(0.0));
    }

    #[tokio::test]
    async fn section_info_preserves_provider_room_and_identifier() {
        let server = MockServer::start().await;
        Mock::given(path("/api/webapp/context"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "UserInfo": {"UserId": 7},
                "Groups": [{"GroupName": "Math", "LeadSectionId": 101, "Category": "Mathematics"}]
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(path("/api/datadirect/SectionInfoView/"))
            .and(query_param("sectionId", "101"))
            .and(query_param("associationId", "1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {"Identifier": "MATH-A", "Room": "Room 12"}
            ])))
            .expect(1)
            .mount(&server)
            .await;
        let upstream =
            SchoolWebUpstream::new(BlackbaudClient::local_mock(server.uri().parse().unwrap()));
        let details = upstream.section_info().await.unwrap();
        assert_eq!(details[0].section_id, 101);
        assert_eq!(details[0].identifier.as_deref(), Some("MATH-A"));
        assert_eq!(details[0].room.as_deref(), Some("Room 12"));
    }

    #[tokio::test]
    async fn school_tasks_use_own_task_ids_and_verification_header() {
        use wiremock::matchers::{body_json, body_partial_json, header};

        let server = MockServer::start().await;
        Mock::given(path("/api/webapp/context"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"UserInfo": {"UserId": 7}})),
            )
            .expect(4)
            .mount(&server)
            .await;
        Mock::given(path("/api/assignment2/StudentAssignmentCenterGet"))
            .and(query_param("displayByDueDate", "true"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "DueToday": [
                    {"UserTaskInd": 1, "UserTaskId": 701, "ShortDescription": "Read", "TaskStatus": -1, "DateDue": "11/2/2026 9:00 AM"},
                    {"UserTaskInd": 0, "AssignmentIndexId": 702}
                ]
            }))).expect(3).mount(&server).await;
        Mock::given(path("/api/security/csrftoken"))
            .respond_with(ResponseTemplate::new(200).set_body_json("synthetic token"))
            .expect(3)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/UserTask/Edit/"))
            .and(header("RequestVerificationToken", "synthetic token"))
            .and(body_partial_json(
                json!({"UserId": 7, "ShortDescription": "Read", "DueDate": "11/02/2026 09:00 AM"}),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(701))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("PUT")).and(path("/api/UserTask/Edit/"))
            .and(header("X-Requested-With", "XMLHttpRequest"))
            .and(body_partial_json(json!({"userTask": {"UserTaskId": 701, "UserId": 7, "ShortDescription": "Read again", "TaskStatus": 0}})))
            .respond_with(ResponseTemplate::new(204))
            .expect(1).mount(&server).await;
        Mock::given(method("DELETE"))
            .and(path("/api/UserTask/Edit"))
            .and(header("RequestVerificationToken", "synthetic token"))
            .and(body_json(json!({"id": 701})))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;
        let upstream =
            SchoolWebUpstream::new(BlackbaudClient::local_mock(server.uri().parse().unwrap()));
        let row = upstream
            .create_task(NewTask {
                title: "Read".into(),
                section_id: None,
                due_at: Some("2026-11-02T14:00:00Z".into()),
                status: -1,
            })
            .await
            .unwrap();
        assert_eq!((row.id, row.owner_id), (701, 7));
        let row = upstream
            .update_task(
                701,
                TaskPatch {
                    title: Some("Read again".into()),
                    status: Some(0),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(row.title, "Read again");
        assert!(matches!(
            upstream.delete_task(702).await,
            Err(Error::NotFound)
        ));
        upstream.delete_task(701).await.unwrap();
    }

    #[tokio::test]
    async fn school_progress_write_checks_owner_and_unsubmitted_dropbox() {
        use wiremock::matchers::{body_json, header};
        let server = MockServer::start().await;
        Mock::given(path("/api/webapp/context"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"UserInfo": {"UserId": 7},
                "Groups": [{"GroupName": "Math", "LeadSectionId": 101, "Category": "Mathematics"}]
            }))).expect(5).mount(&server).await;
        Mock::given(path("/api/assignment/forsection/101/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {"AssignmentIndexId": 501, "AssignmentDescription": "Read"}
            ])))
            .expect(2)
            .mount(&server)
            .await;
        Mock::given(path("/api/assignment2/StudentAssignmentCenterGet"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "DueToday": [{"AssignmentIndexId": 501}]
            })))
            .expect(2)
            .mount(&server)
            .await;
        Mock::given(path(
            "/api/assignment2/UserAssignmentDetailsGetAllStudentData",
        ))
        .and(query_param("studentUserId", "7"))
        .and(query_param("assignmentIndexId", "501"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "DropboxInd": true, "SubmissionResults": [{"LastSavedDate": "11/1/2026 9:00 AM"}]
        })))
        .expect(1)
        .mount(&server)
        .await;
        Mock::given(path("/api/security/csrftoken"))
            .respond_with(ResponseTemplate::new(200).set_body_json("synthetic token"))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/assignment2/assignmentstatusupdate"))
            .and(header("RequestVerificationToken", "synthetic token"))
            .and(body_json(
                json!({"assignmentIndexId": 501, "assignmentStatus": 0}),
            ))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;
        let upstream =
            SchoolWebUpstream::new(BlackbaudClient::local_mock(server.uri().parse().unwrap()));
        assert!(matches!(
            upstream.update_student_progress(501, 8, 0).await,
            Err(Error::PermissionDenied)
        ));
        assert!(matches!(
            upstream.update_student_progress(501, 7, 1).await,
            Err(Error::FailedPrecondition)
        ));
        upstream.update_student_progress(501, 7, 0).await.unwrap();
    }

    #[test]
    fn topic_items_use_the_content_index_id() {
        let source: SchoolTopicItem = serde_json::from_value(json!({
            "ContentId": 2, "ContentIndexId": 401, "ContentItemId": 501
        }))
        .unwrap();
        assert_eq!(source.content_index_id, Some(401));
    }

    #[test]
    fn live_content_keeps_formatting_and_removes_embedded_urls_and_scripts() {
        let html = r#"<p onclick="action()">Read <strong>this</strong></p><a href="/download?token=fake">document</a><script>private()</script><img src="/download?token=fake">"#;
        assert_eq!(safe_html(html), "<p>Read <strong>this</strong></p>document");
        assert_eq!(safe_title(html), "Read thisdocument");
        assert_eq!(
            safe_title(" Review&nbsp;   A &amp; B&#160; "),
            "Review A & B"
        );
        assert_eq!(
            safe_title("&#x2014; &lt;example&gt; &amp;nbsp;"),
            "— <example> &nbsp;"
        );
    }

    #[tokio::test]
    async fn anonymous_context_cannot_enumerate_assignments() {
        let server = MockServer::start().await;
        Mock::given(path("/api/webapp/context"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"UserInfo": {}})))
            .expect(1)
            .mount(&server)
            .await;
        let upstream =
            SchoolWebUpstream::new(BlackbaudClient::local_mock(server.uri().parse().unwrap()));
        assert!(matches!(
            upstream.assignments().await,
            Err(Error::Unauthenticated)
        ));
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }
}
